//! Conservative final-byte deployment verification. Parsing and partial analyses
//! cannot construct approval. The public approval path is introduced only with
//! its independently checked resource, proof and resume obligations.
pub mod approval;
pub mod binding;
pub use approval::{VerifiedDeployment, VerifiedImage, verify_v1};
mod checker;
pub mod contracts;
pub mod domain;
pub mod entry;
mod faults;
pub mod handler;
pub mod inputs;
mod kernel;
pub mod ownership;
mod partition;
pub mod recovery;
pub(crate) mod request;
pub mod resume;
pub(crate) mod state;
pub(crate) mod time;
pub mod wait;
use super::deployment::ContextId;
use std::fmt;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProofSolver {
    #[default]
    Builtin,
    External,
}
impl ProofSolver {
    pub fn parse(s: &str) -> Result<Self, VerificationError> {
        match s {
            "builtin" => Ok(Self::Builtin),
            "external" => Ok(Self::External),
            _ => Err(VerificationError::global(
                "solver",
                "unknown proof solver",
                "select builtin or external",
            )),
        }
    }
    pub(crate) fn require_available(self) -> Result<(), VerificationError> {
        if self == Self::External {
            Err(VerificationError::global(
                "solver",
                "external proof backend unavailable in this build",
                "use --proof-solver builtin; external assistance is documented future work",
            ))
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Debug)]
pub struct VerificationOptions {
    pub solver: ProofSolver,
    pub max_expansions: usize,
    /// Conservative accounting limits, including certificate and transition storage.
    pub max_retained_bytes: usize,
    pub max_transition_bytes: usize,
}
impl Default for VerificationOptions {
    fn default() -> Self {
        Self {
            solver: ProofSolver::Builtin,
            max_expansions: 1_000_000,
            max_retained_bytes: 512 * 1024 * 1024,
            max_transition_bytes: 32 * 1024 * 1024,
        }
    }
}
impl VerificationOptions {
    pub fn validate(&self) -> VerificationResult<()> {
        self.solver.require_available()?;
        if self.max_expansions == 0 {
            return Err(VerificationError::global(
                "analysis budget",
                "zero abstract-state expansion budget",
                "increase --max-expansions (default 1000000)",
            ));
        }
        if self.max_retained_bytes == 0 || self.max_transition_bytes == 0 {
            return Err(VerificationError::global(
                "analysis memory",
                "zero retained-state or transition working-set limit",
                "provide positive memory limits (defaults: 512 MiB retained, 32 MiB working)",
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationError {
    pub context: Option<ContextId>,
    pub pc: Option<usize>,
    pub predecessor: Option<usize>,
    pub obligation: String,
    pub detail: String,
    pub remedy: String,
}
impl VerificationError {
    pub(crate) fn global(obligation: &str, detail: &str, remedy: &str) -> Self {
        Self {
            context: None,
            pc: None,
            predecessor: None,
            obligation: obligation.into(),
            detail: detail.into(),
            remedy: remedy.into(),
        }
    }
    pub(crate) fn at(mut self, context: ContextId, pc: usize, predecessor: Option<usize>) -> Self {
        self.context = Some(context);
        self.pc = Some(pc);
        self.predecessor = predecessor;
        self
    }
}
impl fmt::Display for VerificationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(c) = self.context {
            write!(f, "core {} context {} ", c.core, c.thread)?;
        }
        if let Some(pc) = self.pc {
            write!(f, "PC {pc} ")?;
        }
        if let Some(pc) = self.predecessor {
            write!(f, "(predecessor {pc}) ")?;
        }
        write!(
            f,
            "{}: {}; remedy: {}",
            self.obligation, self.detail, self.remedy
        )
    }
}
impl std::error::Error for VerificationError {}
pub type VerificationResult<T> = Result<T, VerificationError>;
pub(crate) mod memory;
pub(crate) mod model;
mod transfer;
pub use memory::{DynamicCheck, DynamicCheckKind};

mod analysis;
mod forwarding;
mod loop_proofs;
mod proofs;
mod relations;
/// Checked analysis evidence. This is deliberately not executable approval:
/// immutable image approval and combined multi-image validation are separate gates.
#[derive(Clone, Debug)]
pub struct CheckedReport {
    pub state_model_revision: u32,
    pub checker_revision: u32,
    pub unified_states: usize,
    pub entries: Vec<entry::EntryFacts>,
    pub expansions: usize,
    pub checked_edges: usize,
    pub entry_facts: usize,
    pub core_writeback_envelopes: Vec<[[u16; 4]; 7]>,
    pub dynamic_checks: Vec<DynamicCheck>,
    pub resume_contracts: contracts::DerivedResumeContracts,
    pub resume_metadata_validated: bool,
    pub handler_policy: handler::HandlerPolicyEvidence,
    pub producer_evidence: ownership::ProducerEvidence,
}
fn report(checked: analysis::CheckedAnalysis) -> CheckedReport {
    CheckedReport {
        state_model_revision: state::MODEL_REVISION,
        checker_revision: checker::REVISION,
        unified_states: checked.states,
        entries: checked.entries,
        expansions: checked.expansions,
        checked_edges: checked.checked_edges,
        resume_contracts: checked.resume_contracts,
        resume_metadata_validated: checked.resume_metadata_validated,
        handler_policy: checked.handler_policy,
        producer_evidence: checked.producer_evidence,
        entry_facts: checked.contexts.iter().map(|c| c.facts.len()).sum(),
        core_writeback_envelopes: checked.core_peaks,
        dynamic_checks: checked
            .contexts
            .iter()
            .flat_map(|c| c.evidence.dynamic.iter().cloned())
            .collect(),
    }
}
/// Model evidence includes unresolved proof policies; it never grants approval.
#[derive(Clone, Debug)]
pub struct StateModelReport {
    pub checked: CheckedReport,
    pub unresolved_obligations: Vec<String>,
}
pub fn analyze_state_model(
    inputs: &inputs::AnalysisInputs<'_>,
    options: &VerificationOptions,
) -> VerificationResult<StateModelReport> {
    let checked = analysis::analyze_model(inputs, options).map_err(|e| inputs.attribute(e))?;
    let unresolved_obligations = checked.policies.iter().cloned().collect();
    Ok(StateModelReport {
        checked: report(checked),
        unresolved_obligations,
    })
}
pub fn analyze_v1(
    image: &super::image::InspectedImage,
    profile: &super::profile::MachineProfile,
    options: &VerificationOptions,
) -> VerificationResult<CheckedReport> {
    Ok(report(analysis::analyze(image, profile, options)?))
}

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
pub(super) mod tests;

#[cfg(test)]
mod ac_tests;

#[cfg(test)]
mod be_tests;

#[cfg(test)]
mod coverage_tests;

#[cfg(test)]
mod control_audit;
#[cfg(test)]
mod local_memory_audit;
#[cfg(test)]
mod register_audit;
#[cfg(test)]
mod request_audit;
#[cfg(test)]
mod speculation_audit;
