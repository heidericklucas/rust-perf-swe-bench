# Decisions

Architecture decision records for `rust-perf-swe-bench`. Each entry captures a
choice, the evidence behind it, and what would have to change to revisit it.

---

## ADR-001: Measured calibration

**Status:** Accepted

**Context**

Every instance's `FAIL_TO_PASS` perf gate (`harness/src/assert.rs`:
`ratio_gate` / `band_gate` / `ceiling_gate` / `floor_gate`) needs a bound that
sits strictly between the unfixed base's metered-call profile and the golden
solution's metered-call profile, with margin on both sides so ordinary
seed-to-seed jitter never flips a verdict (see the seed-invariance gate in
`harness/tests/determinism.rs` and `run_eval.py --determinism`). This record
is the measured evidence for where each bound was set, taken by running the
base and the golden `solution/*.patch` under the harness's meters.

`join-sessions` counts are reported as **ranges**, not single numbers:
`CountedKey`'s `Eq`/`Hash` impls (`harness/src/probe.rs`) bump the meter on
every comparison/hash call, and Rust's per-process `HashMap` `RandomState`
seed perturbs the exact number of hash collisions/eq-calls the golden's
`HashMap`-based join performs from run to run. The **per-doubling ratio** is
the robust, seed-independent signal — not the absolute count — which is
exactly what `ratio_gate` gates on.

**Decision — measured profile per instance**

### join-sessions (`ratio_gate`, `harness/tests/instance_join.rs`)

Sizes swept: n = 256, 512, 1024 (three doublings).

| | metered count profile | per-doubling ratio |
|---|---|---|
| Base (nested scan, O(n²)) | e.g. `[65536, 262144, 1048576]` | **exactly 4.0** (quadratic: 2²) |
| Golden (`HashMap` index, O(n)) | e.g. `[954, 1916, 3828]` / `[957, 1919, 3831]` across seeds | **≈ 1.98–2.02** (measured range; theoretical linear doubling = 2.0) |

- Bound: `ratio_gate` = `<= 3.0`.
- Margin: ~1.0 above the golden's measured ceiling (~2.0), ~1.0 below the
  base's floor (4.0) — comfortable clearance on both sides.
