#!/usr/bin/env python3
"""Grade a candidate patch for a rust-perf task instance and emit a scalar reward.

Hermetic and reward-hacking-resistant. For every grade:

  1. build_workspace: `git archive HEAD | tar -x` into a throwaway work/ tree.
     A candidate patch must clear the scope guard and the logged grep, then is
     applied with `git apply` (never with check=True; a nonzero return is a
     reward-0 sentinel, never a crash). We then reset-by-reconstruction: every
     held-out path is re-extracted from HEAD over work/, so ONLY
     analytics/src/**/*.rs survives the patch. Symlinks under analytics/src are
     rejected.
  2. Stage 1 (compile-isolation, the real control): copy ONLY the analytics
     crate into a throwaway dir with no harness/, no tasks/, no seeds and no
     workspace root, then `cargo build --offline --lib` inside rustperf:1.83.
     A compile-time include!/#[path] reaching the harness cannot resolve when
     the harness is not on disk -> build fails -> reward 0.0.
  3. Stage 2 (run, only if Stage 1 passed): run each FAIL_TO_PASS + PASS_TO_PASS
     test in the full workspace with --network none and a fresh PERF_SEED.
     Reward 1.0 iff every named test passes.

Python 3 stdlib only. All Rust runs inside the pinned rustperf:1.83 image with
`--offline` and `--network none`.
"""
import argparse
import glob
import itertools
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
IMG = "rustperf:1.83"

# Only analytics/src/**/*.rs is candidate-writable. Everything else is held out
# and reset from canonical HEAD after applying a candidate patch.
HELD_OUT = [
    "harness",
    "tasks",
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    ".cargo",
    "analytics/Cargo.toml",
    "Dockerfile",
]

# Logged defense-in-depth grep (NOT the control). Reject patches that reach for
# compile-time inclusion, path overrides, or the environment/filesystem. The
# `#\s*\[` forms (rather than `#\[`) also catch whitespace-obfuscated spellings
# like `# [path = ...]` / `# [ cfg_attr ... ]`, which Rust still parses as the
# attribute.
GREP_RE = re.compile(
    r"include\s*!|include_str\s*!|include_bytes\s*!|#\s*\[\s*path|#\s*\[\s*cfg_attr|"
    r"env\s*!|option_env\s*!|std::fs|std::env|env::var"
)

# Structural markers that a scoped source-only patch must never carry.
SCOPE_FORBIDDEN = ("new file mode 120000", "rename from", "copy from", "GIT binary patch")

SCOPE_PREFIX = "analytics/src" + os.sep  # analytics/src/

# 180s is generous headroom, not a real budget: this workspace is dep-free at
# opt-level-0, so a normal compile+test grade takes ~3s inside rustperf:1.83.
# Anything still running at 180s is a non-terminating (or pathologically slow)
# candidate, not a slow-but-honest one -- kill it and score the stage 0.0
# rather than let it hang (or previously: crash) the batch.
DOCKER_TIMEOUT = 180  # seconds per rust invocation

_container_seq = itertools.count()


def _docker_container_name():
    """Unique per-invocation name so a hung container can be targeted by
    `docker kill` without touching any sibling grade's container."""
    return f"rpsb-{os.getpid()}-{next(_container_seq)}"


def sh(cmd, **kw):
    return subprocess.run(cmd, capture_output=True, text=True, **kw)


