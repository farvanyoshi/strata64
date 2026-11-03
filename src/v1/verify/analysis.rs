use super::{
    VerificationOptions, VerificationResult as Result,
    memory::{Environment, Evidence},
    model::*,
    transfer,
};
use crate::v1::{
    deployment::{ContextId, Deployment},
    image::InspectedImage,
    profile::MachineProfile,
    structure::ProgramStructure,
};
use std::collections::{BTreeMap, VecDeque};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Key {
    pub pc: usize,
    pub rrb: u8,
    lc: Option<u64>,
    ec: Option<u64>,
    supervisor: bool,
}
impl Key {
    fn new(pc: usize, s: &State) -> Self {
        Self {
            pc,
            rrb: s.rrb,
            lc: s.lc.range.singleton().filter(|n| *n <= 128),
            ec: s.ec.range.singleton().filter(|n| *n <= 128),
            supervisor: s.supervisor,
        }
    }
}
#[derive(Clone, Debug)]
pub(crate) struct ContextCertificate {
    pub context: ContextId,
    pub root: Key,
    pub initial: State,
    pub facts: BTreeMap<Key, State>,
    pub predecessor: BTreeMap<Key, usize>,
    pub evidence: Evidence,
}
#[derive(Clone, Debug)]
pub(crate) struct CheckedAnalysis {
    pub contexts: Vec<ContextCertificate>,
    pub expansions: usize,
    pub checked_edges: usize,
    pub core_peaks: Vec<[[u16; 4]; 7]>,
}
pub(crate) struct Budget {
    remaining: usize,
    pub used: usize,
}
impl Budget {
    pub fn new(options: &VerificationOptions) -> Result<Self> {
        options.validate()?;
        Ok(Self {
            remaining: options.max_expansions,
            used: 0,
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
}
fn merge_evidence(a: &mut Evidence, b: Evidence) {
    a.dynamic.extend(b.dynamic);
    a.accesses.extend(b.accesses);
    a.leases.extend(b.leases);
    for (a, b) in a.peak.iter_mut().flatten().zip(b.peak.iter().flatten()) {
        *a = (*a).max(*b);
    }
}
fn privilege(pc: usize, s: &State, image: &InspectedImage) -> Result<()> {
    let r = image
        .regions()
        .iter()
        .find(|r| {
            r.executable && pc as u64 >= r.base && (pc as u64) < r.base + r.bytes.len() as u64 / 4
        })
        .ok_or_else(|| {
            error(
                "execution region",
                "successor is not in an executable region",
                "fix the control target",
            )
        })?;
    if r.supervisor && !s.supervisor {
        return Err(error(
            "privilege edge",
            "user control enters a supervisor code region",
            "enter privileged service through a checked trap contract",
        ));
    }
    Ok(())
}
fn infer(
    context: ContextId,
    entry: usize,
    initial: State,
    program: &ProgramStructure,
    env: &Environment<'_>,
    image: &InspectedImage,
    budget: &mut Budget,
) -> Result<ContextCertificate> {
    let root = Key::new(entry, &initial);
    let mut facts = BTreeMap::from([(root, initial.clone())]);
    let mut predecessor = BTreeMap::new();
    let mut updates: BTreeMap<Key, usize> = BTreeMap::new();
    let mut queue = VecDeque::from([root]);
    let mut queued = std::collections::BTreeSet::from([root]);
    while let Some(key) = queue.pop_front() {
        queued.remove(&key);
        budget.charge(1)?;
        let before = facts[&key].clone();
        let pred = predecessor.get(&key).copied();
        let locate = |e: super::VerificationError| e.at(context, key.pc, pred);
        privilege(key.pc, &before, image).map_err(locate)?;
        let (edges, _) =
            transfer::step(&program.bundles()[&key.pc], &before, program, env).map_err(locate)?;
        budget.charge(edges.len()).map_err(locate)?;
        for edge in edges {
            let next = Key::new(edge.pc, &edge.state);
            let changed = if let Some(s) = facts.get_mut(&next) {
                let n = updates.entry(next).or_default();
                *n += 1;
                s.join(&edge.state, *n > 3).map_err(locate)?
            } else {
                // An explicit second budget bounds memory independently of worklist effort.
                if facts.len() >= 4096 {
                    return Err(locate(error(
                        "analysis memory",
                        "more than 4096 distinct entry/mapping partitions",
                        "reduce state growth or split the verified image",
                    )));
                }
                facts.insert(next, edge.state);
                predecessor.insert(next, key.pc);
                true
            };
            if changed && queued.insert(next) {
                queue.push_back(next);
            }
        }
    }
    Ok(ContextCertificate {
        context,
        root,
        initial,
        facts,
        predecessor,
        evidence: Evidence::default(),
    })
}
/// Smaller, traversal-independent certificate check. It validates the reset root,
/// every transfer and every predecessor/backedge against the proposed invariant.
/// It never accepts an invariant because inference labelled it converged.
fn check(
    c: &mut ContextCertificate,
    program: &ProgramStructure,
    env: &Environment<'_>,
    image: &InspectedImage,
    budget: &mut Budget,
) -> Result<usize> {
    check_facts(c, program, env, budget, |pc, s| privilege(pc, s, image))
}
fn check_facts(
    c: &mut ContextCertificate,
    program: &ProgramStructure,
    env: &Environment<'_>,
    budget: &mut Budget,
    region_check: impl Fn(usize, &State) -> Result<()>,
) -> Result<usize> {
    let entry = env
        .deployment
        .entries()
        .iter()
        .find(|e| e.context == c.context)
        .ok_or_else(|| {
            error(
                "invariant initialization",
                "certificate context is absent from deployment",
                "use a declared bootstrap entry",
            )
        })?;
    let expected = super::entry::EntryFacts::bootstrap(c.context, env.deployment, env.profile)?
        .bank()
        .clone();
    if c.initial != expected || c.root != Key::new(entry.pc, &expected) {
        return Err(error(
            "invariant initialization",
            "proposed bootstrap facts differ from independently derived reset state",
            "do not let inference choose its own entry assumptions",
        ));
    }
    let claimed = c.facts.get(&c.root).ok_or_else(|| {
        error(
            "invariant initialization",
            "missing reset entry",
            "regenerate the certificate",
        )
    })?;
    if !c.initial.entails(claimed) {
        return Err(error(
            "invariant initialization",
            "reset state is not included in the proposed entry facts",
            "do not use an assertion to initialize its own proof",
        ));
    }
    let mut evidence = Evidence::default();
    let mut count = 0;
    for (key, fact) in &c.facts {
        let locate =
            |e: super::VerificationError| e.at(c.context, key.pc, c.predecessor.get(key).copied());
        budget.charge(1).map_err(locate)?;
        region_check(key.pc, fact).map_err(locate)?;
        let (edges, proof) =
            transfer::step(&program.bundles()[&key.pc], fact, program, env).map_err(locate)?;
        budget.charge(edges.len()).map_err(locate)?;
        for edge in edges {
            let next = Key::new(edge.pc, &edge.state);
            let target = c.facts.get(&next).ok_or_else(|| {
                locate(error(
                    "invariant coverage",
                    "reachable successor has no checked entry facts",
                    "regenerate all predecessor and loop facts",
                ))
            })?;
            if !edge.state.entails(target) {
                return Err(locate(error(
                    "invariant preservation",
                    "instruction transfer is not included in the target invariant",
                    "repair the inferred range/resource invariant; annotations cannot override it",
                )));
            }
            count += 1;
        }
        merge_evidence(&mut evidence, proof);
    }
    evidence.accesses.sort_by_key(|(pc, slot, _)| (*pc, *slot));
    evidence.accesses.dedup();
    evidence.leases.sort_by_key(|(pc, _)| *pc);
    evidence.leases.dedup();
    c.evidence = evidence;
    Ok(count)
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
pub(crate) fn analyze(
    image: &InspectedImage,
    p: &MachineProfile,
    options: &VerificationOptions,
) -> Result<CheckedAnalysis> {
    let mut budget = Budget::new(options)?;
    if image.profile_digest() != p.hash() {
        return Err(error(
            "profile identity",
            "inspected image is bound to another profile",
            "re-inspect and verify against the exact deployment profile",
        ));
    }
    let d = image.deployment();
    let program = image.structure();
    if !d.entries().iter().any(|e| e.pc == image.entry()) {
        return Err(error(
            "entry coverage",
            "ELF bootstrap entry is not an enabled deployment root",
            "include the entry context in the checked deployment",
        ));
    }
    if !image.overlays().is_empty() {
        return Err(error(
            "overlay permissions",
            "staged executable ownership needs a checked installer contract",
            "verify overlay installation separately; inspection does not authorize staged execution",
        ));
    }

    if !image.handlers().is_empty() || d.mode() & 4 != 0 {
        return Err(error(
            "handler contracts",
            "handler/interrupt entry contracts are not implemented by this verifier increment",
            "analyze interrupt-free code only; V1 handler/resume approval is still unavailable",
        ));
    }
    let mut contexts = vec![];
    let mut checked_edges = 0;
    for entry in d.entries() {
        // Reset/bootstrap starts supervisor even when its first code region is
        // user-executable. Region permission is not an implicit PRIV write.
        let initial = super::entry::EntryFacts::bootstrap(entry.context, d, p)?
            .bank()
            .clone();
        let env = Environment {
            context: entry.context,
            deployment: d,
            profile: p,
            proofs: image.proof_inputs(),
        };
        let mut certificate = infer(
            entry.context,
            entry.pc,
            initial,
            program,
            &env,
            image,
            &mut budget,
        )?;
        checked_edges += check(&mut certificate, program, &env, image, &mut budget)?;
        super::proofs::validate(&certificate, program, &env, &mut budget)?;
        contexts.push(certificate);
    }
    super::proofs::coverage(&contexts, image.proof_inputs())?;
    let core_peaks = combine(&contexts, p, d)?;
    Ok(CheckedAnalysis {
        contexts,
        expansions: budget.used,
        checked_edges,
        core_peaks,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn facts_do_not_initialize_themselves() {
        let initial = State::reset(false);
        let mut forged = initial.clone();
        forged.scalar[8] = Value::constant(123);
        assert!(!initial.entails(&forged));
        let mut poisoned = initial.clone();
        poisoned.scalar[8].poison = true;
        assert!(!poisoned.entails(&initial));
        let mut pending = initial.clone();
        pending
            .ready
            .insert(crate::v1::Register::new(crate::v1::Bank::Scalar, 8), 3);
        assert!(!pending.entails(&initial));
    }
}
#[cfg(test)]
mod certificate_challenges {
    use super::*;
    use crate::v1::{
        assembly,
        deployment::{ContextId, Deployment, ProofInputs},
        profile::MachineProfile,
    };
    fn deployment(p: &MachineProfile) -> Deployment {
        Deployment::parse(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#,p).unwrap()
    }
    #[test]
    fn independently_check_initialization_coverage_and_preservation() {
        let p = MachineProfile::reference();
        let d = deployment(&p);
        let proofs = ProofInputs::parse(b"[]", &p).unwrap();
        let context = ContextId { core: 0, thread: 0 };
        let env = Environment {
            context,
            deployment: &d,
            profile: &p,
            proofs: &proofs,
        };
        let words = assembly::assemble("{movi 8,0,1}\n{halt 0,0,0}", Default::default()).unwrap();
        let program = ProgramStructure::analyze(&[(0, words)], &[0], &p).unwrap();
        let initial = State::reset(true);
        let root = Key::new(0, &initial);
        let mut second = initial.clone();
        second.scalar[8] = Value::constant(1);
        second.ports[0][0] = 1;
        let target = Key::new(1, &second);
        let good = ContextCertificate {
            context,
            root,
            initial: initial.clone(),
            facts: BTreeMap::from([(root, initial), (target, second)]),
            predecessor: BTreeMap::from([(target, 0)]),
            evidence: Evidence::default(),
        };
        let run = |c: &mut ContextCertificate| {
            check_facts(
                c,
                &program,
                &env,
                &mut Budget::new(&Default::default()).unwrap(),
                |_, _| Ok(()),
            )
        };
        assert!(run(&mut good.clone()).is_ok());
        let mut missing = good.clone();
        missing.facts.remove(&target);
        assert!(
            run(&mut missing)
                .unwrap_err()
                .obligation
                .contains("coverage")
        );
        let mut forged = good.clone();
        forged.facts.get_mut(&target).unwrap().scalar[8] = Value::constant(2);
        assert!(
            run(&mut forged)
                .unwrap_err()
                .obligation
                .contains("preservation")
        );
        let mut forged_initial = good.clone();
        forged_initial.initial.scalar[8] = Value::constant(2);
        forged_initial.facts.get_mut(&root).unwrap().scalar[8] = Value::constant(2);
        assert!(
            run(&mut forged_initial)
                .unwrap_err()
                .obligation
                .contains("initialization")
        );
        let mut forged = good;
        forged.facts.get_mut(&root).unwrap().scalar[8] = Value::constant(1);
        assert!(
            run(&mut forged)
                .unwrap_err()
                .obligation
                .contains("initialization")
        );
    }
    #[test]
    fn circular_loop_assertion_cannot_establish_its_own_invariant() {
        let p = MachineProfile::reference();
        let d = deployment(&p);
        let proofs = ProofInputs::parse(b"[]", &p).unwrap();
        let context = ContextId { core: 0, thread: 0 };
        let env = Environment {
            context,
            deployment: &d,
            profile: &p,
            proofs: &proofs,
        };
        let w = assembly::assemble("top:\n{addi 8,8,1;br @top}", Default::default()).unwrap();
        let program = ProgramStructure::analyze(&[(0, w)], &[0], &p).unwrap();
        let initial = State::reset(true);
        let root = Key::new(0, &initial);
        let mut c = ContextCertificate {
            context,
            root,
            initial: initial.clone(),
            facts: BTreeMap::from([(root, initial)]),
            predecessor: BTreeMap::new(),
            evidence: Evidence::default(),
        };
        assert!(
            check_facts(
                &mut c,
                &program,
                &env,
                &mut Budget::new(&Default::default()).unwrap(),
                |_, _| Ok(())
            )
            .unwrap_err()
            .obligation
            .contains("preservation")
        );
    }
    #[test]
    fn inactive_data_does_not_bypass_a_pending_guard_read() {
        use crate::v1::{Bank, Register};
        let p = MachineProfile::reference();
        let d = deployment(&p);
        let proofs = ProofInputs::parse(b"[]", &p).unwrap();
        let context = ContextId { core: 0, thread: 0 };
        let env = Environment {
            context,
            deployment: &d,
            profile: &p,
            proofs: &proofs,
        };
        let w = assembly::assemble("{(p2) mov 9,8,0}\n{halt 0,0,0}", Default::default()).unwrap();
        let program = ProgramStructure::analyze(&[(0, w)], &[0], &p).unwrap();
        let mut state = State::reset(true);
        state.ready.insert(Register::new(Bank::Scalar, 8), 3);
        assert!(transfer::step(&program.bundles()[&0], &state, &program, &env).is_ok());
        state.ready.insert(Register::new(Bank::Predicate, 2), 3);
        assert!(
            transfer::step(&program.bundles()[&0], &state, &program, &env)
                .unwrap_err()
                .obligation
                .contains("guard readiness")
        );
    }
}
