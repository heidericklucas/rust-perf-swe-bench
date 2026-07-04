use analytics::summarize::summarize_records;
use harness::{assert as gate, gen, meter, reference};

#[test]
fn summarize_avoids_needless_clones() {
    let seed = gen::take_seed();
    let n = 1024usize;
    let recs = gen::summarize_inputs(n, seed);
    let vals = gen::summarize_values(n, seed);
    let expected = reference::summarize(&vals);
    // canary on a throwaway (golden clones 0, so canary must not use the real call)
    meter::reset();
    meter::arm();
    let _ = recs[0].clone();
    meter::disarm();
    assert!(
        meter::count() > 0,
        "meter canary: CloneProbe clone not counted"
    );
    meter::reset();
    meter::arm();
    let got = summarize_records(&recs);
    meter::disarm();
    assert_eq!(got, expected, "summarize correctness");
    assert!(
        gate::ceiling_gate(meter::count(), (n as u64) / 8),
        "needless clones: {}",
        meter::count()
    ); // n/8 = 128
}
