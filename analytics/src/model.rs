pub struct Event<K> {
    pub id: u64,
    pub key: K,
}
pub struct Session<K> {
    pub id: u64,
    pub key: K,
}
pub trait Normalizer {
    fn normalize(&self, key: u64) -> u64;
}
pub trait Record {
    fn value(&self) -> u64;
}
