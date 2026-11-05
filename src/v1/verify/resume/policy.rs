//! Return/discard permissions derived only from the sealed checked graph.
use super::super::{checker::CheckedInvariants, kernel, state::AnalysisState};
use super::*;
use crate::v1::{Opcode, diagnostic::Cause};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct RecoveryPolicyEvidence {
    identity: AnalysisIdentity,
    returns: Vec<RecoverySite>,
    discards: Vec<DiscardSite>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RecoverySite {
    context: ContextId,
    handler: usize,
    pc: usize,
    original: usize,
    restart: usize,
    kind: ResumeKind,
    irreversible: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DiscardSite {
    context: ContextId,
    handler: usize,
    pc: usize,
    dma: bool,
    tag: u8,
    may_error: bool,
    irreversible: bool,
}
impl RecoveryPolicyEvidence {
    pub fn identity(&self) -> AnalysisIdentity {
        self.identity
    }
    pub fn returns(&self) -> &[RecoverySite] {
        &self.returns
    }
    pub fn discards(&self) -> &[DiscardSite] {
        &self.discards
    }
}
impl RecoverySite {
    pub fn context(&self) -> ContextId {
        self.context
    }
    pub fn handler_pc(&self) -> usize {
        self.handler
    }
    pub fn pc(&self) -> usize {
        self.pc
    }
    pub fn original_pc(&self) -> usize {
        self.original
    }
    pub fn restart_pc(&self) -> usize {
        self.restart
    }
    pub fn kind(&self) -> ResumeKind {
        self.kind
    }
    pub fn may_have_irreversible_effects(&self) -> bool {
        self.irreversible
    }
}
impl DiscardSite {
    pub fn context(&self) -> ContextId {
        self.context
    }
    pub fn handler_pc(&self) -> usize {
        self.handler
    }
    pub fn pc(&self) -> usize {
        self.pc
    }
    pub fn is_dma(&self) -> bool {
        self.dma
    }
    pub fn tag(&self) -> u8 {
        self.tag
    }
    pub fn may_error(&self) -> bool {
        self.may_error
    }
    pub fn may_have_irreversible_effects(&self) -> bool {
        self.irreversible
    }
}
pub(in crate::v1::verify) fn classify(
    source: &AnalysisState,
    t: kernel::ResumeTransition,
    inputs: &AnalysisInputs<'_>,
) -> Result<ResumeKind> {
    let selected = inputs.for_core(t.context.core)?;
    let inputs = &selected;
    let c = source.contexts.get(&t.context).ok_or_else(|| {
        error(
            "recovery authorization",
            "return context is absent",
            "derive the return from checked predecessor facts",
        )
    })?;
    let u = c.suspended.as_ref().ok_or_else(|| {
        error(
            "recovery authorization",
            "no original suspended bank",
            "retain the original fault boundary",
        )
    })?;
    let b = &inputs.program().bundles()[&c.pc];
    if source.identity != inputs.identity()
        || !c.bank.handler
        || !c.bank.supervisor
        || !c.bank.quiet()
        || !u.bank.registers.ready.is_empty()
        || u.bank.resources.commit_remaining != 0
        || !matches!(c.execution, Execution::Running)
        || !matches!(
            u.execution,
            Execution::Running | Execution::Delay(_) | Execution::Waiting
        )
        || u.cause == Cause::DoubleFault
        || !inputs.program().bundles().contains_key(&t.epc)
        || !inputs.program().bundles().contains_key(&u.origin_pc)
        || b.instructions.len() != 1
        || b.instructions[0].opcode != Opcode::Eret
        || b.instructions[0].guard != 0
        || !inputs
            .image()
            .handlers()
            .iter()
            .any(|h| h.pc == t.handler_entry)
        || u.handler_entry != Some(t.handler_entry)
        || t.issue_pc != c.pc
        || t.epc != c.special.epc
        || t.alternate != (c.special.epc != u.pc)
    {
        return Err(error(
            "recovery authorization",
            "return lacks its drained declared handler/decoded boundary",
            "use a checked quiet eret after fixed drain",
        ));
    }
    if t.alternate {
        if !c.special.alternate || !u.bank.quiet() {
            return Err(error(
                "recovery authorization",
                "alternate is not explicitly authorized and resource-quiet",
                "resolve retained resources before a checked quiet restart",
            ));
        }
        if let Some(f) = &u.failure {
            let d = u
                .discarded
                .iter()
                .find(|d| d.identity == f.identity)
                .ok_or_else(|| {
                    error(
                        "recovery history",
                        "selected failed allocation has no terminal discard history",
                        "retain the failure and checked discard instead of inventing rollback",
                    )
                })?;
            if !d.status.may_error()
                || d.status.may_pending()
                || (
                    d.dma,
                    d.tag,
                    d.site,
                    d.operation,
                    d.bytes,
                    d.max_progress,
                    &d.progress,
                ) != (
                    f.dma,
                    f.tag,
                    f.site,
                    f.operation,
                    f.bytes,
                    f.max_progress,
                    &f.progress,
                )
            {
                return Err(error(
                    "recovery history",
                    "failed allocation and terminal history disagree",
                    "retain exact original identity, status and external progress",
                ));
            }
        }
        return Ok(ResumeKind::QuietAlternate);
    }
    if !u.retryable
        || !c.special.retry
        || matches!(
            u.cause,
            Cause::Deadline | Cause::External | Cause::DoubleFault
        )
    {
        return Err(error(
            "recovery authorization",
            "original cause forbids automatic retry",
            "stop or use an explicit checked quiet alternate",
        ));
    }
    if let Some(w) = &u.wait {
        if w.request
            .is_some_and(|r| source.request(t.context, r).is_none())
            || w.fence
                .iter()
                .any(|r| source.request(t.context, *r).is_none())
        {
            return Err(error(
                "recovery identity",
                "retry names a retired wait allocation",
                "do not consume or reissue a discarded generation",
            ));
        }
        Ok(ResumeKind::OriginalWait)
    } else if matches!(u.execution, Execution::Delay(_)) {
        Ok(ResumeKind::ExplicitDelay)
    } else {
        Ok(ResumeKind::InstructionRetry)
    }
}
pub(in crate::v1::verify) fn derive(
    checked: &CheckedInvariants<'_>,
    inputs: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<RecoveryPolicyEvidence> {
    if checked.identity() != inputs.identity() {
        return Err(error(
            "recovery binding",
            "checked graph belongs to different inputs",
            "recheck the exact image/deployment",
        ));
    }
    let mut returns = BTreeSet::new();
    let mut discards = BTreeSet::new();
    for edge in checked.resumes() {
        budget.charge(1)?;
        let t = edge.transition;
        let kind = classify(edge.source, t, inputs)?;
        let u = edge.source.contexts[&t.context].suspended.as_ref().unwrap();
        if returns.insert(RecoverySite {
            context: t.context,
            handler: t.handler_entry,
            pc: t.issue_pc,
            original: u.origin_pc,
            restart: t.epc,
            kind,
            irreversible: u.failure.as_ref().is_some_and(|f| f.progress.irreversible)
                || u.discarded.iter().any(|d| d.progress.irreversible)
                || u.bank
                    .resources
                    .tags
                    .iter()
                    .chain(&u.bank.resources.dma)
                    .flatten()
                    .any(|q| q.progress.irreversible),
        }) {
            budget.replace_memory(0, 256)?;
        }
    }
    if inputs
        .members()
        .iter()
        .any(|(_, i)| !i.handlers().is_empty())
    {
        for point in checked.joint() {
            budget.charge(1)?;
            let Some(id) = kernel::issuing_context(point, inputs) else {
                continue;
            };
            let selected = inputs.for_core(id.core)?;
            let inputs = &selected;
            let c = &point.contexts[&id];
            let b = &inputs.program().bundles()[&c.pc];
            if b.instructions.last().unwrap().opcode != Opcode::TagCancel {
                continue;
            }
            let i = b.instructions.last().unwrap();
            let u = c.suspended.as_ref().ok_or_else(|| {
                error(
                    "discard authorization",
                    "discard has no saved context",
                    "enter a checked handler first",
                )
            })?;
            let handler = u.handler_entry.ok_or_else(|| {
                error(
                    "discard authorization",
                    "discard has no original handler",
                    "retain checked dispatch provenance",
                )
            })?;
            let dma = i.ra != 0;
            let q = if dma {
                u.bank.resources.dma[i.rd as usize].as_ref()
            } else {
                u.bank.resources.tags[i.rd as usize].as_ref()
            }
            .ok_or_else(|| {
                error(
                    "discard authorization",
                    "discard names a free tag",
                    "discard only the original terminal allocation",
                )
            })?;
            if !c.bank.handler
                || !c.bank.supervisor
                || q.status.may_pending()
                || q.status.terminal().is_none()
            {
                return Err(error(
                    "discard authorization",
                    "discard is not a terminal handler-only transition",
                    "wait for a proven terminal outcome without replaying external work",
                ));
            }
            if discards.insert(DiscardSite {
                context: id,
                handler,
                pc: c.pc,
                dma,
                tag: i.rd,
                may_error: q.status.may_error(),
                irreversible: q.progress.irreversible,
            }) {
                budget.replace_memory(0, 256)?;
            }
        }
    }
    Ok(RecoveryPolicyEvidence {
        identity: inputs.identity(),
        returns: returns.into_iter().collect(),
        discards: discards.into_iter().collect(),
    })
}
