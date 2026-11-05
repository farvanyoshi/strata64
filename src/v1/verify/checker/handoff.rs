//! Permission increases are checked separately from inference's control events.
use super::super::inputs::ControlIntent;
use super::*;
use crate::v1::{Descriptor, Opcode};
fn fail() -> super::super::VerificationError {
    error(
        "handoff authorization",
        "ownership increase lacks a checked producer/release/acquire predecessor",
        "complete the matching consuming DMA wait, release its canonical object identity and publish that same mailbox message",
    )
}
fn shape(o: &Ownership) -> (u8, Option<ContextId>, Option<ContextId>) {
    match *o {
        Ownership::Owned(id) => (0, Some(id), None),
        Ownership::Unknown => (1, None, None),
        Ownership::Transferring { from, to, .. } => (2, Some(from), Some(to)),
        Ownership::Released { from, to, .. } => (3, Some(from), Some(to)),
        Ownership::Acquired { from, to, .. } => (4, Some(from), Some(to)),
    }
}
pub(super) fn check(
    before: &AnalysisState,
    after: &AnalysisState,
    input: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<()> {
    budget.charge(1 + before.ownership.len())?;
    for (old, new) in before.ownership.iter().zip(&after.ownership) {
        if shape(&old.state) == shape(&new.state) || matches!(new.state, Ownership::Unknown) {
            continue;
        }
        match new.state {
            Ownership::Transferring { from, to, request } => {
                let selected = input.for_core(from.core)?;
                let input = &selected;

                let c = before.contexts.get(&from).ok_or_else(fail)?;
                if old.state.holder() != Some(from)
                    || before.stage != Stage::Issue(from.core)
                    || !matches!(c.execution, Execution::Running)
                    || c.suspended.is_some()
                {
                    return Err(fail());
                }
                let b = &input.program().bundles()[&c.pc];
                let i = &b.instructions[0];
                if b.instructions.len() != 1 || i.opcode != Opcode::DmaWait || i.guard != 0 {
                    return Err(fail());
                }
                let q = c.bank.resources.dma[i.rd as usize]
                    .as_ref()
                    .ok_or_else(fail)?;
                if q.identity!=Some(request)||!matches!(q.operation,Opcode::DmaGet|Opcode::DmaPut)||q.action!=TagAction::Ordinary||q.operands.iter().any(|v|v.poison)
                    || !q.leases.iter().any(|f|f.space==Space::Local(old.core)&&f.write==(q.operation==Opcode::DmaGet)&&f.starts.max()<=old.base&&f.starts.min() as u128+q.extent.min() as u128>=old.base as u128+old.bytes as u128)
                    || !input.program().bundles().get(&q.site).is_some_and(|b|b.instructions.iter().any(|j|j.opcode==q.operation&&matches!(j.descriptor,Descriptor::Dma{tag,..} if tag==i.rd)))
                    || !input.proposals().iter().any(|p|p.context==from&&p.at_pc==c.pc&&matches!(p.intent,ControlIntent::BeginOwnership{base,target,dma:true,tag} if base==old.base&&target==to&&tag==i.rd)) {return Err(fail());}
            }
            Ownership::Released { from, to, request } => {
                let selected = input.for_core(from.core)?;
                let input = &selected;

                if !matches!(old.state,Ownership::Transferring{from:a,to:b,request:r} if a==from&&b==to&&r==request)
                    || !before.ownership_receipts.contains(&request)
                    || before.stage != Stage::Issue(from.core)
                {
                    return Err(fail());
                }
                let c = &before.contexts[&from];
                let b = &input.program().bundles()[&c.pc];
                let i = &b.instructions[0];
                if b.instructions.len() != 1
                    || i.opcode != Opcode::MboxSend
                    || i.guard != 0
                    || c.bank.r(i.ra).range.singleton()
                        != Some(to.core as u64 * 4 + to.thread as u64)
                    || c.bank.r(i.rb).range.singleton()
                        != Some(
                            (2u64 << 60)
                                | ((old.core as u64) << 48)
                                | ((to.thread as u64) << 46)
                                | old.base,
                        )
                {
                    return Err(fail());
                }
            }
            Ownership::Acquired { from, to, .. } => {
                let Ownership::Released {
                    from: a,
                    to: b,
                    request,
                } = old.state
                else {
                    return Err(fail());
                };
                let c = &before.contexts[&to];
                let w = c.wait.as_ref().ok_or_else(fail)?;
                let m = w.message.as_ref().ok_or_else(fail)?;
                let index = before
                    .contexts
                    .keys()
                    .position(|id| *id == to)
                    .ok_or_else(fail)?;
                if a != from
                    || b != to
                    || before.stage != Stage::Publish(index)
                    || c.suspended.is_some()
                    || !matches!(c.execution, Execution::Waiting)
                    || w.kind != WaitKind::Mailbox
                    || w.outcome != Outcome::Success
                    || !w.minimum.zero()
                    || m.release != Some(request)
                    || m.sender != Some(from)
                    || !before.ownership_receipts.contains(&request)
                    || before.mailboxes[&to].front().is_none_or(|first| first != m)
                    || m.value.range.singleton()
                        != Some(
                            (2u64 << 60)
                                | ((old.core as u64) << 48)
                                | ((to.thread as u64) << 46)
                                | old.base,
                        )
                    || before.mailboxes[&to].len() != after.mailboxes[&to].len() + 1
                {
                    return Err(fail());
                }
                for (id, old_context) in &before.contexts {
                    let new_context = &after.contexts[id];
                    for (old_bank, new_bank) in
                        std::iter::once((&old_context.bank, &new_context.bank)).chain(
                            old_context
                                .suspended
                                .iter()
                                .zip(new_context.suspended.iter())
                                .map(|(a, b)| (&a.bank, &b.bank)),
                        )
                    {
                        for (q, next) in
                            old_bank.resources.tags.iter().zip(&new_bank.resources.tags)
                        {
                            if let Some(q) = q
                                && q.release == Some(request)
                            {
                                let next = next.as_ref().ok_or_else(fail)?;
                                if q.status.may_pending()
                                    || q.progress.confirmed.min() != 8
                                    || next.release.is_some()
                                    || next.status != q.status
                                    || next.progress != q.progress
                                    || next.operands != q.operands
                                    || next.operation != q.operation
                                {
                                    return Err(fail());
                                }
                            }
                        }
                    }
                }
                if let Some(cache) = &after.contexts[&to].bank.resources.cache {
                    let start = ((2u64 << 60)
                        | ((old.core as u64) << 48)
                        | ((to.thread as u64) << 46)
                        | old.base)
                        / cache.line;
                    let end = (((2u64 << 60)
                        | ((old.core as u64) << 48)
                        | ((to.thread as u64) << 46)
                        | old.base)
                        + old.bytes
                        - 1)
                        / cache.line
                        + 1;
                    if cache.fresh.range(start..end).next().is_some() {
                        return Err(fail());
                    }
                }
            }
            Ownership::Owned(id) => {
                if !matches!(old.state,Ownership::Transferring{from,to,request} if from==id&&to==id&&before.ownership_receipts.contains(&request))
                {
                    return Err(fail());
                }
            }
            Ownership::Unknown => unreachable!(),
        }
    }
    Ok(())
}
