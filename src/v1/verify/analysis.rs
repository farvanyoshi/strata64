//! One fixed-point driver and one independent inductiveness pass over complete
//! analysis states. Context projections below are derived evidence, never roots.
// Leave room for small asynchronous programs to cover every wait phase.
// The retained-byte/working-set and expansion budgets still apply separately.
pub(super) const PARTITIONS_PER_CONTEXT: usize = 8192;

use super::{
    VerificationOptions, VerificationResult as Result,
    inputs::AnalysisInputs,
    kernel::{self, Transition},
    memory::Evidence,
    model::*,
    partition::PartitionKey,
    request::Names,
    state::*,
};
use crate::v1::{deployment::ContextId, image::InspectedImage, profile::MachineProfile};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ProjectionKey {
    pub pc: usize,
    pub state: usize,
}
#[derive(Clone, Debug)]
pub(crate) struct ContextCertificate {
    pub context: ContextId,
    pub facts: BTreeMap<ProjectionKey, BankFacts>,
    pub evidence: Evidence,
}
#[derive(Clone, Debug)]
pub(crate) struct CheckedAnalysis {
    pub contexts: Vec<ContextCertificate>,
    pub expansions: usize,
    pub checked_edges: usize,
    pub core_peaks: Vec<[[u16; 4]; 7]>,
    pub entries: Vec<super::entry::EntryFacts>,
    pub policies: BTreeSet<String>,
    pub states: usize,
    pub resume_contracts: super::contracts::DerivedResumeContracts,
    pub resume_metadata_validated: bool,
    pub handler_policy: super::handler::HandlerPolicyEvidence,
    pub producer_evidence: super::ownership::ProducerEvidence,
}
pub(crate) struct Budget {
    remaining: usize,
    pub used: usize,
    pub retained: usize,
    pub memory_limit: usize,
    pub working_limit: usize,
}
impl Budget {
    pub fn new(options: &VerificationOptions) -> Result<Self> {
        options.validate()?;
        Ok(Self {
            remaining: options.max_expansions,
            used: 0,
            retained: 0,
            memory_limit: options.max_retained_bytes,
            working_limit: options.max_transition_bytes,
        })
    }
    pub fn charge(&mut self, n: usize) -> Result<()> {
        if n > self.remaining {
            return Err(error(
                "analysis budget",
                "abstract-state expansion limit exhausted; no approval produced",
                "simplify the CFG/resources or increase the explicit budget",
            ));
        }
        self.remaining -= n;
        self.used += n;
        Ok(())
    }
    pub fn replace_memory(&mut self, old: usize, new: usize) -> Result<()> {
        let bytes = self
            .retained
            .saturating_sub(old)
            .checked_add(new)
            .ok_or_else(|| {
                error(
                    "analysis memory",
                    "memory estimate overflow",
                    "reject this analysis",
                )
            })?;
        if bytes > self.memory_limit {
            return Err(error(
                "analysis memory",
                &format!(
                    "retained-state estimate exceeds {} bytes",
                    self.memory_limit
                ),
                "reduce state growth",
            ));
        }
        self.retained = bytes;
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Certificate {
    pub facts: BTreeMap<PartitionKey, AnalysisState>,
}
fn locate(
    e: super::VerificationError,
    s: &AnalysisState,
    pred: Option<&(PartitionKey, String)>,
) -> super::VerificationError {
    let actor = match s.stage {
        Stage::Issue(core) => s.contexts.keys().find(|id| id.core == core).copied(),
        _ => s.contexts.keys().next().copied(),
    };
    if let Some(id) = actor {
        let pc = s.contexts[&id].pc;
        let mut e = e.at(id, pc, Some(pc));
        if let Some((_, label)) = pred {
            e.detail = format!("{}; predecessor transition {label}", e.detail);
        }
        e
    } else {
        e
    }
}
pub(super) fn infer(
    inputs: &AnalysisInputs<'_>,
    budget: &mut Budget,
    names: &mut Names,
) -> Result<Certificate> {
    let mut initial = AnalysisState::bootstrap(inputs)?;
    initial.canonicalize();
    let root = initial.key();
    budget.replace_memory(0, initial.estimated_bytes())?;
    let mut facts = BTreeMap::from([(root.clone(), initial)]);
    let mut predecessor = BTreeMap::new();
    let mut updates: BTreeMap<PartitionKey, usize> = BTreeMap::new();
    let mut queue = VecDeque::from([root.clone()]);
    let mut queued = BTreeSet::from([root]);
    while let Some(key) = queue.pop_front() {
        queued.remove(&key);
        budget.charge(1)?;
        let before = facts[&key].clone();
        let edges = kernel::successors(&before, inputs, names, budget.working_limit)
            .map_err(|e| locate(e, &before, predecessor.get(&key)))?;
        budget.charge(edges.len())?;
        for Transition {
            state,
            label,
            actor,
            issue_pc,
            ..
        } in edges
        {
            let next = state.key();
            let changed = if let Some(previous) = facts.get_mut(&next) {
                let old_bytes = previous.estimated_bytes();
                let n = updates.entry(next.clone()).or_default();
                *n += 1;
                // Widen actual feedback into a PC, not every instruction
                // after a loop header. Acyclic joins keep the range produced
                // by explicit masks and address arithmetic.
                let feedback = actor
                    .zip(issue_pc)
                    .is_some_and(|(id, issued)| state.contexts[&id].pc <= issued);
                let changed = previous
                    .join(
                        &state,
                        super::model::Widening {
                            values: feedback && *n > 3,
                            time: *n > 3,
                        },
                    )
                    .map_err(|e| locate(e, &before, predecessor.get(&key)))?;
                budget.replace_memory(old_bytes, previous.estimated_bytes())?;
                changed
            } else {
                if facts.len() >= PARTITIONS_PER_CONTEXT * inputs.deployment().entries().len() {
                    let mut shapes = BTreeMap::new();
                    for s in facts.values() {
                        let c = s.contexts.values().next().unwrap();
                        *shapes
                            .entry((c.pc, c.execution.shape(), c.special.epc))
                            .or_insert(0usize) += 1;
                    }
                    let mut shapes: Vec<_> = shapes.into_iter().collect();
                    shapes.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
                    return Err(error(
                        "analysis memory",
                        &format!(
                            "unified partition bound exceeded; largest PC/execution/EPC groups: {:?}",
                            &shapes[..shapes.len().min(8)]
                        ),
                        "simplify independent execution shapes",
                    ));
                }
                budget.replace_memory(0, state.estimated_bytes())?;
                facts.insert(next.clone(), state);
                predecessor.insert(next.clone(), (key.clone(), label));
                true
            };
            if changed && queued.insert(next.clone()) {
                queue.push_back(next);
            }
        }
    }
    // Widening can make an old partition unreachable. Remove those historical
    // islands so no orphan handler/retry can appear as a proposed entry root.
    let mut live = BTreeSet::new();
    let mut todo = vec![AnalysisState::bootstrap(inputs)?.key()];
    while let Some(key) = todo.pop() {
        if live.insert(key.clone()) {
            budget.charge(1)?;
            let state = facts.get(&key).ok_or_else(|| {
                error(
                    "inference coverage",
                    "missing fixed-point successor",
                    "correct invariant inference",
                )
            })?;
            let edges = kernel::successors(state, inputs, names, budget.working_limit)?;
            budget.charge(edges.len())?;
            todo.extend(edges.into_iter().map(|e| e.state.key()));
        }
    }
    facts.retain(|key, _| live.contains(key));
    predecessor.retain(|key, _| live.contains(key));
    Ok(Certificate { facts })
}
pub(crate) fn analyze_model(
    inputs: &AnalysisInputs<'_>,
    options: &VerificationOptions,
) -> Result<CheckedAnalysis> {
    let mut budget = Budget::new(options)?;
    analyze_model_budget(inputs, &mut budget)
}
pub(super) fn analyze_model_budget(
    inputs: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<CheckedAnalysis> {
    let input_bytes = inputs.estimated_bytes();
    budget.charge(1 + input_bytes.div_ceil(64))?;
    budget.replace_memory(0, input_bytes.saturating_mul(2))?;
    let mut names = Names::default();
    for (core, image) in inputs.members() {
        if !inputs
            .deployment()
            .entries()
            .iter()
            .any(|e| core.is_none_or(|core| e.context.core == core) && e.pc == image.entry())
        {
            return Err(error(
                "entry coverage",
                "ELF entry is not an assigned bootstrap root",
                "declare its assigned bootstrap context",
            ));
        }
    }
    let certificate = infer(inputs, budget, &mut names)?;
    let checked = super::checker::check(&certificate, inputs, budget, &mut names)?;
    let contexts = checked.contexts();
    let checked_edges = checked.edges();
    let entries = checked.entries().to_vec();
    let mut policies = checked.policies().clone();
    for c in contexts {
        let selected = inputs.for_core(c.context.core)?;
        let inputs = &selected;
        let env = super::memory::Environment {
            code_regions: None,
            local_words: None,
            context: c.context,
            deployment: inputs.deployment(),
            profile: inputs.profile(),
            proofs: inputs.proofs(),
            ownership: None,
            control_reads: None,
        };
        super::proofs::validate(&checked, c.context, inputs, &env, budget)?;
    }
    for (core, image) in inputs.members() {
        super::proofs::coverage(&checked, image.proof_inputs(), core)?;
    }
    let handler_policy = super::handler::derive(&checked, inputs, budget)?;
    let producer_evidence = super::ownership::derive(&checked, inputs, budget)?;
    let resume_contracts = super::contracts::derive(&checked, inputs, budget)?;
    // Host retries are conditionally safe under the derived concrete contract.
    // Retain that required dynamic check rather than treating it as an unchecked
    // successful repair or rejecting every program with a permitted Data fault.
    let mut contexts = contexts.to_vec();
    // Terminal second faults can arise at issue or interrupt boundaries. Derive
    // the runtime stop requirement from all sealed states, never a label string.
    for state in checked.joint() {
        budget.charge(1 + state.contexts.len())?;
        for (id, context) in &state.contexts {
            if matches!(context.execution, Execution::DoubleFault)
                && let Some(evidence) = contexts.iter_mut().find(|c| c.context == *id)
                && evidence
                    .evidence
                    .dynamic
                    .insert(super::memory::DynamicCheck {
                        context: *id,
                        pc: context.pc,
                        kind: super::memory::DynamicCheckKind::DoubleFaultStop,
                    })
            {
                budget.replace_memory(0, 128)?;
            }
        }
    }

    budget.charge(1 + checked.host_resumes().len() + checked.resumes().len())?;
    for (id, pc) in checked
        .host_resumes()
        .iter()
        .map(|e| (e.transition.context, e.transition.epc))
        .chain(
            checked
                .resumes()
                .iter()
                .map(|e| (e.transition.context, e.transition.issue_pc)),
        )
    {
        if let Some(c) = contexts.iter_mut().find(|c| c.context == id) {
            c.evidence.dynamic.insert(super::memory::DynamicCheck {
                context: c.context,
                pc,
                kind: super::memory::DynamicCheckKind::ResumeContract,
            });
        }
    }
    if resume_contracts.host_contract_count() != checked.host_resumes().len()
        || resume_contracts.runtime.len() != checked.resumes().len()
    {
        return Err(error(
            "recovery coverage",
            "a checked return lacks its complete concrete contract",
            "derive every return before discharging its policy",
        ));
    }
    // Recovery obligations are now typed checked edges and private policy
    // evidence. They do not create history-string partitions in the worklist.
    // Every actual return still requires the concrete runtime check above.
    let resume_metadata_validated = match resume_contracts.validate_persisted(inputs) {
        Ok(()) => true,
        Err(e) => {
            policies.insert(format!("resume metadata requires regeneration: {e}"));
            false
        }
    };
    let core_peaks = checked.core_peaks().to_vec();
    for (_, image) in inputs.members() {
        for overlay in image.overlays() {
            budget.charge(1 + overlay.entry_targets.len())?;
            let region = image
                .regions()
                .iter()
                .find(|r| r.id == overlay.region_id)
                .unwrap();
            budget.charge(region.bytes.len().div_ceil(64))?;
            // These claims describe the candidate replacement, never permissions
            // to execute unverified future bytes or trust a staging completion.
            if crate::v1::metadata::sha256(&region.bytes) != overlay.digest
                || overlay
                    .entry_targets
                    .iter()
                    .any(|pc| !image.structure().bundles().contains_key(pc))
            {
                policies.insert(
                    "overlay digest or entry targets differ from final executable bytes".into(),
                );
            }
        }
    }
    Ok(CheckedAnalysis {
        contexts,
        expansions: budget.used,
        checked_edges,
        core_peaks,
        entries,
        policies,
        states: certificate.facts.len(),
        resume_contracts,
        resume_metadata_validated,
        handler_policy,
        producer_evidence,
    })
}
pub(crate) fn analyze(
    image: &InspectedImage,
    p: &MachineProfile,
    options: &VerificationOptions,
) -> Result<CheckedAnalysis> {
    options.validate()?;
    let inputs = AnalysisInputs::new(image, p)?;
    let result = analyze_model(&inputs, options)?;
    result.resume_contracts.validate_persisted(&inputs)?;
    if let Some(policy) = result.policies.first() {
        return Err(error(
            "unsupported obligation",
            policy,
            "finish the applicable Step 3 policy; state modelling does not grant approval",
        ));
    }
    Ok(result)
}
