use crate::meter;
use analytics::model::{Normalizer, Record};
use std::hash::{Hash, Hasher};

pub(crate) const SALT: u64 = 0x51D3_9F2A_77C1_0E4B; // held-out; never in analytics/src or env

#[derive(Clone)]
pub struct CountedKey(u64);
impl CountedKey {
    pub fn new(k: u64) -> Self {
        CountedKey(k)
    }
}
impl PartialEq for CountedKey {
    fn eq(&self, o: &Self) -> bool {
        meter::bump(1);
        self.0 == o.0
    }
}
impl Eq for CountedKey {}
impl Hash for CountedKey {
    fn hash<H: Hasher>(&self, s: &mut H) {
        meter::bump(1);
        self.0.hash(s);
    }
}

pub fn salted(key: u64) -> u64 {
    // shared by CountingNormalizer + reference
    let mut x = key ^ SALT;
    x = x.wrapping_mul(0xD6E8FEB86659FD93);
    x ^= x >> 32;
    x & 0xF
}

pub struct CountingNormalizer;
impl CountingNormalizer {
    pub fn new() -> Self {
        CountingNormalizer
    }
}
impl Default for CountingNormalizer {
    fn default() -> Self {
        Self::new()
    }
}
impl Normalizer for CountingNormalizer {
    fn normalize(&self, key: u64) -> u64 {
        meter::bump(1);
        salted(key)
    }
}

#[derive(Default)]
pub struct CloneProbe {
    value: u64,
}
impl CloneProbe {
    pub fn new(v: u64) -> Self {
        Self { value: v }
    }
}
impl Record for CloneProbe {
    fn value(&self) -> u64 {
        self.value
    }
}
impl Clone for CloneProbe {
    fn clone(&self) -> Self {
        meter::bump(1);
        Self { value: self.value }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meter;
    use analytics::model::{Normalizer, Record};
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    #[test]
    fn counted_key_eq_bumps() {
        meter::reset();
        meter::arm();
        let a = CountedKey::new(7);
        let b = CountedKey::new(7);
        let _ = a == b;
        assert_eq!(meter::count(), 1);
    }

    #[test]
    fn counted_key_hash_bumps() {
        meter::reset();
        meter::arm();
        let a = CountedKey::new(7);
        let mut h = DefaultHasher::new();
        a.hash(&mut h);
        let _ = h.finish();
        assert_eq!(meter::count(), 1);
    }

    #[test]
    fn counted_key_clone_does_not_bump() {
        meter::reset();
        meter::arm();
        let a = CountedKey::new(7);
        let _b = a.clone();
        assert_eq!(meter::count(), 0);
    }

    #[test]
    fn counting_normalizer_bumps_once_per_call() {
        meter::reset();
        meter::arm();
        let n = CountingNormalizer::new();
        let _ = n.normalize(42);
        assert_eq!(meter::count(), 1);
        let _ = n.normalize(43);
        assert_eq!(meter::count(), 2);
    }

    #[test]
    fn clone_probe_value_does_not_bump() {
        meter::reset();
        meter::arm();
        let p = CloneProbe::new(9);
        let _ = p.value();
        assert_eq!(meter::count(), 0);
    }

    #[test]
    fn clone_probe_clone_bumps() {
        meter::reset();
        meter::arm();
        let p = CloneProbe::new(9);
        let _p2 = p.clone();
        assert_eq!(meter::count(), 1);
    }
}
