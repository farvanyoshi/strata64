//! Conservative final-byte deployment verification. Parsing and partial analyses
//! cannot construct approval. The public approval path is introduced only with
//! its independently checked resource, proof and resume obligations.
pub mod domain;
pub mod entry;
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
}
impl Default for VerificationOptions {
    fn default() -> Self {
        Self {
            solver: ProofSolver::Builtin,
            max_expansions: 1_000_000,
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
mod memory;
mod model;
mod transfer;
pub use memory::{DynamicCheck, DynamicCheckKind};

mod analysis;
mod proofs;
/// Checked analysis evidence. This is deliberately not executable approval:
/// handler/resume and external ownership contracts still have completion gates.
#[derive(Clone, Debug)]
pub struct CheckedReport {
    pub expansions: usize,
    pub checked_edges: usize,
    pub entry_facts: usize,
    pub core_writeback_envelopes: Vec<[[u16; 4]; 7]>,
    pub dynamic_checks: Vec<DynamicCheck>,
}
pub fn analyze_v1(
    image: &super::image::InspectedImage,
    profile: &super::profile::MachineProfile,
    options: &VerificationOptions,
) -> VerificationResult<CheckedReport> {
    let checked = analysis::analyze(image, profile, options)?;
    Ok(CheckedReport {
        expansions: checked.expansions,
        checked_edges: checked.checked_edges,
        entry_facts: checked.contexts.iter().map(|c| c.facts.len()).sum(),
        core_writeback_envelopes: checked.core_peaks,
        dynamic_checks: checked
            .contexts
            .iter()
            .flat_map(|c| c.evidence.dynamic.iter().cloned())
            .collect(),
    })
}