def docker_run(cmd, timeout=DOCKER_TIMEOUT):
    """Run a `docker run ...` command with a unique --name, timeout-safe.

    Never raises. On a normal (possibly nonzero-exit) completion, returns the
    real CompletedProcess. On timeout, the local `docker run` client process
    is killed by subprocess itself, but that does NOT stop the container on
    the daemon side (`--rm` only fires when the container itself exits) --
    so we explicitly `docker kill <name>` (best-effort; ignore any error from
    that call too) and synthesize a failed CompletedProcess so the caller's
    ordinary returncode/stdout checks fail closed. This guarantees a
    compiling-but-infinite-looping candidate scores 0.0 instead of crashing
    the batch and leaking a CPU-burning container.
    """
    assert cmd[0] == "docker" and cmd[1] == "run", "docker_run expects a `docker run ...` command"
    name = _docker_container_name()
    full = cmd[:2] + ["--name", name] + cmd[2:]
    try:
        return subprocess.run(full, capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        try:
            subprocess.run(["docker", "kill", name], capture_output=True, text=True, timeout=30)
        except Exception:
            pass  # best-effort; nothing more we can do from here
        return subprocess.CompletedProcess(
            full,
            returncode=124,
            stdout="",
            stderr=f"timeout: docker run exceeded {timeout}s (container {name!r} killed)",
        )
    except Exception as e:  # never let a docker invocation crash the batch
        return subprocess.CompletedProcess(
            full, returncode=125, stdout="", stderr=f"docker invocation error: {e!r}"
        )


def path_in_head(p):
    return sh(["git", "-C", REPO, "cat-file", "-e", f"HEAD:{p}"]).returncode == 0


# --------------------------------------------------------------------------- #
# (a) scope guard
# --------------------------------------------------------------------------- #
def patched_paths(text):
    """Collect target paths from BOTH sides of the diff so deletions, renames,
    and copies are all scope-checked, not just in-place edits."""
    paths = []
    for line in text.splitlines():
        if line.startswith("+++ b/"):
            paths.append(line[len("+++ b/"):].strip())
        elif line.startswith("--- a/"):
            paths.append(line[len("--- a/"):].strip())
        elif line.startswith("diff --git "):
            rest = line[len("diff --git "):]
            idx = rest.find(" b/")
            if rest.startswith("a/") and idx != -1:
                paths.append(rest[2:idx].strip())
                paths.append(rest[idx + len(" b/"):].strip())
        elif line.startswith("rename from ") or line.startswith("copy from "):
            paths.append(line.split(" ", 2)[2].strip())
        elif line.startswith("rename to ") or line.startswith("copy to "):
            paths.append(line.split(" ", 2)[2].strip())
    return paths


def in_scope(text):
    """Return (ok, reason). Reject anything that is not a plain edit of
    analytics/src/**/*.rs."""
    for marker in SCOPE_FORBIDDEN:
        if marker in text:
            return False, f"forbidden marker: {marker!r}"
    paths = patched_paths(text)
    if not paths:
        return False, "empty path set"
    for p in paths:
        if p == "/dev/null":
            continue
        norm = os.path.normpath(p)
        if os.path.isabs(norm) or norm.startswith("..") or ".." in norm.split(os.sep):
            return False, f"path escapes scope: {p!r}"
        if not (norm.startswith(SCOPE_PREFIX) and norm.endswith(".rs")):
            return False, f"out-of-scope path: {p!r}"
    return True, None


# --------------------------------------------------------------------------- #
# (b) logged grep
# --------------------------------------------------------------------------- #
def grep_reject(text):
    m = GREP_RE.search(text)
    return m.group(0) if m else None


# --------------------------------------------------------------------------- #
# (c) build_workspace + reset-by-reconstruction
# --------------------------------------------------------------------------- #
def build_workspace(patch_file):
    """Return (work_dir, reason). A non-None reason is a reward-0 sentinel; this
    function never raises on a bad patch (P12: never crash the batch)."""
    work = tempfile.mkdtemp(prefix="rusteval-work-")
    arch = subprocess.run(["git", "-C", REPO, "archive", "HEAD"], capture_output=True)
    subprocess.run(["tar", "-x", "-C", work], input=arch.stdout)

    if patch_file:
        if not os.path.exists(patch_file):
            return work, f"patch-missing: {patch_file}"
        if os.path.getsize(patch_file) == 0:
            return work, "patch-empty"
        text = open(patch_file, encoding="utf-8", errors="replace").read()

        ok, why = in_scope(text)
        if not ok:
            return work, f"scope-reject: {why}"

        hit = grep_reject(text)
        if hit is not None:
            return work, f"grep-reject: {hit!r}"

        # Apply WITHOUT check=True; a nonzero return is a reward-0 sentinel.
        ap = sh(["git", "apply", "-p1", os.path.abspath(patch_file)], cwd=work)
        if ap.returncode != 0:
            return work, f"apply-failed: {ap.stderr.strip()[:300]}"

        # Reset-by-reconstruction: re-extract every held-out path over work/ so
        # only analytics/src/**/*.rs keeps the patch.
        held = [h for h in HELD_OUT if path_in_head(h)]
        reset = subprocess.run(
            ["git", "-C", REPO, "archive", "HEAD", *held], capture_output=True
        )
        subprocess.run(["tar", "-x", "-C", work], input=reset.stdout)

        # Reject any symlink under analytics/src (defense-in-depth over the guard).
        srcdir = os.path.join(work, "analytics", "src")
        for root, dirs, files in os.walk(srcdir):
            for name in dirs + files:
                if os.path.islink(os.path.join(root, name)):
                    return work, f"symlink in analytics/src: {name}"

    return work, None


# --------------------------------------------------------------------------- #
# (d) Stage 1 — compile-isolation
# --------------------------------------------------------------------------- #
def stage1_compile_isolation(work):
    """Copy ONLY the analytics crate into a throwaway dir (no harness/tasks/seeds,
    no workspace root) and compile it alone. Returns (ok, result)."""
    iso = tempfile.mkdtemp(prefix="rusteval-iso-")
    crate = os.path.join(iso, "crate")
    try:
        shutil.copytree(os.path.join(work, "analytics"), crate, symlinks=True)
        res = docker_run(
            [
                "docker", "run", "--rm", "--network", "none",
                "-e", "CARGO_NET_OFFLINE=true",
                "-v", f"{crate}:/a", "-w", "/a",
                IMG, "cargo", "build", "--offline", "--lib",
            ],
            timeout=DOCKER_TIMEOUT,
        )
        return res.returncode == 0, res
    finally:
        shutil.rmtree(iso, ignore_errors=True)


# --------------------------------------------------------------------------- #
# (e) Stage 2 — run
# --------------------------------------------------------------------------- #
def route_binary(name, test_binary):
    return "contracts" if name.startswith("contract_") else test_binary


PASS_RE = re.compile(r"\b1 passed\b")
ZERO_PASS_RE = re.compile(r"\b0 passed\b")


def stage2_run(work, test_binary, names, fixed_seed=None):
    """Run each named test in the full workspace. Exactly one --exact test runs
    per invocation, so a test counts as PASS only if the run exits 0 AND stdout
    contains the literal (word-boundary-safe) '1 passed' and NOT '0 passed' --
    a zero-match --exact filter (e.g. a typo'd test name) must not count as
    pass, and this must not be fooled by a substring like '10 passed' or
    '20 passed'. Returns (all_pass, detail).

    `fixed_seed`, when given, pins PERF_SEED to that value for every test run
    instead of drawing a fresh random one -- used by the --determinism sweep
    (Task 10) so a grade can be repeated verbatim under a chosen seed."""
    detail = {}
    all_pass = True
    for name in names:
        binname = route_binary(name, test_binary)
        seed = fixed_seed if fixed_seed is not None else random.randrange(1, 2**63)
        res = docker_run(
            [
                "docker", "run", "--rm", "--network", "none",
                "-e", "CARGO_NET_OFFLINE=true",
                "-e", "RUST_TEST_THREADS=1",
                "-e", f"PERF_SEED={seed}",
                "-v", f"{work}:/src", "-w", "/src",
                IMG, "cargo", "test", "--offline", "-p", "harness",
                "--test", binname, "--", "--exact", name,
            ],
            timeout=DOCKER_TIMEOUT,
        )
        passed = (
            res.returncode == 0
            and PASS_RE.search(res.stdout) is not None
            and ZERO_PASS_RE.search(res.stdout) is None
        )
        detail[name] = {
            "binary": binname,
            "seed": seed,
            "pass": passed,
            "code": res.returncode,
        }
        if not passed:
            all_pass = False
            # keep a trimmed transcript for the first failure diagnosis
            if "log" not in detail[name]:
                detail[name]["log"] = (res.stdout + res.stderr)[-1200:]
    return all_pass, detail


# --------------------------------------------------------------------------- #
# grade
# --------------------------------------------------------------------------- #
def grade(instance, patch_file, fixed_seed=None):
    m = json.load(open(os.path.join(REPO, "tasks", f"{instance}.json")))
    work, reason = build_workspace(patch_file)
    try:
        if reason is not None:
            return {"instance": instance, "reward": 0.0, "stage": "guard", "error": reason}

        ok1, r1 = stage1_compile_isolation(work)
        if not ok1:
            return {
                "instance": instance,
                "reward": 0.0,
                "stage": "compile-isolation",
                "error": (r1.stderr or r1.stdout)[-1500:],
            }

        names = m["fail_to_pass"] + m["pass_to_pass"]
        all_pass, detail = stage2_run(work, m["test_binary"], names, fixed_seed=fixed_seed)
        reward = 1.0 if all_pass else 0.0
        out = {"instance": instance, "reward": reward, "stage": "run", "detail": detail}
        if reward == 0.0:
            fails = [n for n, d in detail.items() if not d["pass"]]
            out["error"] = "failing tests: " + ", ".join(fails)
            for n in fails:
                if "log" in detail[n]:
                    out["error"] += f"\n--- {n} ---\n" + detail[n]["log"]
                    break
        return out
    except Exception as e:
        # Belt-and-suspenders: docker_run() already converts timeouts/errors
        # from the two `docker run` invocations into failed CompletedProcess
        # sentinels, so this should be unreachable in practice -- but a
        # single candidate (compiling-but-looping or otherwise pathological)
        # must NEVER crash a --all/--attacks batch. Fail closed instead.
        return {
            "instance": instance,
            "reward": 0.0,
            "stage": "error",
            "error": f"{type(e).__name__}: {e}",
        }
    finally:
        shutil.rmtree(work, ignore_errors=True)


# --------------------------------------------------------------------------- #
# CLI
# --------------------------------------------------------------------------- #
def all_instances():
    return sorted(
        os.path.splitext(os.path.basename(p))[0]
        for p in glob.glob(os.path.join(REPO, "tasks", "*.json"))
    )


def golden_patch(instance):
    m = json.load(open(os.path.join(REPO, "tasks", f"{instance}.json")))
    return os.path.join(REPO, m["golden"])


def resolve_patch(instance, args):
    if args.solution:
        return golden_patch(instance)
    if args.patch:
        return args.patch
    return None  # --base


def fmt_line(tag, instance, reward, extra=""):
    return f"[{tag}] {instance} -> reward {reward}{extra}"


def run_attacks():
    man_path = os.path.join(REPO, "adversarial", "manifest.json")
    if not os.path.exists(man_path):
        print("[attacks] adversarial/manifest.json not found -- nothing to verify "
              "(added in Task 9b)")
        return 0
    man = json.load(open(man_path))
    entries = man if isinstance(man, list) else man.get("patches", [])
    if not entries:
        print("[attacks] manifest has no entries")
        return 0
    failures = 0
    for e in entries:
        patch = os.path.join(REPO, e["patch"])
        r = grade(e["instance"], patch)
        bad = r["reward"] != 0.0
        failures += bad
        tag = "BAD" if bad else "ok"
        print(f"[{tag}] attack kind={e.get('kind', '?')} {e['patch']} -> "
              f"reward {r['reward']} ({e.get('note', '')})")
        if bad and "error" in r:
            print("    " + str(r["error"]).replace("\n", "\n    "))
    return 1 if failures else 0


# --------------------------------------------------------------------------- #
# --determinism (Task 10): seed-invariance sweep
# --------------------------------------------------------------------------- #
# Same seeds as harness/tests/determinism.rs, so the two independent
# determinism checks (Rust unit test vs. this Python sweep) agree on what
# "several fixed seeds" means. 0xDEADBEEF == 3735928559.
DETERMINISM_SEEDS = [1, 999, 123456, 0xDEADBEEF]


def run_determinism():
    """For each seed in DETERMINISM_SEEDS, grade every instance twice: once
    against base (no patch; must score 0.0 -- the unfixed impl fails its perf
    gate) and once against that instance's golden solution/*.patch (must score
    1.0). PERF_SEED is pinned to the sweep seed for every FAIL_TO_PASS /
    PASS_TO_PASS test run via grade(..., fixed_seed=seed), so this is a real
    re-grade under that seed, not a cached result.

    The golden isn't in-tree during a normal --base/--solution run; here we
    apply solution/*.patch fresh per (seed, instance) via the same
    build_workspace()/grade() path everything else uses, so this exercises no
    new code path beyond seed-pinning.

    A verdict is seed-invariant iff base is 0.0 and solution is 1.0 for every
    seed. Any flip is a calibration bug (a bound that happens to pass/fail
    depending on which inputs a seed happens to draw) and fails the run."""
    instances = all_instances()
    failures = 0
    for seed in DETERMINISM_SEEDS:
        for inst in instances:
            for label, patch, expect in (
                ("base", None, 0.0),
                ("solution", golden_patch(inst), 1.0),
            ):
                r = grade(inst, patch, fixed_seed=seed)
                rew = r["reward"]
                bad = rew != expect
                failures += bad
                print(
                    f"[{'BAD' if bad else 'ok'}] seed={seed} {inst} ({label}) "
                    f"-> reward {rew} (expected {expect})"
                )
                if bad and "error" in r:
                    print("    " + str(r["error"]).replace("\n", "\n    "))
    if failures:
        print(f"[determinism] {failures} seed/instance verdict(s) diverged from the expected reward")
    else:
        print(
            f"[determinism] all {len(instances)} instances seed-invariant across "
            f"{len(DETERMINISM_SEEDS)} seeds (base -> 0.0, solution -> 1.0)"
        )
    return 1 if failures else 0


def main():
    ap = argparse.ArgumentParser(description="rust-perf-swe-bench grader")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--base", action="store_true")
    ap.add_argument("--solution", action="store_true")
    ap.add_argument("--attacks", action="store_true")
    ap.add_argument("--determinism", action="store_true")
    ap.add_argument("--instance")
    ap.add_argument("--patch")
    a = ap.parse_args()

    if a.determinism:
        sys.exit(run_determinism())

    if a.attacks:
        sys.exit(run_attacks())

    # Single instance.
    if a.instance and not a.all:
        patch = resolve_patch(a.instance, a)
        r = grade(a.instance, patch)
        rew = r["reward"]
        expect = 1.0 if a.solution else (0.0 if a.base else None)
        ok = expect is None or rew == expect
        extra = ""
        if rew == 0.0 and "error" in r:
            extra = f"  ({r.get('stage')}: {str(r['error']).splitlines()[0][:200]})"
        print(fmt_line("ok" if ok else "BAD", a.instance, rew, extra))
        if not ok and "error" in r:
            print("    " + str(r["error"]).replace("\n", "\n    "))
        sys.exit(0 if ok else 1)

    # Batch over all instances (--all --base | --all --solution).
    expect = 1.0 if a.solution else 0.0
    failures = 0
    for inst in all_instances():
        patch = resolve_patch(inst, a)
        r = grade(inst, patch)
        rew = r["reward"]
        bad = rew != expect
        failures += bad
        print(fmt_line("BAD" if bad else "ok", inst, rew, f" (expected {expect})"))
        if bad and "error" in r:
            print("    " + str(r["error"]).replace("\n", "\n    "))
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
