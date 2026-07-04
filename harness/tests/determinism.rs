use analytics::{join::join_sessions, rollup::rollup_metrics, summarize::summarize_records};
use harness::probe::CountingNormalizer;
use harness::{gen, meter, reference};

fn join_count(n: usize, s: u64) -> (u64, Vec<(u64, Vec<u64>)>) {
    let (ev, se) = gen::join_inputs(n, s);
    meter::reset();
    meter::arm();
    let got = join_sessions(&ev, &se);
    meter::disarm();
    (meter::count(), got)
}
#[test]
fn metered_calls_are_seed_reproducible() {
    for s in [1u64, 999, 123456, 0xDEADBEEF] {
        let (c1, g1) = join_count(512, s);
        let (c2, g2) = join_count(512, s);
        assert_eq!(c1, c2);
        assert_eq!(g1, g2); // count + bytes reproducible
        let ev = gen::rollup_inputs(512, s);
        assert_eq!(reference::rollup(&ev), {
            let x = rollup_metrics(&ev, &CountingNormalizer::new());
            x
        });
        let v = gen::summarize_values(300, s);
        assert_eq!(
            summarize_records(&gen::summarize_inputs(300, s)),
            reference::summarize(&v)
        );
    }
}
