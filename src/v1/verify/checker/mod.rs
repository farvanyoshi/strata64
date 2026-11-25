//! Small inductiveness checker. Inference output is an untrusted proposal.
use super::{
    VerificationResult as Result,
    analysis::{Budget, Certificate, ContextCertificate, ProjectionKey},
    inputs::AnalysisInputs,
    kernel,
    memory::Evidence,
    model::*,
    partition::PartitionKey,
    request::Names,
    state::*,
};
use crate::v1::deployment::ContextId;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
mod bootstrap;
mod handoff;
mod include;
mod resources;
mod validate;
pub(crate) const REVISION: u32 = 20;

/// Runtime capture uses the same small, checker-owned inclusion relation. It
/// never invokes inference normalization, joins, widening or instruction issue.
pub(super) fn validate_runtime_state(
    s: &AnalysisState,
    inputs: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<()> {
    validate::state(s, inputs, budget)?;
    let mut peaks = vec![[[0; 4]; 7]; inputs.profile().cores() as usize];
    resources::state(s, inputs, budget, &mut peaks)
}
pub(super) fn runtime_included(
    point: &AnalysisState,
    contract: &AnalysisState,
    budget: &mut Budget,
) -> Result<()> {
    include::concrete_included(point, contract, budget)
}
/// Only this module constructs this token, after checking the complete graph.
/// It is checked analysis evidence, never executable approval.
pub(super) struct CheckedInvariants<'a> {
    identity: super::inputs::AnalysisIdentity,
    edges: usize,
    flows: Vec<CheckedFlow<'a>>,
    contexts: Vec<ContextCertificate>,
    entries: Vec<super::entry::EntryFacts>,
    policies: BTreeSet<String>,
    core_peaks: Vec<[[u16; 4]; 7]>,
    joint: &'a Certificate,
    resumes: Vec<CheckedResumeEdge<'a>>,
    host_resumes: Vec<CheckedHostEdge<'a>>,
}
pub(super) struct CheckedFlow<'a> {
    pub source: &'a AnalysisState,
    pub target: &'a AnalysisState,
    pub issued: Option<(ContextId, usize)>,
    pub post_scalars: Option<Box<[Value; 64]>>,
}
pub(super) struct CheckedHostEdge<'a> {
    pub source: &'a AnalysisState,
    pub target: &'a AnalysisState,
    pub transition: kernel::HostResumeTransition,
}
pub(super) struct CheckedResumeEdge<'a> {
    pub source: &'a AnalysisState,
    pub target: &'a AnalysisState,
    pub transition: kernel::ResumeTransition,
}
impl CheckedInvariants<'_> {
    pub fn identity(&self) -> super::inputs::AnalysisIdentity {
        self.identity
    }
    pub fn joint(&self) -> impl Iterator<Item = &AnalysisState> {
        self.joint.facts.values()
    }
    pub fn flows(&self) -> &[CheckedFlow<'_>] {
        &self.flows
    }
    pub fn resumes(&self) -> &[CheckedResumeEdge<'_>] {
        &self.resumes
    }
    pub fn host_resumes(&self) -> &[CheckedHostEdge<'_>] {
        &self.host_resumes
    }
    pub fn contexts(&self) -> &[ContextCertificate] {
        &self.contexts
    }
    pub fn edges(&self) -> usize {
        self.edges
    }
    pub fn entries(&self) -> &[super::entry::EntryFacts] {
        &self.entries
    }
    pub fn policies(&self) -> &BTreeSet<String> {
        &self.policies
    }
    pub fn core_peaks(&self) -> &[[[u16; 4]; 7]] {
        &self.core_peaks
    }
}
fn locate(
    mut e: super::VerificationError,
    s: &AnalysisState,
    path: &[(ContextId, usize, String)],
) -> super::VerificationError {
    if e.context.is_none()
        && let Some((id, c)) = s.contexts.iter().next()
    {
        e = e.at(*id, c.pc, None);
    }
    if let Some((id, pc, label)) = path.last() {
        e.predecessor = Some(*pc);
        let trace = path
            .iter()
            .map(|(id, pc, label)| format!("{:?} PC {} via {}", id, pc, label))
            .collect::<Vec<_>>()
            .join(" -> ");
        e.detail = format!("{}; checked predecessor path {}", e.detail, trace);
        let _ = (id, label);
    }
    e
}
fn storage(certificate_bytes: usize, scratch: usize, budget: &Budget) -> Result<()> {
    if certificate_bytes.saturating_add(scratch) > budget.memory_limit
        || scratch > budget.working_limit
    {
        Err(error(
            "checker memory",
            "certificate or traversal exceeds explicit storage limits",
            "reduce inferred partitions or increase the explicit memory limit",
        ))
    } else {
        Ok(())
    }
}
pub(super) fn check<'a>(
    c: &'a Certificate,
    input: &AnalysisInputs<'_>,
    budget: &mut Budget,
    names: &mut Names,
) -> Result<CheckedInvariants<'a>> {
    need_certificate_size(c, input, budget)?;
    // Validate the entire payload before interpreting any proposed index key.
    for fact in c.facts.values() {
        validate::state(fact, input, budget)?;
    }
    let bytes = c
        .facts
        .values()
        .map(AnalysisState::estimated_bytes)
        .sum::<usize>();
    storage(bytes, 0, budget)?;
    // Hand-constructed certificates enter without inference's retained-state
    // accounting. The checked token still keeps their complete graph alive.
    if budget.retained < bytes {
        budget.replace_memory(0, bytes - budget.retained)?;
    }
    for (key, fact) in &c.facts {
        if fact.key() != *key {
            return Err(error(
                "invariant identity",
                "typed partition key does not describe its state",
                "rebuild the index; keys never supply facts",
            ));
        }
    }
    let initial = bootstrap::derive(input);
    validate::state(&initial, input, budget)?;
    let root = initial.key();
    let claim = c.facts.get(&root).ok_or_else(|| {
        error(
            "invariant initialization",
            "missing independently derived bootstrap root",
            "include the architectural reset entry",
        )
    })?;
    include::included(&initial, claim, budget).map_err(|e| {
        if e.obligation != "invariant preservation" {
            return e;
        }
        error(
            "invariant initialization",
            "bootstrap is excluded by proposed facts",
            "remove unsupported reset assumptions",
        )
    })?;
    let mut queue = VecDeque::from([root.clone()]);
    let mut visited = BTreeSet::new();
    let mut discovered = BTreeSet::from([root.clone()]);
    // Paths are built here from actual checked successors, never the proposed map.
    let mut predecessor: BTreeMap<PartitionKey, (PartitionKey, ContextId, usize, String)> =
        BTreeMap::new();
    let mut count = 0;
    let mut evidence: BTreeMap<ContextId, Evidence> = BTreeMap::new();
    let mut projections: BTreeMap<ContextId, BTreeMap<ProjectionKey, BankFacts>> = BTreeMap::new();
    let mut core_peaks = vec![[[0; 4]; 7]; input.profile().cores() as usize];
    let keep_flows = input
        .members()
        .iter()
        .flat_map(|(_, i)| i.proof_inputs().inputs())
        .any(|p| matches!(p, crate::v1::deployment::ProofInput::LoopBound { .. }));
    let mut flows = vec![];
    let mut resumes = vec![];
    let mut host_resumes = vec![];
    while let Some(key) = queue.pop_front() {
        budget.charge(1)?;
        visited.insert(key.clone());
        let fact = &c.facts[&key];
        let mut path = vec![];
        let mut ancestor = &key;
        while path.len() < 8 {
            let Some((previous, id, pc, label)) = predecessor.get(ancestor) else {
                break;
            };
            path.push((*id, *pc, label.clone()));
            ancestor = previous;
        }
        path.reverse();
        resources::state(fact, input, budget, &mut core_peaks)
            .map_err(|e| locate(e, fact, &path))?;
        let issuer = kernel::issuing_context(fact, input);
        if let Some(id) = issuer {
            let selected = input.for_core(id.core)?;
            let input = &selected;
            let c = &fact.contexts[&id];
            let b = &input.program().bundles()[&c.pc];
            budget.charge(1 + usize::from(c.bank.handler) * b.instructions.len())?;
            super::handler::check_issue(b, c)
                .map_err(|e| locate(e.at(id, c.pc, None), fact, &path))?;
        }
        let edges = kernel::successors(fact, input, names, budget.working_limit)
            .map_err(|e| locate(e, fact, &path))?;
        budget.charge(edges.len())?;
        let scratch = fact
            .estimated_bytes()
            .saturating_mul(3)
            .saturating_add(
                edges
                    .iter()
                    .map(|e| e.state.estimated_bytes())
                    .sum::<usize>(),
            )
            .saturating_add(discovered.len() * 1024 + predecessor.len() * 1024);
        storage(
            bytes,
            scratch.saturating_add((resumes.len() + host_resumes.len() + flows.len()) * 256),
            budget,
        )?;
        if let Some(id) = issuer {
            projections.entry(id).or_default().insert(
                ProjectionKey {
                    pc: fact.contexts[&id].pc,
                    state: visited.len(),
                },
                fact.contexts[&id].bank.clone(),
            );
        }
        for edge in edges {
            validate::state(&edge.state, input, budget).map_err(|e| locate(e, fact, &path))?;
            handoff::check(fact, &edge.state, input, budget).map_err(|e| locate(e, fact, &path))?;
            check_resume_edge(fact, &edge, input).map_err(|e| locate(e, fact, &path))?;
            check_host_edge(fact, &edge, input, budget).map_err(|e| locate(e, fact, &path))?;
            let next = edge.state.key();
            let target = c.facts.get(&next).ok_or_else(|| {
                locate(
                    error(
                        "invariant coverage",
                        "reachable instruction/boundary successor is absent",
                        "cover all external, blocking, drain, entry and resume outcomes",
                    ),
                    fact,
                    &path,
                )
            })?;
            include::included(&edge.state, target, budget).map_err(|e| locate(e, fact, &path))?;
            if keep_flows {
                budget.replace_memory(0, 256)?;
                let post_scalars=edge.actor.zip(edge.issue_pc).and_then(|(id,from)|{
                    if input.for_core(id.core).ok()?.proofs().inputs().iter().any(|p|matches!(p,crate::v1::deployment::ProofInput::LoopBound{header,latch,..} if edge.state.contexts[&id].pc==*header&&from!=*latch)) {Some(Box::new(edge.state.contexts[&id].bank.registers.scalar.clone()))}else{None}
                });
                if let Some(values) = &post_scalars {
                    budget.replace_memory(
                        0,
                        values
                            .iter()
                            .map(|v| 256 + v.dependencies.len() * 256)
                            .sum(),
                    )?;
                }
                flows.push(CheckedFlow {
                    post_scalars,
                    source: fact,
                    target,
                    issued: if edge.label.starts_with("issue:") {
                        edge.actor.zip(edge.issue_pc)
                    } else {
                        None
                    },
                });
            }
            if let Some(transition) = edge.resume {
                storage(
                    bytes,
                    scratch.saturating_add((resumes.len() + host_resumes.len() + 1) * 256),
                    budget,
                )?;
                budget.replace_memory(0, 256)?;
                resumes.push(CheckedResumeEdge {
                    source: fact,
                    target,
                    transition,
                });
            }
            if let Some(transition) = edge.host_resume {
                storage(
                    bytes,
                    scratch.saturating_add((resumes.len() + host_resumes.len() + 1) * 256),
                    budget,
                )?;
                budget.replace_memory(0, 256)?;
                host_resumes.push(CheckedHostEdge {
                    source: fact,
                    target,
                    transition,
                });
            }
            if discovered.insert(next.clone()) {
                let (id, pc) = edge
                    .actor
                    .map(|id| (id, fact.contexts[&id].pc))
                    .unwrap_or_else(|| {
                        let (id, c) = fact.contexts.iter().next().unwrap();
                        (*id, c.pc)
                    });
                predecessor.insert(next.clone(), (key.clone(), id, pc, edge.label));
                queue.push_back(next);
            }
            if let (Some(id), Some(pc)) = (edge.actor, edge.issue_pc) {
                resources::issue(fact, id, &edge.evidence, budget)
                    .map_err(|e| locate(e, fact, &path))?;
                projections.entry(id).or_default().insert(
                    ProjectionKey {
                        pc,
                        state: visited.len(),
                    },
                    fact.contexts[&id].bank.clone(),
                );
                evidence.entry(id).or_default().merge(edge.evidence);
            }
            count += 1;
        }
    }
    if visited.len() != c.facts.len() {
        return Err(error(
            "invariant entry",
            "certificate contains partitions without a checked bootstrap predecessor path",
            "remove asserted handler/retry islands and derive every entry",
        ));
    }
    // Publication is deliberately after the entire certificate succeeds.
    let contexts = input
        .deployment()
        .entries()
        .iter()
        .map(|entry| {
            let mut e = evidence.remove(&entry.context).unwrap_or_default();
            e.accesses.sort_by_key(|(pc, slot, _)| (*pc, *slot));
            e.accesses.dedup();
            e.leases.sort_by_key(|(pc, _)| *pc);
            e.leases.dedup();
            ContextCertificate {
                context: entry.context,
                facts: projections.remove(&entry.context).unwrap_or_default(),
                evidence: e,
            }
        })
        .collect();
    let mut entries = vec![];
    let mut policies = BTreeSet::new();
    for fact in c.facts.values() {
        for id in fact.contexts.keys() {
            entries.push(super::entry::EntryFacts::view(fact, *id));
        }
        policies.extend(fact.policies.iter().cloned());
    }
    entries.sort();
    entries.dedup();
    Ok(CheckedInvariants {
        identity: input.identity(),
        edges: count,
        flows,
        contexts,
        entries,
        policies,
        core_peaks,
        joint: c,
        resumes,
        host_resumes,
    })
}
fn check_resume_edge(
    source: &AnalysisState,
    edge: &kernel::Transition,
    input: &AnalysisInputs<'_>,
) -> Result<()> {
    let expected = kernel::issuing_context(source, input).and_then(|id| {
        let selected = input.for_core(id.core).ok()?;
        let input = &selected;
        let c = &source.contexts[&id];
        let b = &input.program().bundles()[&c.pc];
        if b.instructions.last().unwrap().opcode != crate::v1::Opcode::Eret
            || !matches!(
                edge.state.contexts[&id].execution,
                Execution::ResumeFetch(_)
            )
        {
            return None;
        }
        let u = c.suspended.as_ref()?;
        Some(kernel::ResumeTransition {
            context: id,
            handler_entry: u.handler_entry?,
            issue_pc: c.pc,
            epc: c.special.epc,
            alternate: c.special.epc != u.pc,
        })
    });
    if edge.resume != expected {
        return Err(error(
            "checked resume edge",
            "typed return provenance differs from the decoded source and checked destination",
            "derive handler, EPC and return kind independently from predecessor facts",
        ));
    }
    if let Some(t) = expected {
        let a = source.contexts[&t.context].suspended.as_ref().unwrap();
        let b = edge.state.contexts[&t.context]
            .suspended
            .as_ref()
            .ok_or_else(|| {
                error(
                    "checked resume edge",
                    "fetch transition lost its suspended bank",
                    "retain resources through the explicit resume fetch",
                )
            })?;
        if a.handler_entry != b.handler_entry
            || a.origin_pc != b.origin_pc
            || b.pc != t.epc
            || b.resume_entry
                != if t.alternate {
                    EntryKind::AlternateQuiet
                } else {
                    EntryKind::Retry
                }
        {
            return Err(error(
                "checked resume edge",
                "return changes original dispatch/fault provenance or requested restart",
                "retain original origins and the checked retry/alternate mapping",
            ));
        }
    }
    Ok(())
}
fn check_host_edge(
    source: &AnalysisState,
    edge: &kernel::Transition,
    input: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<()> {
    let changed: Vec<_> = source
        .contexts
        .iter()
        .filter(|(id, c)| {
            matches!(c.execution, Execution::Faulted)
                && matches!(edge.state.contexts[id].execution, Execution::ResumeFetch(_))
        })
        .collect();
    if changed.is_empty() {
        if edge.host_resume.is_some() {
            return Err(error(
                "checked host return",
                "host record has no faulted-to-fetch transition",
                "derive it from a checked stopped context",
            ));
        }
        return Ok(());
    }
    if changed.len() != 1 {
        return Err(error(
            "checked host return",
            "one host edge changes multiple suspended contexts",
            "validate each host return atomically",
        ));
    }
    let (id, c) = changed[0];
    let selected = input.for_core(id.core)?;
    let input = &selected;

    let u = c.suspended.as_ref().ok_or_else(|| {
        error(
            "checked host return",
            "missing original bank",
            "retain its suspension",
        )
    })?;
    let expected = kernel::HostResumeTransition {
        context: *id,
        epc: u.pc,
    };
    if !matches!(source.stage, Stage::Issue(_))
        || u.handler_entry.is_some()
        || !u.retryable
        || !c.special.retry
        || c.special.epc != u.pc
        || !input.program().bundles().contains_key(&u.pc)
        || !u.bank.registers.ready.is_empty()
        || u.bank.resources.commit_remaining != 0
        || matches!(
            u.cause,
            crate::v1::diagnostic::Cause::Deadline
                | crate::v1::diagnostic::Cause::External
                | crate::v1::diagnostic::Cause::DoubleFault
        )
        || edge.host_resume != Some(expected)
        || edge.resume.is_some()
        || u.wait.as_ref().is_some_and(|w| {
            w.request.is_some_and(|r| source.request(*id, r).is_none())
                || w.fence.iter().any(|r| source.request(*id, *r).is_none())
        })
    {
        return Err(error(
            "checked host return",
            "host retry lacks a drained retryable original allocation",
            "retain original PC, wait identity and fixed drain; use a checked handler for alternate recovery",
        ));
    }
    let mut transition = source.clone();
    transition.contexts.get_mut(id).unwrap().execution =
        Execution::ResumeFetch(crate::v1::verify::time::Countdown::exact(1));
    include::included(&transition, &edge.state, budget)?;
    include::included(&edge.state, &transition, budget)?;
    Ok(())
}
fn need_certificate_size(
    c: &Certificate,
    input: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<()> {
    budget.charge(1)?;
    if c.facts.is_empty()
        || c.facts.len()
            > super::analysis::PARTITIONS_PER_CONTEXT * input.deployment().entries().len()
    {
        return Err(error(
            "certificate structure",
            "empty or excessive certificate partitions",
            "respect the analysis partition bound",
        ));
    }
    Ok(())
}
#[cfg(test)]
pub(super) fn inclusion(a: &AnalysisState, b: &AnalysisState, budget: &mut Budget) -> Result<()> {
    include::included(a, b, budget)
}
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) fn test_inclusion(a: &AnalysisState, b: &AnalysisState) -> Result<()> {
    include::included(a, b, &mut Budget::new(&Default::default())?)
}
#[cfg(test)]
pub(super) fn test_handoff(
    a: &AnalysisState,
    b: &AnalysisState,
    inputs: &AnalysisInputs<'_>,
) -> Result<()> {
    handoff::check(a, b, inputs, &mut Budget::new(&Default::default())?)
}
