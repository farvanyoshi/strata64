//! Read-only checked recovery evidence. This is not a resume authorization API.
use super::{
    domain::WordRange,
    state::{DiscardedRequest, FailedRequest, Suspended},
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
    original_pc: usize,
    handler_entry: Option<usize>,
    original_cause: u8,
    failure: Option<FailedRequestView>,
    discarded: Vec<DiscardedRequestView>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DiscardedRequestView {
    dma: bool,
    tag: u8,
    issue_pc: usize,
    discard_pc: usize,
    operation: Opcode,
    maximum_bytes: u64,
    maximum_progress: u64,
    progress: WordRange,
    blocks: bool,
    irreversible: bool,
    may_success: bool,
    may_error: bool,
}
impl DiscardedRequestView {
    fn view(d: &DiscardedRequest) -> Self {
        Self {
            dma: d.dma,
            tag: d.tag,
            issue_pc: d.site,
            discard_pc: d.discard_pc,
            operation: d.operation,
            maximum_bytes: d.bytes,
            maximum_progress: d.max_progress,
            progress: d.progress.confirmed,
            blocks: d.progress.blocks,
            irreversible: d.progress.irreversible,
            may_success: d.status.may_success(),
            may_error: d.status.may_error(),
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
    pub fn discard_pc(&self) -> usize {
        self.discard_pc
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
    pub fn may_have_succeeded(&self) -> bool {
        self.may_success
    }
    pub fn may_have_failed(&self) -> bool {
        self.may_error
    }
}
impl FaultView {
    pub(crate) fn view(u: &Suspended, double_fault: bool) -> Self {
        Self {
            cause: if double_fault { 11 } else { u.cause as u8 },
            original_pc: u.origin_pc,
            handler_entry: u.handler_entry,
            original_cause: u.cause as u8,
            failure: u.failure.as_ref().map(FailedRequestView::view),
            discarded: u.discarded.iter().map(DiscardedRequestView::view).collect(),
        }
    }
    pub fn cause_code(&self) -> u8 {
        self.cause
    }
    pub fn original_pc(&self) -> usize {
        self.original_pc
    }
    pub fn handler_entry(&self) -> Option<usize> {
        self.handler_entry
    }
    pub fn original_cause_code(&self) -> u8 {
        self.original_cause
    }
    pub fn failed_request(&self) -> Option<&FailedRequestView> {
        self.failure.as_ref()
    }
    pub fn discarded_requests(&self) -> &[DiscardedRequestView] {
        &self.discarded
    }
}
