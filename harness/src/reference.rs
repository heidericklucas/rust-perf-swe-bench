use crate::probe::salted;
use analytics::model::{Event, Session};
use std::collections::HashMap;

pub fn join(events: &[Event<u64>], sessions: &[Session<u64>]) -> Vec<(u64, Vec<u64>)> {
    let mut idx: HashMap<u64, Vec<u64>> = HashMap::new();
    for e in events {
        idx.entry(e.key).or_default().push(e.id);
    }
    let mut out: Vec<(u64, Vec<u64>)> = sessions
        .iter()
        .map(|s| {
            let mut v = idx.get(&s.key).cloned().unwrap_or_default();
            v.sort_unstable();
            (s.id, v)
        })
        .collect();
    out.sort_unstable_by_key(|(sid, _)| *sid);
    out
}
pub fn rollup(events: &[Event<u64>]) -> Vec<(u64, u64)> {
    let mut counts: HashMap<u64, u64> = HashMap::new();
    for e in events {
        *counts.entry(salted(e.key)).or_default() += 1;
    }
    let mut out: Vec<(u64, u64)> = counts.into_iter().collect();
    out.sort_unstable();
    out
}
pub fn summarize(values: &[u64]) -> (u64, u64) {
    (values.iter().sum(), values.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_matches_by_key_and_sorts() {
        let events = vec![
            Event { id: 10, key: 1 },
            Event { id: 11, key: 1 },
            Event { id: 20, key: 2 },
        ];
        let sessions = vec![Session { id: 2, key: 2 }, Session { id: 1, key: 1 }];
        let out = join(&events, &sessions);
        assert_eq!(out, vec![(1, vec![10, 11]), (2, vec![20])]);
    }

    #[test]
    fn join_missing_key_yields_empty_vec() {
        let events: Vec<Event<u64>> = vec![];
        let sessions = vec![Session { id: 1, key: 5 }];
        let out = join(&events, &sessions);
        assert_eq!(out, vec![(1, vec![])]);
    }

    #[test]
    fn rollup_counts_by_salted_key() {
        let events = vec![
            Event { id: 0, key: 3 },
            Event { id: 1, key: 3 },
            Event { id: 2, key: 7 },
        ];
        let out = rollup(&events);
        let mut expected: Vec<(u64, u64)> = vec![(salted(3), 2), (salted(7), 1)];
        expected.sort_unstable();
        assert_eq!(out, expected);
    }

    #[test]
    fn summarize_sums_and_counts() {
        assert_eq!(summarize(&[1, 2, 3, 4]), (10, 4));
        assert_eq!(summarize(&[]), (0, 0));
    }
}
