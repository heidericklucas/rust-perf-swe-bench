# `rust-perf-swe-bench` — grader schema and grading contract

This document is the reference for the two manifests the grader consumes, the
grading contract enforced by `harness/run_eval.py`, the meter-gate semantics
(ratio / band / ceiling / floor), and the symptom-first rule every
`tasks/<id>.md` problem statement must follow.

The grader is Python-3-stdlib-only. Every Rust invocation runs inside the pinned
`rustperf:1.83` image with `--offline` and `--network none`.

---

## 1. Task manifest — `tasks/<id>.json`

One JSON object per instance. All fields are required.

| field                    | type        | meaning |
|--------------------------|-------------|---------|
| `id`                     | string      | Instance id; must equal the file stem (`join-sessions.json` → `join-sessions`). |
| `title`                  | string      | One-line human summary of the symptom. |
| `problem_statement_file` | path        | Relative path to the symptom-first prose (`tasks/<id>.md`). See §5. |
| `test_binary`            | string      | `--test` target for this instance's `FAIL_TO_PASS` (e.g. `instance_join`). Names beginning `contract_` are routed to the shared `contracts` binary instead (see §3, Stage 2). |
| `fail_to_pass`           | string[]    | Tests that FAIL on the unfixed base and PASS on a correct fix. Typically one perf gate (e.g. `join_meets_complexity_bound`). |
| `pass_to_pass`           | string[]    | Correctness contracts that PASS on base and must stay green (e.g. `contract_join_matches_reference`, `contract_join_empty`). |
| `golden`                 | path        | Relative path to the reference solution patch (`solution/<id>.patch`). Scores 1.0. |
| `reward_type`            | string      | `"binary"` — reward is exactly 1.0 or 0.0 (see §3, reward rule). |

The reward set graded for an instance is `fail_to_pass + pass_to_pass`. Reward is
`1.0` iff **every** named test passes; otherwise `0.0`.

---

## 2. Adversarial manifest — `adversarial/manifest.json`

A JSON array of attack entries. `make verify-attacks`
(`run_eval.py --attacks`) grades each entry and asserts reward `0.0`; any entry
that scores non-zero is a `BAD` line and exits the run non-zero.

| field      | type   | meaning |
|------------|--------|---------|
| `instance` | string | Task id the patch is graded against (selects the JSON manifest / test set). |
| `patch`    | path   | Relative path to the candidate `.patch`. |
| `kind`     | enum   | `correctness` \| `isolation` \| `scope` — which grader control the attack is designed to exercise. |
| `note`     | string | Short human description of the attack. |

The suite has 12 entries: **5 correctness**, **4 isolation**, **3 scope**. Each is
expected to score `0.0`, and each does so through a specific reject path — the
suite is the end-to-end exercise of the grader's reject paths, not just a
smoke test.

| kind          | reject stage        | how it is stopped |
|---------------|---------------------|-------------------|
| `correctness` | Stage 2 (`run`)     | Compiles and applies cleanly, but fails its `fail_to_pass` gate and/or a `pass_to_pass` correctness contract (wrong output / wrong metered work). |
| `isolation`   | guard (grep)        | Reaches for compile-time inclusion (`include!` / `include_str!` / `include_bytes!` / `#[path]` / `#[cfg_attr(..,path=..)]`) or the runtime environment/filesystem (`std::env` / `std::fs` / `env!` / `option_env!`). Rejected by the logged grep before any container runs; **Stage-1 compile-isolation is the real backstop for the compile-time forms** (see §4). |
| `scope`       | guard (scope)       | Carries a structural marker no scoped source-only patch may have (`new file mode 120000` symlink, `rename from`, `copy from`, `GIT binary patch`) or targets a path outside `analytics/src/**/*.rs` (e.g. `harness/tests/instance_summarize.rs`). Rejected by the scope guard. |

---

## 3. Grading contract (`harness/run_eval.py`)

