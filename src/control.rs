//! Data-only control debug contract; evaluators implement their own transitions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreparedSnapshot {
    pub target: Option<usize>,
    pub remaining: u8,
    pub length: u8,
    pub words: [u32; 12],
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FetchCounters {
    pub primary: u64,
    pub preparation: u64,
    pub loop_hits: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopSnapshot {
    pub started: bool,
    pub interval: Option<(usize, usize)>,
    pub tags: [Option<usize>; 128],
    pub words: [u32; 128],
}
impl Default for LoopSnapshot {
    fn default() -> Self {
        Self {
            started: false,
            interval: None,
            tags: [None; 128],
            words: [0; 128],
        }
    }
}
