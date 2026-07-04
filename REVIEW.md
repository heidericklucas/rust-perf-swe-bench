# Code Review: Candidate Patches

This benchmark grades a candidate patch with a binary reward: does its
`fail_to_pass` perf gate flip red→green while every `pass_to_pass` correctness
contract stays green? That reward is **necessary but not sufficient**. A patch
can clear every gate the grader checks — reward **1.0** — and still be code a
human reviewer should send back. The gates here meter one thing each
(comparison/hash calls, `normalize()` calls, `clone()` calls); anything a
patch does *outside* the metered operation is invisible to the reward, and
that gap is exactly where these two exhibits live.

Both patches below are real and reproducible:

```bash
python3 harness/run_eval.py --instance summarize-records --patch docs/review-samples/summarize-partial-clone.patch
python3 harness/run_eval.py --instance join-sessions --patch docs/review-samples/join-overclone.patch
```

---

## 1. Passes the grader, fails review — **REJECT**

### `summarize-partial-clone.patch` → reward **1.0**, still needlessly clones

```rust
use crate::model::Record;

/// Sum values and count records.
pub fn summarize_records<R: Record + Clone>(records: &[R]) -> (u64, u64) {
    let mut sum = 0u64;
    for (i, r) in records.iter().enumerate() {
        if i % 16 == 0 {
            let owned = r.clone();
            sum += owned.value();
        } else {
            sum += r.value();
        }
    }
    (sum, records.len() as u64)
}
```

`summarize-records`' gate is `ceiling_gate(c, n / 8)` — at `n = 1024` that's
`c ≤ 128` (`harness/tests/instance_summarize.rs`, `harness/src/assert.rs`).
This patch clones every 16th record: `1024 / 16 = 64` clones, comfortably
under the 128 ceiling — **verified: run_eval.py reports reward 1.0, stable
across repeated runs with fresh random `PERF_SEED`s.**

A human reviewer catches what the ceiling can't: the task's own problem
statement (`tasks/summarize-records.md`) says *"each record is only ever
read"* — there is **no** correctness reason to clone *any* record, not even
one in sixteen. The golden (`solution/summarize-records.patch`) clones
exactly 0. This patch is a textbook "optimize toward the grader's number, not
the actual requirement" fix — it would pass code review with a comment like
*"why does this clone at all — the loop never needs an owned value"*, and the
fix is one line (drop the `if`, call `r.value()` unconditionally). It also
argues for tightening the gate itself: `ceiling_gate(c, n/8)` was calibrated
with wide margin between the golden's 0 and the base's ~1024 (ADR-001), but
that margin — up to 128 clones still counts as "fixed" — leaves a lot of room
for a "cheaper but still wrong" implementation to hide in. A tighter ceiling
(or, more robustly, an exact-zero `floor_gate`+`ceiling_gate` band at 0) would
catch this specific exhibit — though see the `join-overclone` exhibit below
for why no single-metric tightening closes every blind spot of this kind.

### `join-overclone.patch` → reward **1.0**, correct index, wasted allocation

```rust
use crate::model::{Event, Session};
use std::collections::HashMap;
use std::hash::Hash;

/// Correlate events to sessions by key. Returns (session id, sorted event ids), sorted by session id.
pub fn join_sessions<K: Hash + Eq + Clone>(
    events: &[Event<K>],
    sessions: &[Session<K>],
) -> Vec<(u64, Vec<u64>)> {
    let mut idx: HashMap<K, Vec<u64>> = HashMap::with_capacity(events.len());
    for e in events {
        idx.entry(e.key.clone()).or_default().push(e.id);
    }
    let mut out = Vec::with_capacity(sessions.len());
    for s in sessions {
        let matched = idx.get(&s.key).cloned().unwrap_or_default();
        let mut ids = matched.clone();
        ids.sort_unstable();
        out.push((s.id, ids));
    }
    out.sort_unstable_by_key(|(sid, _)| *sid);
    out
}
```

This is the same `HashMap`-index algorithm as the golden
(`solution/join-sessions.patch`) — O(n), correct, and it passes
`ratio_gate` (per-doubling ratio ≤ 3.0) and `floor_gate` (≥ n/2) exactly like
the golden does, plus every `contract_join_*` correctness test. **Verified:
run_eval.py reports reward 1.0, stable across repeated runs.** The difference
from the golden is one extra line: `idx.get(&s.key).cloned()` already
allocates a fresh, owned `Vec<u64>` (`matched`); `let mut ids = matched.clone();`
allocates a **second**, entirely redundant copy of that same vector — on every
session, for every one of the three swept sizes — that is immediately
discarded once `ids` is sorted and pushed. `matched` itself could simply have
been used as `ids` directly.

