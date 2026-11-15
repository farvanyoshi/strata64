//! Data-only architectural fault identities. Engines classify faults explicitly;
//! error-message text is never parsed to infer a V1 cause.
use super::deployment::ContextId;
use crate::Result;
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Data = 1,
    Fetch = 2,
    Poison = 3,
    Varint = 4,
    Deadline = 5,
    Illegal = 6,
    Resource = 7,
    Privilege = 8,
    External = 9,
    Trap = 10,
    DoubleFault = 11,
    Irq0 = 12,
    Irq1 = 13,
    Irq2 = 14,
    Irq3 = 15,
    Irq4 = 16,
    Irq5 = 17,
    Irq6 = 18,
    Irq7 = 19,
    Irq8 = 20,
    Irq9 = 21,
    Irq10 = 22,
    Irq11 = 23,
    Irq12 = 24,
    Irq13 = 25,
    Irq14 = 26,
    Irq15 = 27,
}
impl Cause {
    pub fn from_code(n: u8) -> Result<Self> {
        const ALL: [Cause; 27] = [
            Cause::Data,
            Cause::Fetch,
            Cause::Poison,
            Cause::Varint,
            Cause::Deadline,
            Cause::Illegal,
            Cause::Resource,
            Cause::Privilege,
            Cause::External,
            Cause::Trap,
            Cause::DoubleFault,
            Cause::Irq0,
            Cause::Irq1,
            Cause::Irq2,
            Cause::Irq3,
            Cause::Irq4,
            Cause::Irq5,
            Cause::Irq6,
            Cause::Irq7,
            Cause::Irq8,
            Cause::Irq9,
            Cause::Irq10,
            Cause::Irq11,
            Cause::Irq12,
            Cause::Irq13,
            Cause::Irq14,
            Cause::Irq15,
        ];
        ALL.get(n.wrapping_sub(1) as usize)
            .copied()
            .ok_or_else(|| "reserved V1 fault cause".into())
    }
    pub fn interrupt(line: u8) -> Result<Self> {
        if line >= 16 {
            return Err("interrupt line outside 0..15".into());
        }
        Self::from_code(line + 12)
    }
    pub fn interrupt_line(self) -> Option<u8> {
        if self as u8 >= 12 {
            Some(self as u8 - 12)
        } else {
            None
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagKind {
    Async,
    Dma,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TagIdentity {
    pub bank: TagKind,
    pub index: u8,
    pub generation: u128,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressUnit {
    Bytes,
    Blocks,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalProgress {
    pub tag: TagIdentity,
    pub completed: u64,
    pub unit: ProgressUnit,
    pub irreversible: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultRecord {
    pub context: ContextId,
    pub cause: Cause,
    pub pc: usize,
    pub bad_address: Option<u64>,
    pub detected_cycle: u128,
    pub ready_cycle: u128,
    pub retryable: bool,
    pub external: Option<ExternalProgress>,
    pub message: String,
}
/// Host stops do not become saved architectural faults or grant repair permission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostStop {
    CycleBudget,
    InstructionBudget,
    AnalysisBudget,
    MemoryBudget,
    NumericBudget,
    UnsupportedInstruction(String),
    InvalidInstallation(String),
}
