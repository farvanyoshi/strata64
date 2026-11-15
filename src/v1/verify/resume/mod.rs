//! Concrete verification-layer resume matching. This module never runs an
//! instruction or constructs image approval. Runtime adapters own capture trust.
use super::{
    VerificationOptions, VerificationResult as Result,
    analysis::Budget,
    contracts::DerivedResumeContracts,
    inputs::{AnalysisIdentity, AnalysisInputs},
    model::error,
    state::{Execution, Stage},
};
use crate::v1::deployment::ContextId;
mod capture;
pub(super) mod policy;
pub(crate) use capture::{ResumeAnchor, WireIdentity};
pub use capture::{ResumeBankId, ResumeCapture, ResumeRegisters, ResumeStateView};
pub use policy::{DiscardSite, RecoveryPolicyEvidence, RecoverySite};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResumeKind {
    InstructionRetry,
    ExplicitDelay,
    OriginalWait,
    QuietAlternate,
}
/// Match information for one immutable capture, not executable approval.
#[derive(Clone, Debug)]
pub struct ValidatedResume {
    identity: AnalysisIdentity,
    capture: [u8; 32],
    state: [u8; 32],
    image_epoch: u128,
    contract: [u8; 32],
    context: ContextId,
    pc: usize,
    kind: ResumeKind,
}
impl ValidatedResume {
    pub fn identity(&self) -> AnalysisIdentity {
        self.identity
    }
    pub fn capture_digest(&self) -> [u8; 32] {
        self.capture
    }
    pub fn state_digest(&self) -> [u8; 32] {
        self.state
    }
    pub fn image_epoch(&self) -> u128 {
        self.image_epoch
    }
    pub fn contract_digest(&self) -> [u8; 32] {
        self.contract
    }
    pub fn context(&self) -> ContextId {
        self.context
    }
    pub fn pc(&self) -> usize {
        self.pc
    }
    pub fn kind(&self) -> ResumeKind {
        self.kind
    }
}

/// Validate a concrete whole-deployment pre-eret snapshot against a checked
/// source alternative. No parsed facts or per-context alternative mixing.
pub fn validate_resume(
    inputs: &AnalysisInputs<'_>,
    contracts: &DerivedResumeContracts,
    view: &ResumeStateView<'_>,
    options: &VerificationOptions,
) -> Result<ValidatedResume> {
    let mut budget = Budget::new(options)?;
    contracts.validate_persisted(inputs)?;
    if view.capture.identity() != inputs.identity() {
        return Err(error(
            "resume binding",
            "capture belongs to different exact inputs",
            "recapture under the installed image and profile",
        ));
    }
    let point = view.project(inputs, &mut budget)?;
    let id = view.context;
    let c = &point.contexts[&id];
    let saved = c.suspended.as_ref().ok_or_else(|| {
        error(
            "resume boundary",
            "no suspended bank",
            "capture a drained fault boundary",
        )
    })?;
    if saved.handler_entry.is_none() {
        if !matches!(c.execution, Execution::Faulted)
            || !matches!(point.stage, Stage::Issue(_))
            || !saved.retryable
            || !c.special.retry
            || c.special.epc != saved.pc
            || !saved.bank.registers.ready.is_empty()
            || saved.bank.resources.commit_remaining != 0
        {
            return Err(error("host resume boundary", "host return is not a drained original retry", "retain the original suspension; arbitrary host EPC changes require a dedicated checked alternate contract").at(id,c.pc,None));
        }
        let mut last = None;
        for alternative in contracts.runtime_host.iter() {
            budget.charge(1)?;
            if alternative.source.phase != point.phase
                || alternative.source.stage != point.stage
                || alternative.transition.context != id
                || alternative.transition.epc != c.special.epc
            {
                continue;
            }
            match super::checker::runtime_included(&point, &alternative.source, &mut budget) {
                Ok(()) => {
                    return Ok(ValidatedResume {
                        identity: inputs.identity(),
                        capture: view.capture.digest(),
                        state: view.state_digest(&point, &mut budget)?,
                        image_epoch: view.capture.image_epoch(),
                        contract: alternative.digest,
                        context: id,
                        pc: c.special.epc,
                        kind: alternative.kind,
                    });
                }
                Err(e) if e.obligation == "invariant preservation" => last = Some(e.detail),
                Err(e) => return Err(e),
            }
        }
        return Err(error("host resume contract",&format!("no checked whole-deployment host retry matches{}",last.map(|s|format!(": {s}")).unwrap_or_default()),"restore compatible values, original request identities, deadlines, delays and scheduler state").at(id,c.pc,None));
    }
    if !matches!(c.execution, Execution::Running) || point.stage != Stage::Issue(id.core) {
        return Err(error(
            "resume boundary",
            "capture is not an instruction return boundary",
            "capture atomically before eret issue",
        )
        .at(id, c.pc, None));
    }
    let mut last = None;
    for alternative in contracts.runtime.iter() {
        budget.charge(1)?;
        if alternative.source.phase != point.phase
            || alternative.transition.context != id
            || alternative.transition.issue_pc != c.pc
            || alternative.transition.epc != c.special.epc
            || Some(alternative.transition.handler_entry) != saved.handler_entry
        {
            continue;
        }
        match super::checker::runtime_included(&point, &alternative.source, &mut budget) {
            Ok(()) => {
                let kind = alternative.kind;
                if kind == ResumeKind::QuietAlternate {
                    if !c.special.alternate || !saved.bank.quiet() {
                        return Err(error(
                            "resume recovery",
                            "alternate requires explicit authorization and a quiet suspended bank",
                            "resolve retained resources before a checked alternate",
                        ));
                    }
                } else if !saved.retryable || !c.special.retry {
                    return Err(error(
                        "resume recovery",
                        "original failure is not retryable",
                        "use checked recovery or stop; TSTATUS cannot make an external error retryable",
                    ));
                }
                let contract = contracts
                    .contracts()
                    .iter()
                    .find(|h| {
                        h.core() == inputs.handler_scope(id.core)
                            && Some(h.handler_pc()) == saved.handler_entry
                    })
                    .ok_or_else(|| {
                        error(
                            "resume contract",
                            "original handler contract is absent",
                            "recheck the installed metadata",
                        )
                    })?;
                return Ok(ValidatedResume {
                    identity: inputs.identity(),
                    capture: view.capture.digest(),
                    state: view.state_digest(&point, &mut budget)?,
                    image_epoch: view.capture.image_epoch(),
                    contract: contract.digest(),
                    context: id,
                    pc: c.special.epc,
                    kind,
                });
            }
            Err(e) if e.obligation == "invariant preservation" => last = Some(e.detail),
            Err(e) => return Err(e),
        }
    }
    Err(error("resume contract", &format!("no complete checked return alternative matches{}", last.map(|s| format!(": {s}")).unwrap_or_default()), "restore compatible values, resources, identities and scheduler state; do not combine alternatives").at(id, c.pc, None))
}

#[cfg(test)]
mod tests;
