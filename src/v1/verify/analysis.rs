//! One fixed-point driver and one independent inductiveness pass over complete
//! analysis states. Context projections below are derived evidence, never roots.
use super::{
    VerificationOptions, VerificationResult as Result,
    inputs::AnalysisInputs,
    kernel::{self, Transition},
    memory::Evidence,
    model::*,
    request::Names,
    state::*,
};
use crate::v1::{
    deployment::{ContextId, Deployment},
    image::InspectedImage,
    profile::MachineProfile,
};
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
    pub facts: BTreeMap<String, AnalysisState>,
    pub predecessor: BTreeMap<String, (String, String)>,
}
fn merge_evidence(a: &mut Evidence, b: Evidence) {
    a.merge(b)
}
fn locate(
    e: super::VerificationError,
    s: &AnalysisState,
    pred: Option<&(String, String)>,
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
    let mut updates: BTreeMap<String, usize> = BTreeMap::new();
    let mut queue = VecDeque::from([root.clone()]);
    let mut queued = BTreeSet::from([root]);
    while let Some(key) = queue.pop_front() {
        queued.remove(&key);
        budget.charge(1)?;
        let before = facts[&key].clone();
        let edges = kernel::successors(&before, inputs, names, budget.working_limit)
            .map_err(|e| locate(e, &before, predecessor.get(&key)))?;
        budget.charge(edges.len())?;
        for Transition { state, label, .. } in edges {
            let next = state.key();
            let changed = if let Some(previous) = facts.get_mut(&next) {
                let old_bytes = previous.estimated_bytes();
                let n = updates.entry(next.clone()).or_default();
                *n += 1;
                let changed = previous
                    .join(&state, *n > 3)
                    .map_err(|e| locate(e, &before, predecessor.get(&key)))?;
                budget.replace_memory(old_bytes, previous.estimated_bytes())?;
                changed
            } else {
                if facts.len() >= 4096 * inputs.deployment().entries().len() {
                    return Err(error(
                        "analysis memory",
                        "unified partition bound exceeded",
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
    Ok(Certificate { facts, predecessor })
}
pub(super) struct CheckedCertificate {
    edges: usize,
    contexts: Vec<ContextCertificate>,
    entries: Vec<super::entry::EntryFacts>,
    policies: BTreeSet<String>,
}
pub(super) fn check(
    c: &Certificate,
    inputs: &AnalysisInputs<'_>,
    budget: &mut Budget,
    names: &mut Names,
) -> Result<CheckedCertificate> {
    let mut initial = AnalysisState::bootstrap(inputs)?;
    initial.canonicalize();
    let claim = c.facts.get(&initial.key()).ok_or_else(|| {
        error(
            "invariant initialization",
            "missing independently derived bootstrap root",
            "do not let inference assert its own entry assumptions",
        )
    })?;
    if !initial.entails(claim) {
        return Err(error(
            "invariant initialization",
            "bootstrap is excluded by proposed facts",
            "rederive reset/ownership inputs independently",
        ));
    }
    let mut contexts: BTreeMap<_, _> = inputs
        .deployment()
        .entries()
        .iter()
        .map(|e| {
            (
                e.context,
                ContextCertificate {
                    context: e.context,
                    facts: BTreeMap::new(),
                    evidence: Evidence::default(),
                },
            )
        })
        .collect();
    let mut count = 0;
    let mut adjacency: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut entries = vec![];
    let mut policies = BTreeSet::new();
    for (index, (key, fact)) in c.facts.iter().enumerate() {
        budget.charge(1)?;
        if fact.identity != inputs.identity() || fact.key() != *key {
            return Err(error(
                "invariant identity",
                "state input binding or partition is forged",
                "check facts only against their exact inspected inputs",
            ));
        }
        if let Some(id) = kernel::issuing_context(fact, inputs) {
            let pc = fact.contexts[&id].pc;
            contexts.get_mut(&id).unwrap().facts.insert(
                ProjectionKey { pc, state: index },
                fact.contexts[&id].bank.clone(),
            );
        }
        let edges = kernel::successors(fact, inputs, names, budget.working_limit)
            .map_err(|e| locate(e, fact, c.predecessor.get(key)))?;
        budget.charge(edges.len())?;
        policies.extend(fact.policies.iter().cloned());
        for id in fact.contexts.keys() {
            entries.push(super::entry::EntryFacts::view(fact, *id));
        }
        for edge in edges {
            let next = edge.state.key();
            adjacency.entry(key.clone()).or_default().push(next.clone());
            let target = c.facts.get(&next).ok_or_else(|| {
                locate(
                    error(
                        "invariant coverage",
                        "reachable boundary/issue successor is absent",
                        "include every external,wait,drain and entry predecessor",
                    ),
                    fact,
                    c.predecessor.get(key),
                )
            })?;
            if !edge.state.entails(target) {
                return Err(locate(
                    error(
                        "invariant preservation",
                        "unified transfer is not included in its target facts",
                        "repair the register/resource/execution invariant",
                    ),
                    fact,
                    c.predecessor.get(key),
                ));
            }
            if let (Some(id), Some(pc)) = (edge.actor, edge.issue_pc) {
                let projection = contexts.get_mut(&id).unwrap();
                projection.facts.insert(
                    ProjectionKey { pc, state: index },
                    fact.contexts[&id].bank.clone(),
                );
                merge_evidence(&mut projection.evidence, edge.evidence);
            }
            count += 1;
        }
    }
    // No asserted handler/retry island may act as an independent entry root.
    let mut reachable = BTreeSet::new();
    let mut todo = vec![initial.key()];
    while let Some(key) = todo.pop() {
        if reachable.insert(key.clone()) {
            todo.extend(adjacency.remove(&key).unwrap_or_default());
        }
    }
    if reachable.len() != c.facts.len() {
        return Err(error(
            "invariant entry",
            "certificate contains facts without a bootstrap predecessor path",
            "derive every non-bootstrap entry through the common transition relation",
        ));
    }
    for ctx in contexts.values_mut() {
        ctx.evidence
            .accesses
            .sort_by_key(|(pc, slot, _)| (*pc, *slot));
        ctx.evidence.accesses.dedup();
        ctx.evidence.leases.sort_by_key(|(pc, _)| *pc);
        ctx.evidence.leases.dedup();
    }
    entries.sort();
    entries.dedup();
    Ok(CheckedCertificate {
        edges: count,
        contexts: contexts.into_values().collect(),
        entries,
        policies,
    })
}
fn combine(
    contexts: &[ContextCertificate],
    p: &MachineProfile,
    d: &Deployment,
) -> Result<Vec<[[u16; 4]; 7]>> {
    let mut peaks = vec![[[0u16; 4]; 7]; p.cores as usize];
    for c in contexts {
        for (a, b) in peaks[c.context.core as usize]
            .iter_mut()
            .flatten()
            .zip(c.evidence.peak.iter().flatten())
        {
            *a += *b as u16;
        }
    }
    let w = &p.writeback;
    let budgets = [
        w.scalar,
        w.vector,
        w.predicate_bits,
        w.branch,
        w.lc,
        w.ec,
        w.rrb,
    ];
    for (core, peak) in peaks.iter().enumerate() {
        for (bank, phases) in peak.iter().enumerate() {
            if phases.iter().any(|n| *n > budgets[bank] as u16) {
                return Err(error(
                    "whole-core writeback",
                    &format!(
                        "core {core} bank {bank} possible per-phase occupancy {phases:?} exceeds {}",
                        budgets[bank]
                    ),
                    "reschedule cross-context results or use a profile/deployment with sufficient ports",
                ));
            }
        }
    }
    // Universal envelopes intentionally include more interleavings than the owner
    // scheduler. Passing them is safe for every completion/wakeup/interrupt order.
    // No result-value or race determinism is asserted.
    for (n, a) in contexts.iter().enumerate() {
        for b in &contexts[n + 1..] {
            for (pc, lease) in &a.evidence.leases {
                for (other, _, access) in &b.evidence.accesses {
                    if lease.conflicts(access) {
                        return Err(error(
                            "cross-context lease",
                            &format!(
                                "{:?} PC {pc} lease can conflict with {:?} PC {other}",
                                a.context, b.context
                            ),
                            "use disjoint ownership or a supported checked handoff",
                        ));
                    }
                }
                for (other, lease2) in &b.evidence.leases {
                    if lease.conflicts(lease2) {
                        return Err(error(
                            "cross-context lease",
                            &format!("requests at PC {pc} and {other} can hold conflicting leases"),
                            "separate the local ownership ranges or prove an explicit transfer protocol",
                        ));
                    }
                }
            }
            for (pc, lease) in &b.evidence.leases {
                for (other, _, access) in &a.evidence.accesses {
                    if lease.conflicts(access) {
                        return Err(error(
                            "cross-context lease",
                            &format!("request PC {pc} overlaps other-context access PC {other}"),
                            "separate ownership or add a checked handoff",
                        ));
                    }
                }
            }
        }
    }
    let _ = d;
    Ok(peaks)
}
pub(crate) fn analyze_model(
    inputs: &AnalysisInputs<'_>,
    options: &VerificationOptions,
) -> Result<CheckedAnalysis> {
    let mut budget = Budget::new(options)?;
    let mut names = Names::default();
    if !inputs
        .deployment()
        .entries()
        .iter()
        .any(|e| e.pc == inputs.image().entry())
    {
        return Err(error(
            "entry coverage",
            "ELF entry is not an enabled deployment root",
            "declare its bootstrap context",
        ));
    }
    let certificate = infer(inputs, &mut budget, &mut names)?;
    let CheckedCertificate {
        edges: checked_edges,
        contexts,
        entries,
        mut policies,
    } = check(&certificate, inputs, &mut budget, &mut names)?;
    for c in &contexts {
        let env = super::memory::Environment {
            context: c.context,
            deployment: inputs.deployment(),
            profile: inputs.profile(),
            proofs: inputs.proofs(),
            ownership: None,
        };
        super::proofs::validate(c, inputs.program(), &env, &mut budget)?;
    }
    super::proofs::coverage(&contexts, inputs.proofs())?;
    let core_peaks = combine(&contexts, inputs.profile(), inputs.deployment())?;
    if !inputs.image().handlers().is_empty() || inputs.deployment().mode() & 4 != 0 {
        policies
            .insert("handler authorization and canonical resume contracts require Step 3D".into());
    }
    if !inputs.image().overlays().is_empty() {
        policies.insert(
            "overlay installation ownership requires its checked installer contract".into(),
        );
    }
    Ok(CheckedAnalysis {
        contexts,
        expansions: budget.used,
        checked_edges,
        core_peaks,
        entries,
        policies,
        states: certificate.facts.len(),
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
    if let Some(policy) = result.policies.first() {
        return Err(error(
            "unsupported obligation",
            policy,
            "finish the applicable Step 3 policy; state modelling does not grant approval",
        ));
    }
    Ok(result)
}