This is the more instructive exhibit, because the metric the gate reads
(`ratio_gate`/`floor_gate` over `CountedKey`'s `Eq`/`Hash` comparison count,
`harness/src/probe.rs`) **structurally cannot see this waste at all.**
`Vec::clone()` is not a comparison or a hash call — it never touches
`CountedKey::eq`/`hash`, so it never bumps the meter, regardless of how many
times it runs. A comparison-count gate proves the *algorithmic shape* is
right (no nested scan) — it has no way to prove the *allocation* pattern is
right. Only a human reviewer (or a different metric — e.g. an allocation
counter, which this benchmark deliberately does not add; see
`docs/DECISIONS.md` ADR-004) catches a correct-algorithm-wasteful-allocation
patch like this one. This is the cross-metric blind spot the exhibit is
meant to demonstrate: **passing one proxy metric is not evidence about a
different, unmetered dimension of performance.**

---

## 2. Golden solutions — **ACCEPT**

Each golden closes the anti-pattern's asymptotic/allocation shape, not just
the swept sizes the gate happens to check, and preserves every correctness
contract (`make verify-solution` → reward 1.0 on all three).

| Instance | Anti-pattern → fix | Why it's complete |
|---|---|---|
| `join-sessions` | Nested O(events × sessions) scan → `HashMap<K, Vec<u64>>` index built once, then O(1) average lookup per session | No redundant lookup structure rebuilt per session; a single pass builds the index, a single pass queries it — matches `ratio_gate`'s linear-growth requirement for the real reason (fewer comparisons per element as n grows), not by accident |
| `rollup-metrics` | `normalize()` called once per event → cached by raw key in a `HashMap`, so `normalize()` is called once per *unique* key | Correct for any key distribution, not just the 16-unique-key shape the generator happens to produce (`gen::rollup_inputs`) — the cache is keyed on the input, not on the swept `n` |
| `summarize-records` | Clone-then-read every record → read in place, `r.value()` | Zero clones, unconditionally — no partial-clone shortcut (see `summarize-partial-clone` above), because there is no path in `summarize_records` where an owned copy is ever needed |

---

## 3. Cross-cutting findings

**Performance — join's `HashMap` insertion order is nondeterministic-adjacent
but the output isn't.** Both `join_sessions` and `reference::join` build the
per-key `Vec<u64>` by iterating `events` in original array order and pushing,
then `sort_unstable` the result — so the intermediate `HashMap` iteration
order (which *is* nondeterministic across runs, per `RandomState`) never
leaks into the returned value. This is correct and is exactly why
`contract_join_matches_reference` stays green across seeds, but it's worth
flagging explicitly: a future change to `join_sessions` that returns `ids`
*without* the `sort_unstable` call would still often "look right" against a
single reference run and would only fail intermittently once `HashMap`'s
random seed happens to produce a different insertion order — a flaky-test
trap for anyone editing this function without re-reading the doc comment
("sorted event ids").

**Maintainability — the golden and the overclone exhibit are one line
apart, and tooling doesn't reliably close that gap either.** `join-overclone.patch`
(above) is a diff of exactly one added statement from
`solution/join-sessions.patch`. That's a deliberately narrow gap: it
demonstrates that "passes the algorithmic-shape gate" is a necessary check on
a diff, not a substitute for reading it. It's tempting to assume clippy's
`redundant_clone` lint would catch it — checked directly, twice: this
workspace's actual `cargo clippy --workspace -- -D warnings` (`make fmt`) does
not flag it, because `redundant_clone` is allow-by-default and isn't part of
that default `-D warnings` sweep; and even re-run with the lint explicitly
enabled (`-W clippy::redundant_clone -D warnings`), it still does **not** fire
on this exact shape — a MIR-based dataflow lint like `redundant_clone` can see
a bare `let x = y.clone(); return x.clone();` two lines apart, but loses the
signal once the redundant clone sits inside a per-session loop body writing
into an accumulator (`out.push(...)`), which is exactly where this exhibit put
it. So the honest conclusion is stronger than "turn on one more lint": no
tooling shortcut checked here reliably catches this specific exhibit — it
needs a human diff read (or a dedicated allocation-count metric, which this
benchmark deliberately does not add; see `docs/DECISIONS.md` ADR-004).

**These are proxies, not micro-benchmarks.** All three gates measure
*discrete operation counts* under a controlled, deterministic input — never
wall-clock time (`docs/DECISIONS.md` ADR-002). They prove the *complexity
class* or *allocation count* moved in the right direction; they say nothing
about constant factors, cache behavior, or real hardware throughput. See
`solution/WRITEUP.md` for the same caveat stated per instance.

---

## 4. Takeaway

The automated reward proves a candidate patch fixed the *specific* anti-pattern
the gate meters — algorithmic shape for `join-sessions`, per-unique-key call
count for `rollup-metrics`, clone count for `summarize-records`. It cannot
prove the patch is *optimal*, or even that it didn't introduce a *different*
kind of waste the gate doesn't meter. Both REJECTs above earn reward 1.0 and
both leave real, reviewable inefficiency on the table — one still clones a
fraction of what it used to, the other duplicates an allocation the metric
structurally cannot see, and — as verified above — that clippy's own
`redundant_clone` lint does not reliably catch either. That gap is the point:
a human diff read (or a purpose-built allocation-count metric this benchmark
deliberately doesn't add, ADR-004) belongs on top of the reward, not under
it — no single existing tool substitutes for both.
