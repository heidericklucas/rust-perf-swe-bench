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
