use crate::probe::{CloneProbe, CountedKey};
use analytics::model::{Event, Session};

pub struct SplitMix64 {
    state: u64,
}
impl SplitMix64 {
    pub fn new(seed: u64) -> Self {
        SplitMix64 { state: seed }
    }
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

const JOIN_SALT: u64 = 0xA3D8_1C09_44F7_62E5; // held-out; makes key partition non-reconstructable

pub fn take_seed() -> u64 {
    let s = std::env::var("PERF_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0xC0FFEE);
    std::env::remove_var("PERF_SEED"); // patched code cannot read it afterward
    s
}

fn join_key(raw: u64, card: u64) -> u64 {
    (raw ^ JOIN_SALT).wrapping_mul(0x9E3779B97F4A7C15) % card // salted → non-reconstructable
}

pub fn join_inputs_plain(n: usize, seed: u64) -> (Vec<Event<u64>>, Vec<Session<u64>>) {
    let card = (n / 4).max(1) as u64;
    let mut r = SplitMix64::new(seed);
    let events = (0..n)
        .map(|i| Event {
            id: i as u64,
            key: join_key(r.next_u64(), card),
        })
        .collect();
    let sessions = (0..n)
        .map(|i| Session {
            id: i as u64,
            key: join_key(r.next_u64(), card),
        })
        .collect();
    (events, sessions)
}
pub fn join_inputs(n: usize, seed: u64) -> (Vec<Event<CountedKey>>, Vec<Session<CountedKey>>) {
    let (e, s) = join_inputs_plain(n, seed);
    (
        e.into_iter()
            .map(|x| Event {
                id: x.id,
                key: CountedKey::new(x.key),
            })
            .collect(),
        s.into_iter()
            .map(|x| Session {
                id: x.id,
                key: CountedKey::new(x.key),
            })
            .collect(),
    )
}
pub fn join_inputs_same_key(n: usize) -> (Vec<Event<u64>>, Vec<Session<u64>>) {
    // shape: all-same-key
    (
        (0..n)
            .map(|i| Event {
                id: i as u64,
                key: 0,
            })
            .collect(),
        (0..n)
            .map(|i| Session {
                id: i as u64,
                key: 0,
            })
            .collect(),
    )
}

pub const U: u64 = 16;
pub fn rollup_inputs(n: usize, seed: u64) -> Vec<Event<u64>> {
    let mut r = SplitMix64::new(seed);
    (0..n)
        .map(|i| {
            let key = if (i as u64) < U {
                i as u64
            } else {
                r.next_u64() % U
            }; // saturate 0..15
            Event { id: i as u64, key }
        })
        .collect()
}

pub fn summarize_values(n: usize, seed: u64) -> Vec<u64> {
    let mut r = SplitMix64::new(seed);
    (0..n).map(|_| r.next_u64() % 1000).collect()
}
pub fn summarize_inputs(n: usize, seed: u64) -> Vec<CloneProbe> {
    summarize_values(n, seed)
        .into_iter()
        .map(CloneProbe::new)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix64_is_deterministic() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn splitmix64_different_seeds_diverge() {
        let mut a = SplitMix64::new(1);
        let mut b = SplitMix64::new(2);
        assert_ne!(a.next_u64(), b.next_u64());
    }

    #[test]
    fn rollup_inputs_has_exactly_16_unique_keys() {
        let events = rollup_inputs(1024, 7);
        let mut keys: Vec<u64> = events.iter().map(|e| e.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 16);
    }

    #[test]
    fn rollup_inputs_saturates_for_small_n() {
        // even a tiny n should not panic and should not exceed 16 unique keys
        let events = rollup_inputs(3, 7);
        let mut keys: Vec<u64> = events.iter().map(|e| e.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert!(keys.len() <= 16);
    }

    #[test]
    fn join_inputs_wraps_same_plain_keys() {
        let (plain_e, plain_s) = join_inputs_plain(20, 3);
        let (wrapped_e, wrapped_s) = join_inputs(20, 3);
        for (p, w) in plain_e.iter().zip(wrapped_e.iter()) {
            assert!(w.key == CountedKey::new(p.key));
        }
        for (p, w) in plain_s.iter().zip(wrapped_s.iter()) {
            assert!(w.key == CountedKey::new(p.key));
        }
    }

    #[test]
    fn take_seed_reads_and_removes_env_var() {
        std::env::set_var("PERF_SEED", "12345");
        assert_eq!(take_seed(), 12345);
        assert!(std::env::var("PERF_SEED").is_err());
        // second call falls back to the default since the var is gone
        assert_eq!(take_seed(), 0xC0FFEE);
    }

    #[test]
    fn join_inputs_same_key_yields_one_key() {
        let (events, sessions) = join_inputs_same_key(10);
        let mut keys: Vec<u64> = events.iter().map(|e| e.key).collect();
        keys.extend(sessions.iter().map(|s| s.key));
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 1);
    }
}
