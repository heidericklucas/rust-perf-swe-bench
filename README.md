# rust-perf-swe-bench

A SWE-bench-style RL environment for evaluating AI models on Rust
performance-optimization patches — three single-defect algorithmic-complexity
and needless-work anti-patterns, graded entirely by **deterministic cost
proxies**, never wall-clock time.

## What

Each instance ships a small `analytics` crate function that is *correct* but
does asymptotically or allocationally more work than it needs to — a nested
scan where an index would do, re-deriving a value the crate already computed,
copying data that's only ever read. The model sees a symptom-first problem
statement (no algorithm named, no thresholds, no input sizes) and patches
`analytics/src/**/*.rs` to fix it.

Grading never measures duration. Instead, the harness injects counting probes
— `CountedKey` (comparison/hash calls), `CountingNormalizer` (normalization
calls), `CloneProbe` (`clone()` calls) — into the model types the fix operates
on, and asserts a bound on the *count*, swept across three input sizes so the
bound captures growth shape, not a single snapshot. A patch earns reward
**1.0** iff it clears its perf gate *and* every correctness contract; otherwise
**0.0**. No partial credit, no timing infrastructure, no host-dependent flake
— see [`docs/DECISIONS.md`](docs/DECISIONS.md) for why (ADR-002, ADR-003).

## Instances

| id | anti-pattern | metric | gate |
|---|---|---|---|
| [`join-sessions`](tasks/join-sessions.md) | O(events × sessions) nested scan to correlate keys | `CountedKey` comparison/hash calls, swept over n = 256/512/1024 | `ratio_gate` (per-doubling ratio ≤ 3.0) + `floor_gate` (≥ n/2 anti-shortcut canary) |
| [`rollup-metrics`](tasks/rollup-metrics.md) | Re-normalizes every event instead of caching by key | `CountingNormalizer::normalize()` calls, swept over n = 256/512/1024 (16 unique keys) | `band_gate` (12 ≤ calls ≤ 64) |
| [`summarize-records`](tasks/summarize-records.md) | Clones every record just to read it once | `CloneProbe::clone()` calls at n = 1024 | `ceiling_gate` (≤ n/8 = 128) |

Each row is a distinct gate *shape* on purpose — a ratio catches super-linear
growth, a band catches both "too much work" and "memoized the work away
entirely," a ceiling catches needless copying where zero is the only correct
answer. One uniform rule across all three would misgrade at least one of them;
see `docs/DECISIONS.md` ADR-005.

The golden fix for each lives in `solution/<id>.patch` and is never shown to
the model. [`solution/WRITEUP.md`](solution/WRITEUP.md) walks through the
asymptotics of each anti-pattern and why its fix is the complete one, not just
a fix for the swept sizes.

## How

Docker is the only host prerequisite — no `cargo` needed. Build the pinned grader
image once (the single step that touches the network), then everything else runs
offline inside it:

```bash
make image             # docker build -t rustperf:1.83 . — build the pinned grader image (once)
make build             # cargo build --offline --workspace, in the pinned rustperf:1.83 image
make test              # cargo test -p harness --test contracts (correctness only, RUST_TEST_THREADS=1)
make fmt               # cargo fmt --check && cargo clippy --offline --workspace -- -D warnings
make verify            # grade the unfixed base against all 3 instances — every reward must be 0.0
make verify-solution   # grade solution/*.patch against all 3 instances — every reward must be 1.0
make verify-attacks    # grade the 12-patch adversarial suite — every reward must be 0.0
```

Everything runs through `python3 harness/run_eval.py` inside the pinned
`rustperf:1.83` container (`--offline`, `--network none`) — there is no
requirement to have `cargo` on the host. The grader is Python-3-stdlib-only.
It builds a throwaway workspace from `git archive HEAD`, applies the candidate
patch, resets every held-out path (harness, tasks, gates, build config) back
to canonical, and *then* runs a two-stage check: compile the `analytics` crate
completely alone with no harness on disk (a compile-time escape into the
harness can't resolve there and the build fails closed), then, only if that
passes, run each named test in the full workspace under a fresh `PERF_SEED`.
See [`harness/schema.md`](harness/schema.md) for the full grading contract and
[`docs/DECISIONS.md`](docs/DECISIONS.md) ADR-007 for why compile-isolation,
not the logged grep, is the real anti-escape control.

[`REVIEW.md`](REVIEW.md) documents two patches that clear every gate — reward
1.0 — and are still wrong: one clones a fraction of what the base did instead
of zero, the other duplicates an allocation a comparison-count metric
structurally cannot see. A binary reward proves the metered anti-pattern is
gone; it doesn't prove the diff is good code.

## Companion

`rust-perf-swe-bench` is one half of a deliberate pairing with
[`go-security-swe-bench`](https://github.com/heidericklucas/go-security-swe-bench):
two languages (Rust / Go), two task types (performance / security), same
build-honestly discipline — hermetic Docker grading, held-out oracles,
symptom-first problem statements, an adversarial suite proving the reject
paths, and a REVIEW.md that shows the automated reward is necessary but not
sufficient. Where the Go environment grades whether a vulnerability class is
closed, this one grades whether an algorithmic or allocation anti-pattern is
gone — deliberately different failure domains, same grading philosophy.

## Repository structure

```
.
├── analytics/               # The crate the model patches (analytics/src/**/*.rs only)
├── harness/            # Rust probes/gates/reference oracles (held-out) + Python grader
│   ├── src/            # meter, probe, gen, assert, reference
│   ├── tests/           # instance_*.rs (FAIL_TO_PASS), contracts.rs (PASS_TO_PASS), determinism.rs
│   ├── run_eval.py      # the grader: scope guard, two-stage isolation, reward
│   └── schema.md        # grading contract, gate semantics, symptom-first rule
├── tasks/              # <id>.json manifest + <id>.md problem statement, per instance
├── solution/           # Golden patches (grader-only) + WRITEUP.md
├── adversarial/        # 12-patch reward-hacking suite (manifest.json + patches/)
├── docs/
│   ├── DECISIONS.md    # architecture decision records
│   └── review-samples/ # the two patches REVIEW.md's exhibits are built from
├── REVIEW.md           # code review of candidate patches, incl. pass-the-grader-yet-wrong exhibits
└── Makefile
```

## License

MIT — see [LICENSE](LICENSE).
