use crate::model::{Event, Normalizer};
use std::collections::HashMap;

/// Bucket events by normalized key and count them.
pub fn rollup_metrics<N: Normalizer>(events: &[Event<u64>], norm: &N) -> Vec<(u64, u64)> {
    let mut counts: HashMap<u64, u64> = HashMap::new();
    for e in events {
        let bucket = norm.normalize(e.key);
        *counts.entry(bucket).or_default() += 1;
    }
    let mut out: Vec<(u64, u64)> = counts.into_iter().collect();
    out.sort_unstable();
    out
}
