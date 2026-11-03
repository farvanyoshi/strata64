//! Read-only wait projection. All mutation is in the checked boundary relation.
use super::state::{Outcome, WaitFacts, WaitKind};
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WaitView {
    pc: usize,
    class: &'static str,
    budget: Option<u64>,
    remaining: Option<(u64, u64)>,
    outcome: &'static str,
}
impl WaitView {
    pub(crate) fn view(w: &WaitFacts) -> Self {
        Self {
            pc: w.pc,
            class: match w.kind {
                WaitKind::Async => "async",
                WaitKind::Dma => "dma",
                WaitKind::Mailbox => "mailbox",
                WaitKind::Fence => "fence",
            },
            budget: w.original_budget,
            remaining: w.deadline.map(|t| (t.lo, t.hi)),
            outcome: match w.outcome {
                Outcome::Pending => "pending",
                Outcome::Success => "success",
                Outcome::External => "external-error",
                Outcome::Deadline => "deadline",
            },
        }
    }
    pub fn pc(&self) -> usize {
        self.pc
    }
    pub fn class(&self) -> &str {
        self.class
    }
    pub fn original_budget(&self) -> Option<u64> {
        self.budget
    }
    pub fn remaining(&self) -> Option<(u64, u64)> {
        self.remaining
    }
    pub fn outcome(&self) -> &str {
        self.outcome
    }
}
