//! Data-only host trap record; evaluation and draining are implemented separately.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Data = 1,
    Fetch = 2,
    Poison = 3,
    Varint = 4,
    Deadline = 5,
    Illegal = 6,
}
pub fn cause(reason: &str) -> Cause {
    if reason.contains("invalid return target") || reason.contains("invalid prepared branch target")
    {
        Cause::Fetch
    } else if reason.contains("poison") {
        Cause::Poison
    } else if reason.contains("varint") {
        Cause::Varint
    } else if reason.contains("deadline") {
        Cause::Deadline
    } else if reason.contains("address")
        || reason.contains("local accesses")
        || reason.contains("overlapping")
    {
        Cause::Data
    } else {
        Cause::Illegal
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub cause: Cause,
    pub pc: usize,
    pub reason: String,
    pub issue_cycle: u64,
    pub ready_cycle: u64,
}
pub fn architectural(reason: &str) -> bool {
    !matches!(
        reason,
        "cycle limit exceeded" | "completion time overflow" | "deadline overflow"
    )
}
