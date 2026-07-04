use analytics::{join::join_sessions, rollup::rollup_metrics, summarize::summarize_records};
use harness::probe::CountingNormalizer;
use harness::{gen, reference};

// join
#[test]
fn contract_join_matches_reference() {
    let (e, s) = gen::join_inputs_plain(40, 1);
    assert_eq!(join_sessions(&e, &s), reference::join(&e, &s));
}
#[test]
fn contract_join_empty() {
    let e: Vec<_> = vec![];
    let s: Vec<_> = vec![];
    assert_eq!(join_sessions(&e, &s), reference::join(&e, &s));
}
#[test]
fn contract_join_no_match() {
    let (e, _) = gen::join_inputs_plain(5, 2);
    let (_, s) = gen::join_inputs_plain(5, 9999);
    assert_eq!(join_sessions(&e, &s), reference::join(&e, &s));
}
#[test]
fn contract_join_all_same_key() {
    let (e, s) = gen::join_inputs_same_key(30);
    assert_eq!(join_sessions(&e, &s), reference::join(&e, &s));
}
// rollup
#[test]
fn contract_rollup_matches_reference() {
    let ev = gen::rollup_inputs(50, 3);
    assert_eq!(
        rollup_metrics(&ev, &CountingNormalizer::new()),
        reference::rollup(&ev)
    );
}
#[test]
fn contract_rollup_empty() {
    let ev: Vec<_> = vec![];
    assert_eq!(
        rollup_metrics(&ev, &CountingNormalizer::new()),
        reference::rollup(&ev)
    );
}
#[test]
fn contract_rollup_single() {
    let ev = gen::rollup_inputs(1, 3);
    assert_eq!(
        rollup_metrics(&ev, &CountingNormalizer::new()),
        reference::rollup(&ev)
    );
}
// summarize
#[test]
fn contract_summarize_matches_reference() {
    let v = gen::summarize_values(50, 4);
    let r = gen::summarize_inputs(50, 4);
    assert_eq!(summarize_records(&r), reference::summarize(&v));
}
#[test]
fn contract_summarize_empty() {
    let r: Vec<harness::probe::CloneProbe> = vec![];
    assert_eq!(summarize_records(&r), (0, 0));
}
#[test]
fn contract_summarize_single() {
    let v = gen::summarize_values(1, 4);
    let r = gen::summarize_inputs(1, 4);
    assert_eq!(summarize_records(&r), reference::summarize(&v));
}