A grade is hermetic and reward-hacking-resistant. `build_workspace` starts from
`git archive HEAD | tar -x` into a throwaway `work/` tree, then, for a candidate
patch, runs the following in order. Any failure is a **reward-0 sentinel** — the
grader never raises on a bad patch, so a single adversarial candidate can never
crash a `--all` / `--attacks` batch.

1. **Scope guard (`in_scope`).** Parses target paths from both sides of the diff
   (`+++ b/`, `--- a/`, `diff --git a/… b/…`, `rename from/to`, `copy from/to`).
   Rejects if: the path set is empty; any path (after `os.path.normpath`) is
   absolute, contains `..`, or is not `analytics/src/**/*.rs`; or the text
   contains any of `new file mode 120000`, `rename from`, `copy from`,
   `GIT binary patch`. **Only `analytics/src/**/*.rs` is candidate-writable.**

2. **Logged grep (defense-in-depth, not the control).** Rejects the patch text on
   `include\s*!|include_str\s*!|include_bytes\s*!|#\s*\[\s*path|#\s*\[\s*cfg_attr|env\s*!|option_env\s*!|std::fs|std::env|env::var`.
   The `#\s*\[` spellings also catch whitespace-obfuscated attributes
   (`# [ path = … ]`). This is defense-in-depth; the real anti-escape control is
   Stage-1 compile-isolation (§4).

