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
mod include;
mod resources;
mod validate;
pub(crate) const REVISION: u32 = 2;
/// Only this module constructs this token, after checking the complete graph.
/// It is checked analysis evidence, never executable approval.
pub(super) struct CheckedInvariants {
    edges: usize,
    contexts: Vec<ContextCertificate>,
    entries: Vec<super::entry::EntryFacts>,
    policies: BTreeSet<String>,
    core_peaks: Vec<[[u16; 4]; 7]>,
}
impl CheckedInvariants {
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
pub(super) fn check(
    c: &Certificate,
    input: &AnalysisInputs<'_>,
    budget: &mut Budget,
    names: &mut Names,
) -> Result<CheckedInvariants> {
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
        storage(bytes, scratch, budget)?;
        if let Some(id) = kernel::issuing_context(fact, input) {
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
        edges: count,
        contexts,
        entries,
        policies,
        core_peaks,
    })
}
fn need_certificate_size(
    c: &Certificate,
    input: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<()> {
    budget.charge(1)?;
    if c.facts.is_empty() || c.facts.len() > 4096 * input.deployment().entries().len() {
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