- **Calibration history (kept as real commits, not squashed):** `3.0` was
  first tightened to `1.9` on the (wrong) assumption that hashing stays
  ~linear per doubling with no further slack needed
  (`f3856ada18dfd23d0665e1df5a0904217ee32008`, "Tighten join ratio bound to
  1.9"). Verification showed the golden's real per-doubling ratio (~2.0)
  exceeds 1.9, so the golden scored `0.0` — a correct fix was being rejected.
  Reverted to `3.0`
  (`1f597bee329fcf27b0f5c4ae33c272eeb3d1d48c`, "Revert join ratio bound to
  3.0: 1.9 rejects the golden (hashing + collision eq push the per-doubling
  ratio to ~2.0; 3.0 leaves margin below the base's 4.0)").

### rollup-metrics (`band_gate`, `harness/tests/instance_rollup.rs`)

Sizes swept: n = 256, 512, 1024. `gen::rollup_inputs` saturates at exactly
`U = 16` unique keys regardless of n.

| | `normalize()` calls |
|---|---|
| Base (normalizes every event) | **≈ n** (256, 512, 1024 — one call per event) |
| Golden (caches by raw key, normalizes once per unique key) | **exactly 16** (one call per unique key, at every n) |

- Bound: `band_gate(c, 12, 64)`.
- Floor 12: below the golden's exact 16, tolerant of any future jitter in key
  saturation without moving the floor.
- Ceiling 64: 4x the golden's 16, comfortably below the base's smallest swept
  n (256).

### summarize-records (`ceiling_gate`, `harness/tests/instance_summarize.rs`)

n = 1024.

| | `CloneProbe::clone()` calls |
|---|---|
| Base (`let owned = r.clone(); owned.value()`) | **≈ n** (1024 — one clone per record) |
| Golden (`r.value()` directly, no clone) | **exactly 0** |

- Bound: `ceiling_gate(c, n / 8)` = `ceiling_gate(c, 128)` at n=1024.
- Golden's exact 0 sits far under the ceiling; base's ~1024 sits ~8x over it
  — wide margin on both sides, no jitter-sensitivity since both ends are
  exact/deterministic counts (no hashing involved).

**Consequences**

- The three bounds (`3.0`, `[12, 64]`, `n/8`) are the values live in
  `harness/src/assert.rs` today and are exercised by `make verify` (base ->
  0.0), `make verify-solution` (golden -> 1.0), and `run_eval.py
  --determinism` (both verdicts seed-invariant across multiple seeds).
- Join counts must keep being read as **ranges** in any future recalibration
  — comparing a single absolute count run-to-run for `join-sessions` will
  look like drift that isn't actually there; compare the ratio instead.
- Further ADRs recording additional gate/instance calibration will be added
  in a later task.

---

## ADR-002: Proxy operation counts, not wall-clock

**Status:** Accepted

**Context**

Grading runs inside `docker run` on shared, possibly-throttled CI hosts. Wall-clock
timing there is noisy: container scheduling jitter, cold caches, and host
contention can all move a measured duration by more than the gap between a
quadratic and a linear implementation at small n — the exact regime these three
instances are calibrated in (see ADR-001). A timing-based gate graded twice on
the same patch could flip reward for reasons that have nothing to do with the
code.

**Decision**

Every gate meters a discrete operation count — `CountedKey`'s comparison/hash
calls, `CountingNormalizer::normalize()` calls, `CloneProbe::clone()` calls
(`harness/src/probe.rs`) — behind the thread-local armed counter
(`harness/src/meter.rs`), never a `std::time::Instant` delta.

**Consequences**

- Grades are reproducible run-to-run modulo only `HashMap`'s per-process
  `RandomState` seed (join-sessions), which is why that instance's bound is a
  ratio, not an absolute count (ADR-001, ADR-005).
- No warm-up iterations, no statistical outlier handling, no "run N times and
  take the median" infrastructure — a single armed call is the whole
  measurement.
- The tradeoff is real: op-counts capture algorithmic shape (asymptotic work),
  not constant-factor or cache-locality effects. That's an acceptable and
  deliberate scope limit — see `solution/WRITEUP.md`'s note that these are
  complexity/allocation proxies, not micro-benchmarks.

---

## ADR-003: No `iai-callgrind` (or any valgrind-based instruction counter)

**Status:** Accepted

**Context**

`iai-callgrind` gives cycle-accurate instruction counts via Valgrind/Callgrind
instrumentation, which would be a "real" hardware-level cost metric instead of
an injected-counter proxy.

**Decision**

Do not adopt it. The `rustperf:1.83` image (`Dockerfile`) is `rust:1.83-bookworm`
plus `rustup component add clippy rustfmt` only — no Valgrind, no extra tooling.

**Rationale**

- Valgrind needs `ptrace`-level instrumentation, which is fragile or outright
  unavailable inside nested/sandboxed containers, and every grade already runs
  inside `docker run --network none`; adding a second privilege-sensitive
  layer on top would put hermeticity and portability at risk.
- This benchmark needs a *directional* signal — did the candidate stay linear,
  did it call `normalize()` once per unique key, did it avoid a needless clone
  — not cycle-level precision. `ratio_gate` / `band_gate` / `ceiling_gate`
  (`harness/src/assert.rs`) only ever compare against wide, measured margins
  (ADR-001), so instruction-level exactness would be resolution the gates
  don't use.
- Keeping the grading stack to `rustc` + `cargo test` (std-only, no valgrind,
  no external harness binary) keeps `make verify*` fast (~3s per grade,
  `harness/schema.md` §3) and keeps the image minimal and easy to pin.

**Consequences**

Coarser signal (op-counts, not instructions) in exchange for a smaller,
faster, more portable grading environment. The gates already have enough
margin (ADR-001) that the coarser signal doesn't cost any precision they need.

---

## ADR-004: No `#[global_allocator]`

**Status:** Accepted

**Context**

A process-global allocator wrapping the system allocator could count *every*
allocation, giving an allocation-count metric without hand-writing probe types.

**Decision**

Don't install one. Instead, the injected types (`CountedKey`'s `Eq`/`Hash`,
`CountingNormalizer::normalize`, `CloneProbe::clone` — all in
`harness/src/probe.rs`) each bump the thread-local meter only on the exact
operation being probed.

**Rationale**

- A global allocator counts allocations from the *entire process* — including
  ones from `cargo test`'s own runtime, `println!`/panic machinery, `Vec`
  growth inside `reference::*` or generator code, and `HashMap` internals
  unrelated to the operation under test. Isolating "clones the candidate's hot
  loop performs" from that noise would need the same `meter::arm()`/
  `meter::disarm()` bracketing the injected-type approach already does — with
  none of the extra noise to filter out.
- `cargo test` runs tests in parallel by default; a process-global counter
  shared across concurrently-running tests would need synchronization or
  would race. `run_eval.py` already pins `RUST_TEST_THREADS=1` for exactly
  this class of fragility, but a per-call-path injected counter doesn't depend
  on that pin to stay correct — it's scoped to one armed call, not one process.
- The injected-type approach also composes with the canary pattern
  (`harness/schema.md` §5): each gate first proves on a throwaway that the
  probe itself increments, so a candidate can't pass by routing around the
  probed type. A global allocator has no equivalent per-type canary.

**Consequences**

Metering stays precise to the exact operation (a comparison, a hash, a
`normalize()` call, a `clone()`) rather than "some allocation happened
somewhere," at the cost of needing a purpose-built probe type per instance.

---

## ADR-005: Per-instance assertion direction (why one uniform rule would be a broken grader)

**Status:** Accepted

**Context**

The three instances target three different anti-patterns, and a single
one-size-fits-all bound shape does not fit all three:

- `join-sessions`: an O(events × sessions) nested scan vs. an O(n) `HashMap`
  index.
- `rollup-metrics`: normalizing every event vs. normalizing once per unique
  key (`gen::rollup_inputs` saturates at exactly `U = 16` unique keys).
- `summarize-records`: cloning every record vs. reading it in place.

**Decision — the assertion shape follows the anti-pattern, per instance**

- **join-sessions → `ratio_gate` + `floor_gate`** (`harness/tests/instance_join.rs`).
  A **growth-shape** assertion (per-doubling ratio ≤ 3.0), not an absolute
  ceiling, because the golden's absolute comparison count is seed-sensitive
  (`HashMap`'s `RandomState`, ADR-001) — only the trend (linear vs. quadratic)
  is the robust signal. `floor_gate(c, n/2)` is paired with it as an
  anti-shortcut canary: without a floor, a lookup-table reconstruction that
  does ~no real key comparisons would also produce a flat, "linear-looking"
  ratio and pass for the wrong reason.
- **rollup-metrics → `band_gate`** (`harness/tests/instance_rollup.rs`), a
  **two-sided** bound (`floor=12, ceil=64`). A ceiling alone is not enough:
  memoizing/hardcoding `normalize()` away entirely (0 calls) would also clear
  a ceiling-only check while not actually normalizing per unique key. The
  floor rules out the 0-calls cheat; the ceiling rules out the base's
  ~n-calls anti-pattern.
- **summarize-records → `ceiling_gate`** (`harness/tests/instance_summarize.rs`),
  **one-sided** (`ceil = n/8`). Here 0 clones *is* the correct golden answer —
  there's no "too few clones" failure mode to guard against, so only an upper
  bound carries information.

**Consequences**

A uniform rule would break at least one instance: "ceiling only, everywhere"
would let rollup's zero-calls memoization cheat through; "ratio only,
everywhere" doesn't make sense for summarize's flat n=1024 single-size gate;
a floor on summarize would penalize the (correct) zero-clone golden. The gate
helper chosen per instance (`harness/src/assert.rs`) is a deliberate match to
the failure mode each instance is designed to catch, not an arbitrary pick.

---

## ADR-006: Salted, non-reconstructable normalize op

**Status:** Accepted

**Context**

`rollup-metrics`'s bucketing function needs to be something a candidate cannot
sidestep by reimplementing the transform inline in `analytics/src` and never
calling the real, metered `Normalizer`.

**Decision**

The bucketing transform (`harness::probe::salted`, backing both
`CountingNormalizer::normalize` and `reference::rollup`) XORs the input against
a `SALT` constant that lives only in `harness/src/probe.rs` (`pub(crate)`, never
re-exported, never written to `analytics/src` or an environment variable)
before multiplying/shifting and masking to 4 bits.

**Rationale**

- Because `SALT` never appears in the model-visible `analytics` crate, and
  Stage-1 compile-isolation (ADR-007) prevents even a compile-time reach at
  the real value, a candidate cannot reproduce `normalize()`'s output by
  hand-rolling the arithmetic — it can only get a matching answer by calling
  the harness-provided `Normalizer`, which is exactly the call the gate wants
  to observe.
- The `rollup-inline-op` adversarial patch (`adversarial/patches/rollup-inline-op.patch`)
  is the regression proof this matters: it inlines the bucketing op without
  the salt, so its output diverges from `reference::rollup` (which shares the
  same salted `normalize`), and it correctly scores `0.0` on correctness
  alone — before the band gate is even relevant.

**Consequences**

The golden `rollup-metrics` fix must call through the injected `Normalizer`
trait object rather than reimplement the transform; that's intentional and
mirrors a realistic "call the provided normalization service, don't hand-roll
it" API contract.

---

## ADR-007: The real anti-escape control is two-stage compile-isolation (the grep is defense-in-depth only)

**Status:** Accepted

**Context**

A candidate patch could try to read held-out material — the reference oracle,
`SALT`/`JOIN_SALT`, or the gate thresholds themselves — via a compile-time
`include!` / `include_str!` / `include_bytes!` / `#[path]` /
`#[cfg_attr(.., path = ..)]` reaching into `harness/src`, defeating a gate or
overfitting to the expected answer without doing the real algorithmic work.

**Decision**

`run_eval.py`'s Stage 1 (`stage1_compile_isolation`) copies **only** the
`analytics` crate into a throwaway directory — no `harness/`, no `tasks/`, no
workspace root — and runs `cargo build --offline --lib` there *before* Stage 2
ever runs a test. A compile-time reach into `harness/` cannot resolve when
`harness/` is not on disk, so the isolated build fails and the grade returns
reward `0.0` at Stage 1.

**Rationale**

The logged grep (`GREP_RE` in `run_eval.py`) is pattern-matching on patch text
and is retained as a fast, transparent pre-filter — it also flags runtime
`std::env`/`std::fs` reaches that compile fine in isolation and so are *not* a
Stage-1 concern — but it is not the control that actually stops an escape: a
sufficiently obfuscated spelling could in principle dodge a regex. The
compile-isolation guarantee is structural, not pattern-matching — the isolated
compile has nothing to `include!`, no matter how the reach is spelled.
`harness/schema.md` §4 documents this explicitly, and the four `escape-*`
adversarial patches (`kind: isolation` in `adversarial/manifest.json`) are the
regression proof, each caught at the grep today and each would additionally
fail Stage 1 if the grep were removed.

**Consequences**

A future compile-time escape vector doesn't need a new grep rule to be caught
— it needs the isolated directory to happen to contain the target file, which
it structurally never will.

---

## ADR-008: Held-out salts, `PERF_SEED` removal, reset-by-reconstruction, disjoint per-size inputs

**Status:** Accepted

**Context**

Distinct from the compile-time escape in ADR-007, several other overfitting
vectors exist: reading the seed at runtime to precompute an answer;
reconstructing the probe's salt to fake a correct-looking output without
calling the real probe; a patch smuggling edits into the harness/tests/gates
themselves; or reusing the same input across the three swept sizes so an
implementation could special-case per exact input instead of solving the
general case.

**Decision — four independent controls, none of which alone is sufficient**

1. **`PERF_SEED` removal.** `gen::take_seed()` (`harness/src/gen.rs`) reads the
   env var once, then calls `std::env::remove_var("PERF_SEED")` before the
   candidate's function under test ever runs — patched code cannot read the
   seed at runtime even if it tried.
2. **Held-out salts.** `JOIN_SALT` (`gen.rs`) and `SALT` (`probe.rs`,
   `pub(crate)`) exist only in the harness crate, never in `analytics/src`, an
   env var, or any file the candidate could read at runtime or compile time
   (ADR-006, ADR-007).
3. **Reset-by-reconstruction.** `build_workspace()` re-extracts every
   `HELD_OUT` path (`harness`, `tasks`, `Cargo.toml`/`.lock`,
   `rust-toolchain.toml`, `.cargo`, `analytics/Cargo.toml`, `Dockerfile`) from
   `git archive HEAD` **over** the candidate's applied-patch tree, so even an
   edit to a held-out file that somehow cleared the scope guard is silently
   reverted before Stage 1 runs.
4. **Disjoint per-size inputs.** Each swept size in `instance_join.rs` /
   `instance_rollup.rs` draws its own seed
   (`seed.wrapping_add(i * 0x9E3779B97F4A7C15)`), so the three inputs compared
   by `ratio_gate`/`band_gate` are independently generated, not the same input
   scaled — a candidate can't special-case "if this exact input, return this
   exact output" across the sizes a growth-shape gate depends on.

**Consequences**

None of these four is redundant with the others — each closes a distinct
overfitting vector (runtime seed read, salt reconstruction, harness tampering,
per-size memoization). Together they mean the only way to pass every gate is
to do the real, general-case algorithmic work.

---

## ADR-009: Honest, non-curated commit history

**Status:** Accepted

**Context**

Task 10's calibration pass produced a real mistake: `f3856ad` ("Tighten join
ratio bound to 1.9") tightened `join-sessions`'s ratio bound on the untested
assumption that hashing stays ~linear per doubling with no further slack
needed. Measurement showed the golden's real per-doubling ratio (~2.0)
exceeds 1.9, so the golden scored `0.0` — a correct fix was being rejected.
`1f597be` reverted the bound to `3.0`. It would have been easy to squash this
into one clean "add join gate at 3.0" commit and hide that the number was ever
wrong.

**Decision**

Keep the revert as its own commit, with a message that states what was tried,
what broke, and why the reverted value is correct
(`git log --oneline` shows `f3856ad` then `1f597be` as two separate, real
commits — not squashed, not amended away).

**Rationale**

Calibrating a threshold against a measured, seed-jittery quantity
(hash-collision-dependent comparison counts) is inherently iterative in real
performance engineering — arriving at `3.0` by first trying and rejecting
`1.9` is the honest process, not a detour from it. A curated history that
only shows the final value would misrepresent how the bound was derived
(measurement against the golden, not first-principles reasoning) and would
delete the exact evidence (ADR-001's "Calibration history") that documents why
`3.0` and not something tighter is the right bound.

**Consequences**

This repository's history contains one real "got a bound wrong, measured,
fixed it" cycle. The same practice — no squashing, no rewriting past commits
to look cleaner than the work actually was — applies to every commit in this
task and beyond.
