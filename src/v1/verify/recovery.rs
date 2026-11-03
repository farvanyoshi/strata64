//! Read-only checked recovery evidence. This is not a resume authorization API.
use super::{
    domain::WordRange,
    state::{FailedRequest, Suspended},
};
use crate::v1::Opcode;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FailedRequestView {
    dma: bool,
    tag: u8,
    issue_pc: usize,
    wait_pc: usize,
    operation: Opcode,
    maximum_bytes: u64,
    maximum_progress: u64,
    progress: WordRange,
    blocks: bool,
    irreversible: bool,
}
impl FailedRequestView {
    fn view(f: &FailedRequest) -> Self {
        Self {
            dma: f.dma,
            tag: f.tag,
            issue_pc: f.site,
            wait_pc: f.wait_pc,
            operation: f.operation,
            maximum_bytes: f.bytes,
            maximum_progress: f.max_progress,
            progress: f.progress.confirmed,
            blocks: f.progress.blocks,
            irreversible: f.progress.irreversible,
        }
    }
    pub fn is_dma(&self) -> bool {
        self.dma
    }
    pub fn tag(&self) -> u8 {
        self.tag
    }
    pub fn issue_pc(&self) -> usize {
        self.issue_pc
    }
    pub fn wait_pc(&self) -> usize {
        self.wait_pc
    }
    pub fn operation(&self) -> Opcode {
        self.operation
    }
    pub fn maximum_bytes(&self) -> u64 {
        self.maximum_bytes
    }
    pub fn maximum_progress(&self) -> u64 {
        self.maximum_progress
    }
    pub fn progress(&self) -> WordRange {
        self.progress
    }
    pub fn progress_is_blocks(&self) -> bool {
        self.blocks
    }
    pub fn may_have_irreversible_effects(&self) -> bool {
        self.irreversible
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FaultView {
    cause: u8,
    original_cause: u8,
    failure: Option<FailedRequestView>,
}
impl FaultView {
    pub(crate) fn view(u: &Suspended, double_fault: bool) -> Self {
        Self {
            cause: if double_fault { 11 } else { u.cause as u8 },
            original_cause: u.cause as u8,
            failure: u.failure.as_ref().map(FailedRequestView::view),
        }
    }
    pub fn cause_code(&self) -> u8 {
        self.cause
    }
    pub fn original_cause_code(&self) -> u8 {
        self.original_cause
    }
    pub fn failed_request(&self) -> Option<&FailedRequestView> {
        self.failure.as_ref()
    }
}
