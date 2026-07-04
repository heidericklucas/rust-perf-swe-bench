pub fn ratio_gate(counts: &[u64]) -> bool {
    counts
        .windows(2)
        .all(|w| (w[1] as f64) / (w[0].max(1) as f64) <= 3.0)
}
pub fn band_gate(c: u64, floor: u64, ceil: u64) -> bool {
    c >= floor && c <= ceil
}
pub fn ceiling_gate(c: u64, ceil: u64) -> bool {
    c <= ceil
}
pub fn floor_gate(c: u64, floor: u64) -> bool {
    c >= floor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_gate_true_within_bound() {
        assert!(ratio_gate(&[100, 200, 400]));
    }

    #[test]
    fn ratio_gate_false_when_exceeded() {
        assert!(!ratio_gate(&[100, 400, 1600]));
    }

    #[test]
    fn band_gate_true_inside() {
        assert!(band_gate(16, 12, 64));
    }

    #[test]
    fn band_gate_false_below() {
        assert!(!band_gate(0, 12, 64));
    }

    #[test]
    fn band_gate_false_above() {
        assert!(!band_gate(256, 12, 64));
    }

    #[test]
    fn ceiling_gate_true_under() {
        assert!(ceiling_gate(0, 128));
    }

    #[test]
    fn ceiling_gate_false_over() {
        assert!(!ceiling_gate(1024, 128));
    }

    #[test]
    fn floor_gate_true_over() {
        assert!(floor_gate(200, 128));
    }

    #[test]
    fn floor_gate_false_under() {
        assert!(!floor_gate(0, 128));
    }
}
