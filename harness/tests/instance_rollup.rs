use analytics::rollup::rollup_metrics;
use harness::probe::CountingNormalizer;
use harness::{assert as gate, gen, meter, reference};

#[test]
fn rollup_calls_normalize_per_unique_key() {
    let seed = gen::take_seed();
    for i in 0..3u32 {
        let n = 256usize << i;
        let s = seed.wrapping_add((i as u64).wrapping_mul(0x9E3779B97F4A7C15));
        let ev = gen::rollup_inputs(n, s); // exactly 16 unique keys
        let expected = reference::rollup(&ev);
        meter::reset();
        meter::arm();
        let got = rollup_metrics(&ev, &CountingNormalizer::new());
        meter::disarm();
        assert_eq!(got, expected, "rollup correctness at n={}", n);
        let calls = meter::count();
        assert!(
            calls > 0,
            "meter canary: normalize never counted at n={}",
            n
        ); // canary
        assert!(
            gate::band_gate(calls, 12, 64),
            "normalize calls out of band: {} at n={}",
            calls,
            n
        );
    }
}