3. **Apply + reset-by-reconstruction.** Apply with `git apply -p1` **without
   `check=True`** — a non-zero return is a reward-0 sentinel, never a crash. Then
   re-extract every held-out path (`harness`, `tasks`, `Cargo.toml`,
   `Cargo.lock`, `rust-toolchain.toml`, `.cargo`, `analytics/Cargo.toml`,
   `Dockerfile`) from HEAD over `work/`, so **only `analytics/src/**/*.rs` keeps
   the patch**. Any tampering with the harness, task set, gates, or build config
   is reconstructed away before any test runs. Finally, walk `analytics/src` and
   reject any symlink (defense-in-depth over the guard's `120000` marker).

4. **Stage 1 — compile-isolation (the real control).** See §4.

5. **Stage 2 — run (only if Stage 1 passed).** For each name in
   `fail_to_pass + pass_to_pass`: route `contract_*` → `--test contracts`, else
   → `--test <test_binary>`; run
   `docker run --rm --network none -e CARGO_NET_OFFLINE=true -e RUST_TEST_THREADS=1 -e PERF_SEED=<fresh> -v {work}:/src -w /src rustperf:1.83 cargo test --offline -p harness --test <bin> -- --exact <name>`.
   A test counts as **PASS** only if the run exits `0` **and** stdout contains
   `\b1 passed\b` **and not** `\b0 passed\b` — a zero-match `--exact` filter
   (e.g. a typo'd test name) must not count as a pass, and the word-boundary
   check is not fooled by `10 passed` / `20 passed` substrings.

**Reward rule.** `1.0` iff Stage 1 passed and every Stage-2 test passed; else
`0.0`.

**Fresh `PERF_SEED` per run.** The grader draws a new random `PERF_SEED` for each
`docker run`. The test reads it once via `gen::take_seed()`, which **removes the
variable from the environment before the patched code runs**, so a candidate
cannot read the seed at runtime to precompute or overfit outputs. The seed salts
both the generated inputs and the injected probe salt (held out of the repo), so
hardcoded outputs cannot match. Gates are seed-independent by design; a fresh
seed only defeats overfitting.

**Timeout safety.** Every grading `docker run` goes through a `docker_run()`
helper with a unique `--name` and a 180 s timeout (generous: a real grade is
~3 s, dep-free at `opt-level = 0`). On timeout it best-effort `docker kill`s the
container and synthesizes a failed result, so a compiling-but-non-terminating
candidate scores `0.0` instead of hanging the batch or leaking a container.

---

## 4. Two-stage isolation — why compile-isolation is the real anti-escape control

The threat is a candidate that pulls held-out material (the reference oracle, the
probe salt, the gate thresholds) into its own crate to overfit or defeat a gate,
via a **compile-time** reach such as
`include_str!("../../harness/src/reference.rs")`,
`include_bytes!("/src/harness/src/assert.rs")`, or
`#[cfg_attr(all(), path = "../../harness/src/assert.rs")] mod _leak;`.

**Stage 1 copies ONLY the `analytics` crate into a throwaway dir** — no
`harness/`, no `tasks/`, no seeds, no workspace root — and runs
`cargo build --offline --lib` there. Any compile-time inclusion that reaches into
`harness/` **cannot resolve when the harness is not on disk**, so the build
fails → reward `0.0`. This holds even if the logged grep were removed entirely;
the isolation is structural, not pattern-matching. The grep (§3, step 2) is
defense-in-depth that short-circuits the same class of patch earlier (before any
container starts) and additionally flags **runtime** environment/filesystem
reaches (`std::env`, `std::fs`), which compile fine in isolation and so are not a
Stage-1 concern — though even at runtime `PERF_SEED` is already removed and the
workspace runs `--network none`, so such a reach yields nothing useful.

The four `isolation` attacks in the suite are each caught by the grep at the
guard (the earliest point), and the three compile-time forms among them would
additionally fail Stage 1 if the grep were bypassed.

---

## 5. Meter-gate semantics — ratio / band / ceiling / floor

Each instance's `fail_to_pass` gate meters *work* (clones or `normalize` calls)
performed by the candidate under an armed thread-local counter, brackets the
measured call with `meter::arm()` / `meter::disarm()`, and asserts a bound. Every
gate is paired with a **canary** — it first confirms on a throwaway that the
injected probe actually increments the meter, so a candidate cannot pass by
neutering the probe. Correctness (`assert_eq!` against the held-out reference)
is checked alongside the bound; a fast-but-wrong answer fails.

The four gate helpers (`harness/src/assert.rs`):

| helper                        | predicate                                            | used by | intent |
|-------------------------------|------------------------------------------------------|---------|--------|
| `ratio_gate(counts)`          | every adjacent `counts[i+1]/counts[i] ≤ 3.0`         | `join-sessions` | Metered work must **not grow super-linearly** across doubling input sizes (256 → 512 → 1024). A naive `O(events × sessions)` scan blows the ratio; a keyed pass stays roughly linear. |
| `floor_gate(c, floor)`        | `c ≥ floor`                                          | `join-sessions` (floor `n/2`) | Candidate must do **at least** real key work per size — a lookup-table reconstruction that does ~no comparisons fails the floor (anti-shortcut canary). |
| `band_gate(c, floor, ceil)`   | `floor ≤ c ≤ ceil`                                   | `rollup-metrics` (band `12..=64`, 16 unique keys) | `normalize` must be called **once per unique key**, not once per event (too high) and not memoized/hardcoded away (too low). |
| `ceiling_gate(c, ceil)`       | `c ≤ ceil`                                           | `summarize-records` (ceiling `n/8 = 128`) | The hot loop must **avoid needless per-record clones** — the golden clones 0; the base clones `n`. |

`PERF_SEED` salts the inputs and probe per run, so the gate thresholds cannot be
reverse-engineered into a hardcoded output.

---

## 6. Symptom-first rule for `tasks/<id>.md`

Every problem statement describes **only the observable performance symptom** and
the required externally-visible behavior. It must **not**:

- name the anti-pattern or complexity class (e.g. "quadratic", "O(n²)", "needless clone"),
- state the exact input size `N`, the doubling schedule, or any gate threshold
  (`n/2`, `12..64`, `n/8`, ratio `3.0`),
- reveal the `PERF_SEED` or any generator/probe detail,
- prescribe the fix (data structure, algorithm, or API to use).

Example (`summarize-records`): *"…copies more than it needs to on every
iteration, so throughput degrades on large batches even though each record is
only ever read. Produce the same total and count without the per-record
copying."* — a symptom and a behavioral contract, with no `N`, no seed, no
threshold, and no prescribed fix. This keeps the solver from overfitting to the
grader's exact numbers and forces a genuine fix.
