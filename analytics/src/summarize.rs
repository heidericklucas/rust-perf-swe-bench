use crate::model::Record;

/// Sum values and count records.
pub fn summarize_records<R: Record + Clone>(records: &[R]) -> (u64, u64) {
    let mut sum = 0u64;
    for r in records {
        let owned = r.clone();
        sum += owned.value();
    }
    (sum, records.len() as u64)
}
