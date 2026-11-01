//! Data-only host trap record; evaluation and draining are implemented separately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub pc: usize,
    pub reason: String,
    pub issue_cycle: u64,
    pub ready_cycle: u64,
}
pub fn architectural(reason:&str)->bool {
    !matches!(reason,"cycle limit exceeded"|"completion time overflow"|"deadline overflow")
}
