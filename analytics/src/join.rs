use crate::model::{Event, Session};
use std::hash::Hash;

/// Correlate events to sessions by key. Returns (session id, sorted event ids), sorted by session id.
pub fn join_sessions<K: Hash + Eq + Clone>(
    events: &[Event<K>],
    sessions: &[Session<K>],
) -> Vec<(u64, Vec<u64>)> {
    let mut out = Vec::with_capacity(sessions.len());
    for s in sessions {
        let mut ids = Vec::new();
        for e in events {
            if e.key == s.key {
                ids.push(e.id);
            }
        }
        ids.sort_unstable();
        out.push((s.id, ids));
    }
    out.sort_unstable_by_key(|(sid, _)| *sid);
    out
}
