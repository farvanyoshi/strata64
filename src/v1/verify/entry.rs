//! Read-only projection of the one unified analysis state. No constructor can
//! accept asserted banks, substitute inputs, age clocks or fabricate a handler.
pub use super::state::EntryKind;
use super::{
    inputs::AnalysisIdentity,
    recovery::FaultView,
    state::{AnalysisState, Execution},
    wait::WaitView,
};
use crate::v1::deployment::ContextId;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EntryFacts {
    identity: AnalysisIdentity,
    context: ContextId,
    pc: usize,
    kind: EntryKind,
    handler: bool,
    suspended: bool,
    execution: String,
    wait: Option<WaitView>,
    fault: Option<FaultView>,
}
impl EntryFacts {
    pub(crate) fn view(s: &AnalysisState, id: ContextId) -> Self {
        let c = &s.contexts[&id];
        let execution = match c.execution {
            Execution::Running => "running",
            Execution::Delay(_) => "delay",
            Execution::Waiting => "blocked-wait",
            Execution::Draining(_) => "draining",
            Execution::HandlerFetch(_) => "handler-fetch",
            Execution::ResumeFetch(_) => "resume-fetch",
            Execution::Halted => "halted",
            Execution::Faulted => "faulted",
            Execution::DoubleFault => "double-fault",
        }
        .into();
        Self {
            identity: s.identity,
            context: id,
            pc: c.pc,
            kind: c.entry,
            handler: c.bank.handler,
            suspended: c.suspended.is_some(),
            execution,
            wait: c.waiting().map(WaitView::view),
            fault: c
                .suspended
                .as_ref()
                .map(|u| FaultView::view(u, matches!(c.execution, Execution::DoubleFault))),
        }
    }
    pub fn identity(&self) -> AnalysisIdentity {
        self.identity
    }
    pub fn context(&self) -> ContextId {
        self.context
    }
    pub fn pc(&self) -> usize {
        self.pc
    }
    pub fn kind(&self) -> EntryKind {
        self.kind
    }
    pub fn is_handler(&self) -> bool {
        self.handler
    }
    pub fn has_suspended_bank(&self) -> bool {
        self.suspended
    }
    pub fn execution(&self) -> &str {
        &self.execution
    }
    pub fn wait(&self) -> Option<&WaitView> {
        self.wait.as_ref()
    }
    pub fn fault(&self) -> Option<&FaultView> {
        self.fault.as_ref()
    }
}
