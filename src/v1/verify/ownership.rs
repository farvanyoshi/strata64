//! Checked generation-bound producer/release/acquire proof protocol.
use super::{
    VerificationResult as Result,
    analysis::Budget,
    checker::CheckedInvariants,
    inputs::{AnalysisIdentity, AnalysisInputs, ControlIntent, ControlProposal},
    model::{Space, TagAction, error},
    state::{AnalysisState, Execution, OwnedObject, Ownership},
};
use crate::v1::{
    Descriptor, Opcode,
    deployment::{ContextId, RangeKind},
};
use std::collections::BTreeSet;
#[derive(Clone, Debug)]
/// Necessary producer conditions over every checked pre-wait source. This
/// neither promises completion nor authorizes a release or receiver access.
pub struct ProducerEvidence {
    identity: AnalysisIdentity,
    sites: Vec<ProducerSite>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProducerSite {
    context: ContextId,
    target: ContextId,
    base: u64,
    bytes: u64,
    wait_pc: usize,
    allocation_pc: usize,
    operation: Opcode,
    tag: u8,
}
impl ProducerEvidence {
    pub fn identity(&self) -> AnalysisIdentity {
        self.identity
    }
    pub fn sites(&self) -> &[ProducerSite] {
        &self.sites
    }
}
impl ProducerSite {
    pub fn context(&self) -> ContextId {
        self.context
    }
    pub fn target(&self) -> ContextId {
        self.target
    }
    pub fn object_base(&self) -> u64 {
        self.base
    }
    pub fn object_bytes(&self) -> u64 {
        self.bytes
    }
    pub fn wait_pc(&self) -> usize {
        self.wait_pc
    }
    pub fn allocation_pc(&self) -> usize {
        self.allocation_pc
    }
    pub fn operation(&self) -> Opcode {
        self.operation
    }
    pub fn tag(&self) -> u8 {
        self.tag
    }
}
pub(super) fn pointer(o: &OwnedObject, to: ContextId) -> u64 {
    (2u64 << 60) | ((o.core as u64) << 48) | ((to.thread as u64) << 46) | o.base
}
pub(super) fn begin(
    s: &AnalysisState,
    p: &ControlProposal,
    inputs: &AnalysisInputs<'_>,
) -> Result<()> {
    prove(s, p, inputs)?;
    let ControlIntent::BeginOwnership { base, .. } = p.intent else {
        unreachable!()
    };
    if let Some((_, _, old)) = s
        .ownership
        .iter()
        .find(|o| o.core == p.context.core && o.base == base)
        .and_then(|o| o.state.transfer())
    {
        let live = s.contexts.values().any(|c| {
            std::iter::once(&c.bank)
                .chain(c.suspended.iter().map(|u| &u.bank))
                .any(|b| {
                    b.resources
                        .tags
                        .iter()
                        .chain(&b.resources.dma)
                        .flatten()
                        .any(|q| q.release == Some(old))
                })
        }) || s
            .mailboxes
            .values()
            .flatten()
            .any(|m| m.release == Some(old));
        if live {
            return Err(error(
                "ownership retirement",
                "prior release still has a live send or message",
                "consume the send acknowledgement and release message before reusing the object",
            ));
        }
    }
    Ok(())
}
pub(super) fn release(
    s: &AnalysisState,
    p: &ControlProposal,
    inputs: &AnalysisInputs<'_>,
) -> Result<()> {
    let selected = inputs.for_core(p.context.core)?;
    let inputs = &selected;
    let ControlIntent::PublishOwnership { base } = p.intent else {
        return Err(error(
            "ownership release",
            "not a release site",
            "use a publish proposal",
        ));
    };
    let o = s
        .ownership
        .iter()
        .find(|o| o.core == p.context.core && o.base == base)
        .ok_or_else(|| {
            error(
                "ownership release",
                "missing object",
                "declare the transferable range",
            )
        })?;
    let Ownership::Transferring { from, to, request } = o.state else {
        return Err(error(
            "ownership release",
            "not a pending producer transfer",
            "begin and consume the producer allocation first",
        ));
    };
    let c = &s.contexts[&p.context];
    let b = &inputs.program().bundles()[&p.at_pc];
    let i = &b.instructions[0];
    if from != p.context
        || !s.ownership_receipts.contains(&request)
        || b.instructions.len() != 1
        || i.opcode != Opcode::MboxSend
        || i.guard != 0
        || c.bank.r(i.ra).range.singleton() != Some((to.core as u64) * 4 + to.thread as u64)
        || c.bank.r(i.rb).range.singleton() != Some(pointer(o, to))
        || c.bank.r(i.ra).poison
        || c.bank.r(i.rb).poison
    {
        return Err(error(
            "ownership release",
            "release lacks a matching consuming receipt and exact standalone mailbox send",
            "send the canonical object pointer to its declared receiver after dma.wait",
        )
        .at(p.context, p.at_pc, None));
    }
    Ok(())
}
pub(super) fn capture_release(
    before: &AnalysisState,
    after: &mut AnalysisState,
    id: ContextId,
    pc: usize,
) -> Result<()> {
    let c = after.contexts.get_mut(&id).unwrap();
    for q in c
        .bank
        .resources
        .tags
        .iter_mut()
        .flatten()
        .filter(|q| q.site == pc && q.operation == Opcode::MboxSend && q.release.is_none())
    {
        if let Some(o)=before.ownership.iter().find(|o|matches!(o.state,Ownership::Released {from,to,..} if from==id && q.operands[0].range.singleton()==Some(to.core as u64*4+to.thread as u64) && q.operands[1].range.singleton()==Some(pointer(o,to)))) {
            let (_,_,request)=o.state.transfer().unwrap();
            if before.contexts.values().any(|c|std::iter::once(&c.bank).chain(c.suspended.iter().map(|u|&u.bank)).any(|b|b.resources.tags.iter().chain(&b.resources.dma).flatten().any(|q|q.release==Some(request)))) || before.mailboxes.values().flatten().any(|m|m.release==Some(request)) {
                return Err(error("ownership release","duplicate generation-bound release send","issue one release message per object transfer"));
            }
            q.release=Some(request);
        }
    }
    Ok(())
}
fn prove(
    s: &AnalysisState,
    p: &ControlProposal,
    inputs: &AnalysisInputs<'_>,
) -> Result<ProducerSite> {
    let selected = inputs.for_core(p.context.core)?;
    let inputs = &selected;
    let fail = |detail| {
        error("handoff producer",detail,"use an owned full-size linear DMA allocation and its matching consuming dma.wait; producer evidence alone does not authorize the receiver").at(p.context,p.at_pc,None)
    };
    let ControlIntent::BeginOwnership {
        base,
        target,
        dma,
        tag,
    } = p.intent
    else {
        return Err(fail("site is not a producer begin"));
    };
    let c = s
        .contexts
        .get(&p.context)
        .ok_or_else(|| fail("producer context is absent"))?;
    let object = s
        .ownership
        .iter()
        .find(|o| o.core == p.context.core && o.base == base && o.kind == RangeKind::Owned)
        .ok_or_else(|| fail("transferable object is absent"))?;
    for c in s.contexts.values() {
        for bank in std::iter::once(&c.bank).chain(c.suspended.iter().map(|u| &u.bank)) {
            if let Some(cache) = &bank.resources.cache
                && cache.remote.iter().any(|(line, f)| {
                    cache.dirty.contains(&cache.set(*line))
                        && f.space == Space::Local(p.context.core)
                        && f.starts.min() < object.base + object.bytes
                        && (base as u128) < f.starts.max() as u128 + f.bytes as u128
                })
            {
                return Err(fail(
                    "possible dirty cached copy must be flushed before ownership transfer",
                ));
            }
        }
    }
    if s.identity != inputs.identity()
        || !matches!(c.execution, Execution::Running)
        || c.pc != p.at_pc
        || c.bank.handler
        || c.suspended.is_some()
        || object.state.holder() != Some(p.context)
        || !dma
        || !s.contexts.contains_key(&target)
    {
        return Err(fail(
            "begin lacks its exact running producer, current ownership or DMA tag bank",
        ));
    }
    let wait = inputs
        .program()
        .bundles()
        .get(&p.at_pc)
        .ok_or_else(|| fail("wait PC is not a decoded bundle"))?;
    if wait.instructions.len() != 1
        || wait.instructions[0].opcode != Opcode::DmaWait
        || wait.instructions[0].guard != 0
        || wait.instructions[0].rd != tag
    {
        return Err(fail(
            "site is not the matching unguarded consuming DMA wait; fence is nonconsuming",
        ));
    }
    let q = c
        .bank
        .resources
        .dma
        .get(tag as usize)
        .and_then(Option::as_ref)
        .ok_or_else(|| fail("wait has no live captured allocation"))?;
    if !matches!(q.operation, Opcode::DmaGet | Opcode::DmaPut)
        || q.action != TagAction::Ordinary
        || q.identity.is_none()
        || q.operands.iter().any(|v| v.poison)
    {
        return Err(fail(
            "captured allocation is not a supported unpoisoned linear DMA command",
        ));
    }
    let allocated = inputs.program().bundles().get(&q.site).is_some_and(|b| {
        b.instructions.iter().any(|i| {
            i.opcode == q.operation && matches!(i.descriptor,Descriptor::Dma{tag:t,..} if t==tag)
        })
    });
    let end = object.base as u128 + object.bytes as u128;
    let covered = q.extent.max() == q.bytes
        && q.leases.iter().any(|f| {
            f.space == Space::Local(object.core)
                && f.bytes == q.bytes
                && f.write == (q.operation == Opcode::DmaGet)
                && f.starts.max() <= object.base
                && f.starts.min() as u128 + q.extent.min() as u128 >= end
                && f.starts.min() as u128 + f.bytes as u128 >= end
        });
    if !allocated || !covered {
        return Err(fail(&format!(
            "allocation at PC {} / d{} has minimum actual extent {}, which does not prove complete coverage of object [{}, {}); a maximum lease envelope is insufficient",
            q.site,
            tag,
            q.extent.min(),
            object.base,
            end
        )));
    }
    Ok(ProducerSite {
        context: p.context,
        target,
        base,
        bytes: object.bytes,
        wait_pc: p.at_pc,
        allocation_pc: q.site,
        operation: q.operation,
        tag,
    })
}
pub(super) fn derive(
    checked: &CheckedInvariants<'_>,
    inputs: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<ProducerEvidence> {
    budget.charge(1)?;
    if checked.identity() != inputs.identity() {
        return Err(error(
            "handoff binding",
            "checked graph belongs to different inputs",
            "recheck exact code, deployment and control proposals",
        ));
    }
    let count = inputs.proposals().len();
    budget.charge(1 + count)?;
    let storage = count.saturating_mul(256);
    if storage > budget.working_limit {
        return Err(error(
            "handoff memory",
            "producer proposal traversal exceeds working storage",
            "reduce proposal count or increase the explicit memory limit",
        ));
    }
    budget.replace_memory(0, storage)?;
    let proposals: Vec<_> = inputs
        .proposals()
        .iter()
        .enumerate()
        .filter(|(_, p)| !matches!(p.intent, ControlIntent::ForgetOwnership { .. }))
        .collect();
    let mut sites = BTreeSet::new();
    let mut seen = BTreeSet::new();
    if !proposals.is_empty() {
        for state in checked.joint() {
            budget.charge(1 + proposals.len())?;
            for (index, p) in &proposals {
                if state.control_applied.contains(index)
                    || state.stage != super::state::Stage::Issue(p.context.core)
                    || state.contexts.get(&p.context).is_none_or(|c| {
                        c.pc != p.at_pc || !matches!(c.execution, Execution::Running)
                    })
                {
                    continue;
                }
                match p.intent {
                    ControlIntent::BeginOwnership { .. } => {
                        let site = prove(state, p, inputs)?;
                        if sites.insert(site) {
                            budget.replace_memory(0, 512)?;
                        }
                    }
                    ControlIntent::PublishOwnership { base } => {
                        let o = state
                            .ownership
                            .iter()
                            .find(|o| o.core == p.context.core && o.base == base)
                            .ok_or_else(|| {
                                error(
                                    "handoff release",
                                    "missing object",
                                    "retain the declared range",
                                )
                            })?;
                        if !matches!(o.state,Ownership::Transferring {from,to,request} if from==p.context && state.ownership_receipts.contains(&request) && (from==to || release(state,p,inputs).is_ok()))
                        {
                            return Err(error(
                                "handoff release",
                                "unchecked publication proposal",
                                "establish producer completion and a matching mailbox release",
                            ));
                        }
                    }
                    ControlIntent::ForgetOwnership { .. } => unreachable!(),
                }
                seen.insert(*index);
            }
        }
        for (index, p) in &proposals {
            if !seen.contains(index) {
                return Err(error(
                    "handoff producer",
                    "unreachable producer proof site",
                    "remove the stale proposal or establish it from a checked bootstrap path",
                )
                .at(p.context, p.at_pc, None));
            }
        }
    }
    Ok(ProducerEvidence {
        identity: inputs.identity(),
        sites: sites.into_iter().collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        analysis::{Certificate, infer},
        checker::check,
        domain::WordRange,
        request::Names,
        tests::fixture,
    };
    use super::*;
    use crate::v1::{image::InspectedImage, profile::MachineProfile};
    const ID: ContextId = ContextId { core: 0, thread: 0 };
    fn image(put: bool, mode: u64, fence: bool) -> InspectedImage {
        let op = if put { "dma.put" } else { "dma.get" };
        let dst = if put { "[2]" } else { "[0]" };
        let source = format!(
            "{{movi 1,0,0 {dst}}}\n{{movi 2,0,16}}\n{{{op} 1,0,2 [0]}}\n{{movi 2,0,0}}\n{}{{dma.wait 0,0,0}}\n{{halt 0,0,0}}",
            if fence { "{fence 0,0,0}\n" } else { "" }
        );
        fixture::state_model_image_with_owned(&source, mode, false, 5, true)
    }
    fn proposals(image: &InspectedImage, fence: bool) -> [ControlProposal; 2] {
        let wait = image
            .structure()
            .bundles()
            .iter()
            .find(|(_, b)| {
                b.instructions[0].opcode
                    == if fence {
                        Opcode::Fence
                    } else {
                        Opcode::DmaWait
                    }
            })
            .unwrap()
            .0;
        let halt = image
            .structure()
            .bundles()
            .iter()
            .find(|(_, b)| b.instructions[0].opcode == Opcode::Halt)
            .unwrap()
            .0;
        [
            ControlProposal {
                context: ID,
                at_pc: *wait,
                intent: ControlIntent::BeginOwnership {
                    base: 0,
                    target: ID,
                    dma: true,
                    tag: 0,
                },
            },
            ControlProposal {
                context: ID,
                at_pc: *halt,
                intent: ControlIntent::PublishOwnership { base: 0 },
            },
        ]
    }
    fn graph(input: &AnalysisInputs<'_>) -> Certificate {
        infer(
            input,
            &mut Budget::new(&Default::default()).unwrap(),
            &mut Names::default(),
        )
        .unwrap()
    }
    #[test]
    fn production_producer_evidence_checks_both_directions_and_thread_modes() {
        for mode in [0, 2] {
            for put in [false, true] {
                let image = image(put, mode, false);
                let p = MachineProfile::reference();
                let proposals = proposals(&image, false);
                let input = AnalysisInputs::new(&image, &p)
                    .unwrap()
                    .with_control_proposals(&proposals)
                    .unwrap();
                let report =
                    super::super::analyze_state_model(&input, &Default::default()).unwrap();
                assert_eq!(
                    report.checked.producer_evidence.identity(),
                    input.identity()
                );
                assert_eq!(report.checked.producer_evidence.sites().len(), 1);
                assert_eq!(
                    report.checked.producer_evidence.sites()[0].object_bytes(),
                    16
                );
                assert!(
                    !report
                        .unresolved_obligations
                        .iter()
                        .any(|p| p.contains("ownership"))
                );
            }
        }
        let image = image(false, 0, true);
        let p = MachineProfile::reference();
        let proposals = proposals(&image, true);
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        assert!(
            super::super::analyze_state_model(&input, &Default::default())
                .unwrap_err()
                .obligation
                .contains("handoff producer")
        );
        println!("V1_HANDOFF_PRODUCER positives=4 fence_rejections=1");
    }
    #[test]
    fn independent_producer_proof_rejects_forged_coverage_and_wait_identity() {
        let image = image(false, 0, false);
        let p = MachineProfile::reference();
        let proposals = proposals(&image, false);
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        let c = graph(&input);
        let checked = check(
            &c,
            &input,
            &mut Budget::new(&Default::default()).unwrap(),
            &mut Names::default(),
        )
        .unwrap();
        let source = checked
            .joint()
            .find(|s| {
                s.contexts[&ID].pc == proposals[0].at_pc
                    && matches!(s.contexts[&ID].execution, Execution::Running)
                    && !s.control_applied.contains(&0)
                    && matches!(s.stage, super::super::state::Stage::Issue(0))
            })
            .unwrap();
        prove(source, &proposals[0], &input).unwrap();
        assert!(
            derive(
                &checked,
                &AnalysisInputs::new(&image, &p).unwrap(),
                &mut Budget::new(&Default::default()).unwrap()
            )
            .is_err()
        );
        for limits in [
            super::super::VerificationOptions {
                max_expansions: 1,
                ..Default::default()
            },
            super::super::VerificationOptions {
                max_transition_bytes: 1,
                ..Default::default()
            },
        ] {
            assert!(derive(&checked, &input, &mut Budget::new(&limits).unwrap()).is_err());
        }
        for mutation in 0..8 {
            let mut s = source.clone();
            let mut proposal = proposals[0];
            match mutation {
                0 => {
                    s.contexts.get_mut(&ID).unwrap().bank.resources.dma[0]
                        .as_mut()
                        .unwrap()
                        .extent = WordRange::new(0, 16, 1).unwrap()
                }
                1 => {
                    s.contexts.get_mut(&ID).unwrap().bank.resources.dma[0]
                        .as_mut()
                        .unwrap()
                        .leases[0]
                        .bytes = 0
                }
                2 => {
                    s.contexts.get_mut(&ID).unwrap().bank.resources.dma[0]
                        .as_mut()
                        .unwrap()
                        .leases[0]
                        .write = false
                }
                3 => {
                    s.contexts.get_mut(&ID).unwrap().bank.resources.dma[0]
                        .as_mut()
                        .unwrap()
                        .operands[0]
                        .poison = true
                }
                4 => {
                    s.ownership
                        .iter_mut()
                        .find(|o| o.kind == RangeKind::Owned)
                        .unwrap()
                        .state = Ownership::Unknown
                }
                5 => proposal.at_pc += 1,
                6 => {
                    if let ControlIntent::BeginOwnership { ref mut dma, .. } = proposal.intent {
                        *dma = false;
                    }
                }
                _ => {
                    if let ControlIntent::BeginOwnership { ref mut tag, .. } = proposal.intent {
                        *tag = 255;
                    }
                }
            }
            let result = std::panic::catch_unwind(|| prove(&s, &proposal, &input));
            assert!(
                result.is_ok() && result.unwrap().is_err(),
                "producer mutation {mutation}"
            );
        }
        println!("V1_HANDOFF_PRODUCER_MUTATIONS cases=8");
    }
    #[test]
    fn inferred_short_transfers_and_unreachable_claims_cannot_prove_publication() {
        let source = "{ld.lsd 8,0,0}\n{nop.n 0,0,3}\n{movi 2,0,16}\n{and 2,8,2}\n{movi 1,0,0}\n{dma.get 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
        let image = fixture::state_model_image_with_owned(source, 0, false, 5, true);
        let p = MachineProfile::reference();
        let proposals = proposals(&image, false);
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        let error = super::super::analyze_state_model(&input, &Default::default()).unwrap_err();
        assert_eq!(error.obligation, "handoff producer");
        assert!(error.detail.contains("minimum actual extent"));
        let image = fixture::state_model_image_with_owned(
            "{halt 0,0,0}\n{dma.wait 0,0,0}",
            0,
            false,
            5,
            true,
        );
        let proposals = [ControlProposal {
            context: ID,
            at_pc: 1,
            intent: ControlIntent::BeginOwnership {
                base: 0,
                target: ID,
                dma: true,
                tag: 0,
            },
        }];
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        let error = super::super::analyze_state_model(&input, &Default::default()).unwrap_err();
        assert_eq!(error.obligation, "handoff producer");
        assert!(error.detail.contains("unreachable"));
        println!("V1_HANDOFF_BOUNDARIES short_transfer_rejections=1 unreachable_rejections=1");
    }
}
