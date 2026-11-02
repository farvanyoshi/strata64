//! Data-only control debug contract; evaluators implement their own transitions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreparedSnapshot {
    pub target: Option<usize>,
    pub remaining: u8,
    pub length: u8,
    pub words: [u32; 12],
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FetchCounters {
    pub primary: u64,
    pub preparation: u64,
    pub loop_hits: u64,
}
