use analytics::join::join_sessions;
use harness::{assert as gate, gen, meter, reference};

fn canon(mut v: Vec<(u64, Vec<u64>)>) -> Vec<(u64, Vec<u64>)> {
    for (_, ids) in v.iter_mut() {
        ids.sort_unstable();
    }
    v.sort_unstable_by_key(|(sid, _)| *sid);
    v
}

#[test]
fn join_meets_complexity_bound() {
    let seed = gen::take_seed(); // read once; PERF_SEED removed before patched code runs
    let mut counts = Vec::new();
    for i in 0..3u32 {
        let n = 256usize << i; // 256,512,1024
        let s = seed.wrapping_add((i as u64).wrapping_mul(0x9E3779B97F4A7C15)); // disjoint per size
        let (ev, se) = gen::join_inputs(n, s);
        let (evp, sep) = gen::join_inputs_plain(n, s);
        let expected = reference::join(&evp, &sep);
        meter::reset();
        meter::arm();
        let got = join_sessions(&ev, &se);
        meter::disarm();
        assert_eq!(canon(got), expected, "join correctness at n={}", n);
        let c = meter::count();
        assert!(
            gate::floor_gate(c, (n as u64) / 2),
            "join did ~no key work (reconstruction?): {} at n={}",
            c,
            n
        ); // floor + canary
        counts.push(c);
    }
    assert!(
        gate::ratio_gate(&counts),
        "join comparison count grows super-linearly: {:?}",
        counts
    );
}
