# WRITEUP: Anti-Patterns and Golden Fixes

This is a grader-side document — it is never shown to the model. Each section
covers one instance: the anti-pattern in the base implementation, why it's
slow in asymptotic terms, the golden fix, and the deterministic metric that
proves the fix. A closing note explains, deliberately and up front, what these
metrics are *not* proving.

---

## Instance 1: `join-sessions`

**Anti-pattern.** `join_sessions` (base, `analytics/src/join.rs`) correlates
events to sessions with a nested scan:

```rust
for s in sessions {
    let mut ids = Vec::new();
    for e in events {
        if e.key == s.key {
            ids.push(e.id);
        }
    }
    ...
}
```

**Why it's slow.** For `n` events and `n` sessions this is O(n²) — every
session re-scans the entire event list. Doubling the input size quadruples
the work: `harness/src/gen.rs`'s `join_key` distributes keys over a
`(n/4).max(1)`-sized keyspace, so the nested scan's per-doubling cost ratio
sits at exactly **4.0** (2² — genuinely quadratic, not an artifact of a
degenerate all-same-key input).

**Golden fix (`solution/join-sessions.patch`).** Build a `HashMap<K, Vec<u64>>`
index once — one pass over `events`, `O(n)` amortized inserts — then look up
each session's matching ids in that index — one pass over `sessions`,
`O(1)` amortized per lookup. Total work is `O(events + sessions)`, not
`O(events × sessions)`.

**Deterministic metric.** `harness/tests/instance_join.rs` wraps every key in
`CountedKey` (`harness/src/probe.rs`), which bumps a thread-local meter on
every `Eq`/`Hash` call, and sweeps n = 256/512/1024. Two gates apply
(`harness/src/assert.rs`):

- `ratio_gate`: every adjacent per-doubling ratio in the swept counts must be
  `≤ 3.0`. The base's ~4.0 fails it; the golden's measured ~1.98–2.02 (hashing
  plus the occasional collision-driven extra `Eq` call push it slightly above
  the theoretical linear doubling of 2.0) clears it with margin on both sides
  — see `docs/DECISIONS.md` ADR-001 for the measured profile and ADR-005 for
  why a ratio, not an absolute count, is the right assertion shape here.
- `floor_gate(c, n/2)`: an anti-shortcut canary. A reconstruction that
  side-steps real key comparisons (e.g. reconstructing output from array
  position instead of key equality) would produce a suspiciously flat,
  "linear-looking" count that still clears `ratio_gate` for the wrong reason;
  the floor requires the candidate to have actually done key-comparison work
  proportional to the input.

---

## Instance 2: `rollup-metrics`

**Anti-pattern.** `rollup_metrics` (base, `analytics/src/rollup.rs`) calls
`norm.normalize(e.key)` inside the per-event loop, unconditionally:

```rust
for e in events {
    let bucket = norm.normalize(e.key);
    *counts.entry(bucket).or_default() += 1;
}
```

**Why it's slow.** `gen::rollup_inputs` (`harness/src/gen.rs`) saturates at
exactly `U = 16` unique keys regardless of `n` — this instance's whole point
is that the *distinct* work is small and fixed, but the base pays the
normalization cost once per **event**, not once per **unique key**. At
n = 1024 that's ~1024 calls to do work that only has 16 distinct outcomes —
`O(n)` normalization for an operation whose intrinsic cost is `O(U)`.

**Golden fix (`solution/rollup-metrics.patch`).** Cache `normalize()`'s result
by raw key in a `HashMap<u64, u64>`; look the cache up before calling
`normalize()` again, and only call through on a cache miss (`or_insert_with`).
The first occurrence of each unique key pays the normalize cost once; every
repeat occurrence is a cache hit and calls `normalize()` zero additional
times.

**Deterministic metric.** `harness/tests/instance_rollup.rs` counts calls to
`CountingNormalizer::normalize()` (`harness/src/probe.rs`) through the same
thread-local meter, swept over n = 256/512/1024. `band_gate(calls, 12, 64)`
applies — a **two-sided** bound, deliberately: the base's ~n calls (256 at the
smallest swept size) blows the ceiling; but a memoize-and-hardcode cheat that
calls `normalize()` zero times, or precomputes the 16 bucket values without
ever calling the real probe, would clear a ceiling-only check while not
actually doing the required per-unique-key normalization — the floor of 12
(comfortably below the golden's exact 16, with room for future jitter in key
saturation) rules that out. See `docs/DECISIONS.md` ADR-005 for why this
instance specifically needs a band, not a ceiling.

---

## Instance 3: `summarize-records`

**Anti-pattern.** `summarize_records` (base, `analytics/src/summarize.rs`)
clones every record before reading it:

```rust
for r in records {
    let owned = r.clone();
    sum += owned.value();
}
```

**Why it's slow.** `value()` only ever reads `&self` — the loop never needs
an owned copy at any point. Every iteration pays an allocation-shaped cost
(`CloneProbe::clone`, `harness/src/probe.rs`) for zero behavioral benefit: at
n = 1024 that's exactly 1024 needless clones, one per record, with no
asymptotic complexity change hiding behind them — this is pure needless work,
not a wrong Big-O.

**Golden fix (`solution/summarize-records.patch`).** Call `r.value()`
directly on the borrowed reference; drop the `.clone()` entirely. The loop's
complexity was always O(n) — the fix removes the constant-factor allocation
cost per iteration, not the asymptotic class.

**Deterministic metric.** `harness/tests/instance_summarize.rs` counts calls
to `CloneProbe::clone()` at a single size, n = 1024, and asserts
`ceiling_gate(count, n / 8)` = `ceiling_gate(count, 128)`. The golden's exact
0 sits far under the ceiling; the base's ~1024 sits ~8x over it. This gate is
deliberately **one-sided**: 0 clones is the correct answer and there's no
"too few" failure mode to defend against here, unlike `rollup-metrics`'s
memoization risk — see `docs/DECISIONS.md` ADR-005.

---

## Honest note: these are proxies, not micro-benchmarks

Every gate above meters a **discrete operation count** — comparisons, hash
calls, `normalize()` calls, `clone()` calls — under a controlled, seeded
input, never wall-clock duration (`docs/DECISIONS.md` ADR-002). That's a
deliberate choice: op-counts are exactly reproducible (modulo `join-sessions`'
documented `HashMap`-seed jitter) and immune to container scheduling noise,
which a timing-based gate on shared CI hardware is not.

The tradeoff is real, and worth stating plainly: these metrics prove
*algorithmic shape* (linear vs. quadratic growth, calls per unique key,
clones per record) moved in the right direction. They say **nothing** about
constant factors below the metered operation — cache locality, allocator
internals, branch prediction, SIMD-friendliness, or actual wall-clock
throughput on real hardware. A patch that clears every gate here is proven to
have fixed the *specific anti-pattern the instance targets* — it is not
proven to be the fastest possible implementation, and it is not proven free
of *other*, unmetered inefficiencies. `REVIEW.md`'s two exhibits
(`summarize-partial-clone`, `join-overclone`) are real, reproducible
demonstrations of exactly that gap: both score reward 1.0, and both still
leave reviewable waste on the table that no gate here was built to catch.
