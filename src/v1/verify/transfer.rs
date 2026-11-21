//! Abstract instruction semantics. Inference and the certificate checker both
//! invoke this checked relation; the checker does not trust worklist convergence.
use super::{VerificationResult as Result, domain::WordRange, memory::*, model::*};
use crate::v1::{
    Access, Bank, Bundle, Descriptor, Format, Instruction, Opcode,
    effects::{Binding, Visibility},
    structure::ProgramStructure,
};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug)]
pub(crate) struct Edge {
    pub pc: usize,
    pub state: BankFacts,
    pub duration: super::time::Countdown,
    /// Accesses on this successful guard alternative, before evidence is
    /// aggregated for reporting.
    pub accesses: Vec<(usize, usize, Footprint)>,
}
pub(crate) fn issue(
    b: &Bundle,
    input: &BankFacts,
    program: &ProgramStructure,
    env: &Environment<'_>,
) -> Result<(Vec<Edge>, Evidence)> {
    checked_issue(b, input, program, env, false)
}
/// Check mandatory scheduling/resource obligations even when this issue is known
/// to cancel. No architectural values or control effects are published.
pub(crate) fn audit(
    b: &Bundle,
    input: &BankFacts,
    program: &ProgramStructure,
    env: &Environment<'_>,
) -> Result<Evidence> {
    Ok(checked_issue(b, input, program, env, true)?.1)
}
fn ldc_match(i: &Instruction, b: &BankFacts, f: &Footprint) -> bool {
    !b.r(i.rd).poison
        && b.resources.act.iter().any(|a| {
            a.destination == b.physical(Bank::Scalar, i.rd).index
                && a.valid
                && a.footprint.same_address(f)
        })
}
/// Reductions may share a predicate pair only with the same reduction mode.
/// Check the encoded destinations before choosing guards.
fn check_predicate_reductions(b: &Bundle, input: &BankFacts) -> Result<()> {
    for (slot, reduction) in b.instructions.iter().enumerate() {
        if !matches!(reduction.descriptor, Descriptor::Compare(2 | 3)) {
            continue;
        }
        let pair = [input.p(reduction.rd), input.p(reduction.rd + 1)];
        for (other_slot, other) in b.instructions.iter().enumerate() {
            if slot == other_slot
                || other.descriptor == reduction.descriptor && other.rd == reduction.rd
            {
                continue;
            }
            if other.accesses().iter().any(|a| {
                matches!(a, Access::Write(d) if d.register.bank == Bank::Predicate
                && pair.contains(&match d.binding {
                    Binding::Issue => input.p(d.register.index),
                    Binding::Physical => d.register.index,
                }))
            }) {
                return Err(error(
                    "predicate reduction",
                    "a reduction shares its predicate pair with an incompatible writer",
                    "use one reduction mode for the pair or separate the writes",
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn check_entry(pc: usize, input: &BankFacts, program: &ProgramStructure) -> Result<()> {
    let native = program.control().calls.contains(&pc) || program.control().returns.contains(&pc);
    let quiet_entry = native || program.control().indirect.contains(&pc);
    if quiet_entry && !input.quiet() {
        return Err(error(
            "quiet entry",
            "incoming state retains writes, tags, leases or a store epoch",
            "close resources on every predecessor, including ordinary branches",
        ));
    }
    if native && input.registers.rrb != 0 {
        return Err(error(
            "native ABI",
            "native entry has nonzero RRB",
            "save rotating state and reset RRB before the call/return",
        ));
    }
    Ok(())
}

fn checked_issue(
    b: &Bundle,
    input: &BankFacts,
    program: &ProgramStructure,
    env: &Environment<'_>,
    audit_only: bool,
) -> Result<(Vec<Edge>, Evidence)> {
    input.check_size()?;
    super::handler::check_bank(b, input)?;
    check_predicate_reductions(b, input)?;
    check_entry(b.pc, input, program)?;

    for i in &b.instructions {
        let guard = input.physical(Bank::Predicate, i.guard);
        if input.registers.ready.contains_key(&guard) {
            return Err(error(
                "guard readiness",
                "predicate guard is read before its pending write is visible",
                "wait for the guard even when its eventual value is false",
            ));
        }
    }

    let mut accumulated = Evidence::default();
    let mut guards: BTreeSet<u8> = b.instructions.iter().map(|i| input.p(i.guard)).collect();
    for i in &b.instructions {
        if let Descriptor::Predicate(p) = i.descriptor {
            guards.insert(input.p(p));
        }
    }
    let mut choices = vec![input.clone()];
    for p in guards {
        let mut next = vec![];
        for s in choices {
            for truth in [false, true] {
                if s.registers.predicates[p as usize].truth & (if truth { 2 } else { 1 }) != 0 {
                    let mut v = s.clone();
                    if refine_guard(&mut v, p, truth) {
                        next.push(v);
                    }
                }
            }
        }
        if next.len() > 256 {
            return Err(error(
                "analysis growth",
                "more than 256 guarded issue alternatives",
                "simplify predicate conditions or split the bundle",
            ));
        }
        choices = next;
    }
    let mut result = vec![];
    for mut before in choices {
        let mut evidence = Evidence::default();
        establish_bounds(&mut before, program, env)?;
        let mut after = before.clone();
        let active: Vec<bool> = b
            .instructions
            .iter()
            .map(|i| before.registers.predicates[before.p(i.guard) as usize].truth == 2)
            .collect();
        if b.instructions
            .iter()
            .zip(&active)
            .filter(|(i, a)| **a && matches!(i.opcode, Opcode::Scommit | Opcode::Sabort))
            .count()
            > 1
        {
            return Err(error(
                "epoch guards",
                "commit and abort can both be active",
                "prove their guards mutually exclusive",
            ));
        }
        let boundary = b.instructions.iter().any(|i| {
            matches!(
                i.opcode,
                Opcode::BrCall
                    | Opcode::BrRet
                    | Opcode::Halt
                    | Opcode::LoopSet
                    | Opcode::MovRs
                    | Opcode::ScCfg
                    | Opcode::Eret
            )
        });
        if boundary && !before.quiet() {
            return Err(error(
                "quiet point",
                "pending writes or open tags/epoch/commit",
                "insert explicit delays and consuming waits before the boundary",
            ));
        }
        if b.instructions
            .iter()
            .any(|i| matches!(i.opcode, Opcode::BrCall | Opcode::BrRet))
            && before.registers.rrb != 0
        {
            return Err(error(
                "native ABI",
                "call/return requires RRB=0",
                "preserve and reset the rotating mapping",
            ));
        }
        let mut writes: BTreeMap<crate::v1::Register, Vec<(&Instruction, Visibility)>> =
            BTreeMap::new();
        let mut successful = true;
        let mut allocations = BTreeSet::new();
        for (slot, i) in b.instructions.iter().enumerate() {
            let unc = matches!(i.descriptor, Descriptor::Compare(1));
            if !active[slot] && !unc {
                continue;
            }
            if before.resources.commit_remaining > 0 && i.opcode.spec().class == 0 {
                return Err(error(
                    "commit publication",
                    "memory instruction before the fixed commit boundary",
                    "wait until 16 core cycles after scommit",
                ));
            }
            if !before.resources.stores.is_empty()
                && i.opcode.spec().class == 0
                && !epoch_instruction(i)
            {
                return Err(error(
                    "store epoch",
                    "ordinary/cache/global/DMA command inside a speculative epoch",
                    "commit or abort the epoch before the command",
                ));
            }
            if active[slot] {
                for effect in i.resources() {
                    if let crate::v1::effects::ResourceEffect::Allocate(kind, tag) = effect {
                        let dma = kind == crate::v1::effects::TagBank::Dma;
                        let used = if dma {
                            before.resources.dma[tag as usize].is_some()
                        } else {
                            before.resources.tags[tag as usize].is_some()
                        };
                        if used || !allocations.insert((dma, tag)) {
                            return Err(error(
                                "tag lifetime",
                                "tag capacity/lifetime is unsafe even on a faulting bundle",
                                "consume the previous allocation and use distinct simultaneous tags",
                            ));
                        }
                    }
                }
            }
            for access in i.accesses() {
                match access {
                    Access::Read(r) => {
                        // False .unc compares write zeros without consuming their data.
                        if !active[slot] && r.bank != Bank::Predicate {
                            continue;
                        }
                        let r = r.physical(before.registers.rrb);
                        if !r.constant() && before.registers.ready.contains_key(&r) {
                            return Err(error(
                                "register readiness",
                                &format!("{r:?} is read before its result is visible"),
                                "increase the explicit schedule distance; hardware will not stall",
                            ));
                        }
                    }
                    Access::Write(d) => {
                        let r = if d.binding == Binding::Physical {
                            d.register
                        } else {
                            d.register.physical(before.registers.rrb)
                        };
                        if r.constant() {
                            continue;
                        }
                        if before.registers.ready.contains_key(&r) {
                            return Err(error(
                                "write ordering",
                                &format!("{r:?} still has a pending older write"),
                                "wait for the prior destination before reusing it",
                            ));
                        }
                        writes.entry(r).or_default().push((i, d.visibility));
                    }
                }
            }
            if active[slot] {
                speculation_effects(i, b, &before, &mut after, env, &mut evidence)?;
                if !memory_effects(i, b, &before, &mut after, env, &mut evidence)? {
                    successful = false;
                }
            }
        }
        // A same-bundle cache lease must also exclude raw accesses/new DMA commands.
        // Evidence includes earlier guard cases; only the current snapshot is used for overlap below.
        let mut current = vec![];
        for (slot, i) in b.instructions.iter().enumerate() {
            if active[slot]
                && let Some(fs) = footprints(i, &before, env, &mut evidence, b.pc)?
            {
                for f in fs {
                    current.push((i.syllable, f));
                }
            }
        }
        for (n, (a, f)) in current.iter().enumerate() {
            for (c, g) in &current[n + 1..] {
                if a != c && f.conflicts(g) {
                    env.check(&mut evidence, b.pc, DynamicCheckKind::BundleMemoryOverlap);
                }
            }
        }
        let new_leases: Vec<_> = after
            .resources
            .tags
            .iter()
            .chain(&after.resources.dma)
            .zip(before.resources.tags.iter().chain(&before.resources.dma))
            .filter(|(_, old)| old.is_none())
            .filter_map(|(r, _)| r.as_ref())
            .flat_map(|r| r.leases.iter())
            .collect();
        for (n, f) in new_leases.iter().enumerate() {
            if evidence.accesses.iter().any(|(_, _, g)| f.conflicts(g))
                || new_leases[n + 1..].iter().any(|g| f.conflicts(g))
            {
                return Err(error(
                    "bundle lease",
                    "new DMA/cache lease conflicts with another active access or reservation",
                    "separate the operations or prove disjoint byte footprints",
                ));
            }
        }
        for (r, group) in &writes {
            let reduction = r.bank == Bank::Predicate
                && group.len() > 1
                && group
                    .iter()
                    .all(|(i, _)| matches!(i.descriptor, Descriptor::Compare(2 | 3)))
                && group
                    .iter()
                    .all(|(i, _)| i.descriptor == group[0].0.descriptor && i.rd == group[0].0.rd);
            if group.len() > 1 && !reduction {
                return Err(error(
                    "bundle destinations",
                    &format!("simultaneously active writes overlap at {r:?}"),
                    "use proven complementary guards or homogeneous predicate reductions",
                ));
            }
            let mut latencies = BTreeSet::new();
            for (_, v) in group {
                let latency = match v {
                    Visibility::Fixed(n) => *n,
                    Visibility::WaitCompletion => 1,
                };
                if latency == 0 || latency > 16 {
                    return Err(error(
                        "latency",
                        "unsupported result visibility",
                        "use a profile with a defined bounded fixed pipeline",
                    ));
                }
                after
                    .registers
                    .ready
                    .entry(*r)
                    .and_modify(|n| *n = (*n).max(latency))
                    .or_insert(latency);
                if matches!(v, Visibility::Fixed(_)) {
                    latencies.insert(latency);
                }
            }
            if let Some(bank) = port(r.bank) {
                for l in latencies {
                    after.registers.ports[bank][l as usize] = after.registers.ports[bank]
                        [l as usize]
                        .checked_add(1)
                        .ok_or_else(|| {
                            error(
                                "writeback",
                                "reservation overflow",
                                "reduce concurrent completions",
                            )
                        })?;
                }
            }
            match r.bank {
                Bank::Scalar => {
                    let saved = after.resources.act.clone();
                    if group.len() == 1
                        && matches!(group[0].0.opcode, Opcode::ScLdw | Opcode::ScLdd)
                    {
                        match cache_hit(group[0].0, &before) {
                            Some(false) => {} // A miss preserves the old destination and ACT.
                            None if after.resources.act_possible.contains(&r.index) => {
                                // A hit forgets this identity and a miss preserves it.
                                // Forget guaranteed ages as well: the optional removal
                                // would change which subsequent insertion evicts first.
                                after.forget_act_guarantees();
                            }
                            _ => after.forget_scalar(r.index),
                        }
                    } else {
                        after.forget_scalar(r.index);
                    }
                    if group.len() == 1 && group[0].0.opcode == Opcode::LdC {
                        let i = group[0].0;
                        let matched = footprints(i, &before, env, &mut evidence, b.pc)?
                            .and_then(|fs| fs.into_iter().next())
                            .is_some_and(|f| ldc_match(i, &before, &f));
                        if matched {
                            after.resources.act = saved.clone();
                            after.resources.act_possible.insert(r.index);
                            // Only this physical destination retained its identity.
                            // Other bundled writes must keep their invalidations.
                            for record in
                                saved.iter().filter(|a| a.destination == r.index && a.valid)
                            {
                                if let Some(next) = record
                                    .origin
                                    .and_then(|id| after.resources.speculation.get_mut(&id))
                                {
                                    next.checked = true;
                                    next.checks.insert(b.pc);
                                }
                            }
                        }
                    }
                }
                Bank::Vector => {}
                Bank::Predicate => after.forget_predicate(r.index),
                _ => {}
            }
        }
        let p = &env.profile.writeback;
        let budgets = [
            p.scalar,
            p.vector,
            p.predicate_bits,
            p.branch,
            p.lc,
            p.ec,
            p.rrb,
        ];
        for (bank, calendar) in after.registers.ports.iter().enumerate() {
            if calendar.iter().any(|n| *n > budgets[bank]) {
                return Err(error(
                    "writeback",
                    &format!("bank {bank} exceeds its per-cycle budget"),
                    "reschedule results to different completion cycles",
                ));
            }
        }
        if !successful || audit_only {
            accumulated.merge(evidence);
            continue;
        }
        for (slot, i) in b.instructions.iter().enumerate() {
            if !active[slot] && !matches!(i.descriptor, Descriptor::Compare(1)) {
                continue;
            }
            value_effects(i, b, &before, &mut after, active[slot], env, &mut evidence)?;
        }
        for (r, group) in &writes {
            let deps: BTreeSet<_> = group
                .iter()
                .flat_map(|(i, _)| {
                    before.registers.predicates[before.p(i.guard) as usize]
                        .dependencies
                        .iter()
                        .copied()
                })
                .collect();
            match r.bank {
                Bank::Scalar => after.registers.scalar[r.index as usize]
                    .dependencies
                    .extend(deps),
                Bank::Vector => after.registers.vector[r.index as usize]
                    .dependencies
                    .extend(deps),
                Bank::Predicate => after.registers.predicates[r.index as usize]
                    .dependencies
                    .extend(deps),
                Bank::Branch => after.registers.branch[r.index as usize]
                    .dependencies
                    .extend(deps),
                Bank::Lc => after.registers.lc.dependencies.extend(deps),
                Bank::Ec => after.registers.ec.dependencies.extend(deps),
                _ => {}
            }
        }
        for (r, group) in &writes {
            if r.bank == Bank::Predicate && group.len() > 1 {
                after.forget_predicate(r.index);
                after.registers.predicates[r.index as usize].truth = 3;
                for (i, _) in group {
                    after.registers.predicates[r.index as usize]
                        .dependencies
                        .extend(source_summary(i, &before).dependencies);
                }
            }
        }
        for predicate in &mut after.registers.predicates {
            if predicate.condition.is_some_and(|c| {
                writes
                    .keys()
                    .any(|r| r.bank == Bank::Scalar && (r.index == c.left || r.index == c.right))
            }) {
                predicate.condition = None;
            }
            for cs in &mut predicate.requirements {
                cs.retain(|c| {
                    !writes.keys().any(|r| {
                        r.bank == Bank::Scalar && (r.index == c.left || r.index == c.right)
                    })
                });
            }
        }
        for (slot, i) in b.instructions.iter().enumerate() {
            if !active[slot]
                || i.rd == 0
                || !matches!(
                    i.opcode,
                    Opcode::LdS | Opcode::LdSa | Opcode::LdA | Opcode::LdC
                )
            {
                continue;
            }
            let dst = before.physical(Bank::Scalar, i.rd).index;
            let footprint = footprints(i, &before, env, &mut evidence, b.pc)?
                .and_then(|fs| fs.into_iter().next())
                .unwrap_or(Footprint {
                    space: Space::Local(env.context.core),
                    starts: WordRange::constant(0),
                    bytes: 0,
                    write: false,
                    affine: None,
                });
            if i.opcode == Opcode::LdC {
                if ldc_match(i, &before, &footprint) {
                    continue;
                }
                let different = before
                    .resources
                    .act
                    .iter()
                    .any(|a| a.destination == dst && a.footprint.disjoint(&footprint));
                if before.resources.act_possible.contains(&dst) && !different {
                    return Err(error(
                        "ACT match/reload",
                        "ld.c may retain an older insertion age or reload",
                        "validate the exact identity with chk.a first, or overwrite the destination to force a fresh load",
                    ));
                }
            }
            let id = after.fresh_origin()?;
            let order = after
                .resources
                .speculation
                .values()
                .map(|s| s.order)
                .max()
                .unwrap_or(0)
                + 1;
            after.registers.scalar[dst as usize].dependencies.insert(id);
            after.resources.speculation.insert(
                id,
                Speculation {
                    load: b.pc,
                    slot: slot as u8,
                    order,
                    alias: i.opcode != Opcode::LdS,
                    footprint,
                    destination: dst,
                    checked: i.opcode == Opcode::LdC,
                    bounded: false,
                    recovered: false,
                    bounds: BTreeSet::new(),
                    checks: if i.opcode == Opcode::LdC {
                        BTreeSet::from([b.pc])
                    } else {
                        BTreeSet::new()
                    },
                },
            );
        }
        // ACT insertion is after all destination invalidations and all reads, in slot order.
        for (slot, i) in b.instructions.iter().enumerate() {
            if !active[slot] {
                continue;
            }
            if matches!(i.opcode, Opcode::LdA | Opcode::LdSa | Opcode::LdC) && i.rd != 0 {
                let dst = before.physical(Bank::Scalar, i.rd).index;
                let fs = footprints(i, &before, env, &mut evidence, b.pc)?.unwrap();
                let Some(f) = fs.into_iter().next() else {
                    continue;
                };
                if i.opcode != Opcode::LdC || !ldc_match(i, &before, &f) {
                    if i.opcode == Opcode::LdSa && !local_access(i, &before, env).unwrap().all_valid
                    {
                        // A suppressed access failure might not insert a
                        // record. Keep possible identities, never evict an
                        // older record on the assumption insertion occurred.
                        after.resources.act_possible.insert(dst);
                        after.forget_act_guarantees();
                        continue;
                    }
                    after.resources.act.retain(|a| a.destination != dst);
                    let origin = after
                        .resources
                        .speculation
                        .iter()
                        .filter(|(_, s)| s.load == b.pc && s.slot == slot as u8)
                        .max_by_key(|(_, s)| s.order)
                        .map(|(id, _)| *id);
                    after.resources.act_possible.insert(dst);
                    after.resources.act.push(Act {
                        origin,
                        destination: dst,
                        footprint: f,
                        valid: !after.registers.scalar[dst as usize].poison,
                    });
                    while after.resources.act.len() > env.profile.act_entries as usize {
                        let evicted = after.resources.act.remove(0);
                        after.resources.act_possible.remove(&evicted.destination);
                        if let Some(s) = evicted
                            .origin
                            .and_then(|id| after.resources.speculation.get_mut(&id))
                        {
                            s.checked = false;
                        }
                    }
                    if after.resources.act.len() == env.profile.act_entries as usize {
                        after.resources.act_possible.retain(|dst| {
                            after.resources.act.iter().any(|a| a.destination == *dst)
                        });
                    }
                }
                env.check(
                    &mut evidence,
                    b.pc,
                    DynamicCheckKind::ActIdentityAddressWidth,
                );
            }
        }
        let used: BTreeSet<_> = after
            .registers
            .scalar
            .iter()
            .chain(&after.registers.vector)
            .chain(&after.registers.branch)
            .chain([&after.registers.lc, &after.registers.ec])
            .flat_map(|v| v.dependencies.iter().copied())
            .chain(
                after
                    .registers
                    .predicates
                    .iter()
                    .flat_map(|p| p.dependencies.iter().copied()),
            )
            .chain(
                after
                    .resources
                    .tags
                    .iter()
                    .chain(&after.resources.dma)
                    .flatten()
                    .flat_map(|q| {
                        q.operands
                            .iter()
                            .flat_map(|v| v.dependencies.iter().copied())
                    }),
            )
            .chain(
                after
                    .resources
                    .store_values
                    .iter()
                    .chain(&after.resources.commit_values)
                    .flat_map(|v| v.dependencies.iter().copied()),
            )
            .chain(after.resources.act.iter().filter_map(|a| a.origin))
            .collect();
        after
            .resources
            .speculation
            .retain(|pc, _| used.contains(pc));
        // A buffered store invalidates at buffering even when an alias load shares its bundle.
        for (_, f) in &current {
            if f.write {
                after.invalidate(f);
            }
        }
        for (bank, calendar) in after.registers.ports.iter().enumerate() {
            for (distance, count) in calendar.iter().enumerate() {
                let phase = if env.deployment.mode() & 2 != 0 {
                    (env.context.thread as usize + distance) % 4
                } else {
                    0
                };
                evidence.peak[bank][phase] = evidence.peak[bank][phase].max(*count);
            }
        }
        after.check_size()?;
        let enabled = *active.last().unwrap();
        result.extend(successors(
            enabled,
            b,
            &before,
            after,
            program,
            env,
            &mut evidence,
        )?);
        accumulated.merge(evidence);
    }
    Ok((result, accumulated))
}
/// A fault shortcut must not read a not-yet-visible future address or guard.
/// Cancellation removes effects, not the obligation to have readable operands.
pub(crate) fn check_issue_contract(b: &Bundle, before: &BankFacts) -> Result<()> {
    if b.instructions.iter().any(|i| {
        matches!(
            i.opcode,
            Opcode::BrCall
                | Opcode::BrRet
                | Opcode::Halt
                | Opcode::LoopSet
                | Opcode::MovRs
                | Opcode::ScCfg
        )
    }) && !before.quiet()
    {
        return Err(error(
            "quiet point",
            "pending writes or open resources at a boundary, including a faulting transfer",
            "complete fixed writes and consume tags before the boundary",
        ));
    }
    if b.instructions
        .iter()
        .any(|i| matches!(i.opcode, Opcode::BrCall | Opcode::BrRet))
        && before.registers.rrb != 0
    {
        return Err(error(
            "native ABI",
            "call/return requires RRB=0",
            "preserve and reset the rotating mapping",
        ));
    }
    for i in &b.instructions {
        if i.opcode == Opcode::MovRs
            && !matches!(i.rd, 2 | 3 | 8..=15)
            && before.r(i.ra).dependencies.iter().any(|id| {
                before
                    .resources
                    .speculation
                    .get(id)
                    .is_none_or(|s| !s.checked || !s.bounded)
            })
        {
            return Err(error(
                "speculative control",
                "special-state update has an unvalidated source",
                "validate the source before changing mapping, privilege or supervisor state",
            ));
        }
        let active = before.registers.predicates[before.p(i.guard) as usize].truth & 2 != 0;
        for access in i.accesses() {
            if let Access::Read(r) = access
                && (active || r.bank == Bank::Predicate)
            {
                let r = r.physical(before.registers.rrb);
                if !r.constant() && before.registers.ready.contains_key(&r) {
                    return Err(error(
                        "register readiness",
                        "fault/issue decision reads a pending physical result",
                        "increase the explicit schedule distance; a future value cannot establish an issue-time fault",
                    ));
                }
            }
        }
    }
    Ok(())
}
fn epoch_instruction(i: &Instruction) -> bool {
    matches!(
        i.opcode,
        Opcode::LdLsd
            | Opcode::LdLsw
            | Opcode::LdLsbU
            | Opcode::LdLsh
            | Opcode::LdLshU
            | Opcode::LdLswU
            | Opcode::LdLsb
            | Opcode::LdS
            | Opcode::LdA
            | Opcode::LdC
            | Opcode::LdSa
            | Opcode::StS
            | Opcode::Scommit
            | Opcode::Sabort
            | Opcode::Vld
            | Opcode::Vgather
    )
}
fn truth_compare(op: Opcode, a: WordRange, b: WordRange) -> u8 {
    use Opcode::*;
    let (yes, no) = match op {
        CmpEq => (
            a.singleton().is_some() && a == b,
            a.max() < b.min() || b.max() < a.min(),
        ),
        CmpNe => (
            a.max() < b.min() || b.max() < a.min(),
            a.singleton().is_some() && a == b,
        ),
        CmpLtu => (a.max() < b.min(), a.min() >= b.max()),
        CmpLeu => (a.max() <= b.min(), a.min() > b.max()),
        CmpGtu => (a.min() > b.max(), a.max() <= b.min()),
        CmpGeu => (a.min() >= b.max(), a.max() < b.min()),
        CmpLt | CmpLe | CmpGt | CmpGe => {
            if let (Some((a, z)), Some((b, y))) = (a.signed(), b.signed()) {
                match op {
                    CmpLt => (z < b, a >= y),
                    CmpLe => (z <= b, a > y),
                    CmpGt => (a > y, z <= b),
                    _ => (a >= y, z < b),
                }
            } else {
                (false, false)
            }
        }
        _ => (false, false),
    };
    if yes {
        2
    } else if no {
        1
    } else {
        3
    }
}
fn negate(op: Opcode) -> Opcode {
    use Opcode::*;
    match op {
        CmpEq => CmpNe,
        CmpNe => CmpEq,
        CmpLtu => CmpGeu,
        CmpGeu => CmpLtu,
        CmpLeu => CmpGtu,
        CmpGtu => CmpLeu,
        CmpLt => CmpGe,
        CmpGe => CmpLt,
        CmpLe => CmpGt,
        CmpGt => CmpLe,
        _ => op,
    }
}
fn predicate_facts(s: &BankFacts, p: u8, truth: bool) -> Vec<Condition> {
    let pred = &s.registers.predicates[p as usize];
    let mut facts = pred.requirements[truth as usize].clone();
    if let Some(mut c) = pred.condition
        && (truth
            || s.registers
                .exhaustive
                .iter()
                .any(|(a, b)| *a == p || *b == p))
    {
        if !truth {
            c.positive = !c.positive;
        }
        if !facts.contains(&c) {
            facts.push(c);
        }
    }
    facts
}
fn logic_facts(
    a: [Vec<Condition>; 2],
    at: u8,
    b: [Vec<Condition>; 2],
    bt: u8,
    and: bool,
) -> [Vec<Condition>; 2] {
    std::array::from_fn(|result| {
        let mut common: Option<Vec<Condition>> = None;
        for (x, a_facts) in a.iter().enumerate() {
            for (y, b_facts) in b.iter().enumerate() {
                if at & (1 << x) == 0
                    || bt & (1 << y) == 0
                    || ((if and {
                        x == 1 && y == 1
                    } else {
                        x == 1 || y == 1
                    }) as usize)
                        != result
                {
                    continue;
                }
                let mut facts = a_facts.clone();
                for c in b_facts {
                    if !facts.contains(c) {
                        facts.push(*c);
                    }
                }
                common = Some(match common {
                    None => facts,
                    Some(mut old) => {
                        old.retain(|c| facts.contains(c));
                        old
                    }
                });
            }
        }
        common.unwrap_or_default()
    })
}
fn refine_guard(s: &mut BankFacts, p: u8, truth: bool) -> bool {
    let conditions = predicate_facts(s, p, truth);
    s.registers.predicates[p as usize].truth = if truth { 2 } else { 1 };
    for (a, b) in s.registers.exclusive.clone() {
        if truth && a == p {
            s.registers.predicates[b as usize].truth &= 1;
        }
        if truth && b == p {
            s.registers.predicates[a as usize].truth &= 1;
        }
    }
    for (a, b) in s.registers.exhaustive.clone() {
        if !truth && a == p {
            s.registers.predicates[b as usize].truth &= 2;
        }
        if !truth && b == p {
            s.registers.predicates[a as usize].truth &= 2;
        }
    }
    if s.registers.predicates.iter().any(|p| p.truth == 0) {
        return false;
    }
    for c in conditions {
        let a = s.registers.scalar[c.left as usize].range;
        let b = s.registers.scalar[c.right as usize].range;
        let op = if c.positive {
            c.opcode
        } else {
            negate(c.opcode)
        };
        let Some((a, b)) = super::relations::refine(op, a, b) else {
            return false;
        };
        s.registers.scalar[c.left as usize].range = a;
        s.registers.scalar[c.right as usize].range = b;
        s.registers.scalar[c.left as usize].poison = false;
        s.registers.scalar[c.right as usize].poison = false;
    }
    true
}
fn source_summary(i: &Instruction, before: &BankFacts) -> Value {
    let mut result = Value::unknown();
    for a in i.accesses() {
        if let Access::Read(r) = a {
            let r = r.physical(before.registers.rrb);
            let source = match r.bank {
                Bank::Scalar => Some(&before.registers.scalar[r.index as usize]),
                Bank::Vector => Some(&before.registers.vector[r.index as usize]),
                Bank::Predicate => {
                    result
                        .dependencies
                        .extend(&before.registers.predicates[r.index as usize].dependencies);
                    None
                }
                _ => None,
            };
            if let Some(v) = source {
                result.poison |= v.poison;
                result.dependencies.extend(&v.dependencies);
            }
        }
    }
    result
}
fn scalar_result(i: &Instruction, b: &BankFacts, _end: usize, env: &Environment<'_>) -> Value {
    use Opcode::*;
    if i.opcode == MovSr
        && let Some(value) = env.control_reads.and_then(|reads| reads.get(&i.ra))
    {
        return value.clone();
    }
    let a = b.r(i.ra);
    let c = b.r(i.rb);
    let imm = WordRange::constant(i.immediate().unwrap_or(0) as u64);
    let mut v = source_summary(i, b);
    v.range = match i.opcode {
        Movi => imm,
        Mov => a.range,
        Addi => {
            if i.immediate().unwrap() < 0 {
                a.range
                    .wrapping_sub(WordRange::constant(i.immediate().unwrap().unsigned_abs()))
            } else {
                a.range.wrapping_add(imm)
            }
        }
        Add => a.range.wrapping_add(c.range),
        Sub => a.range.wrapping_sub(c.range),
        Mul => a.range.wrapping_mul(c.range),
        And => a.range.bit_and(c.range),
        Or => a.range.bit_or(c.range),
        Shl | Shli => {
            let count = if i.opcode == Shli { imm } else { c.range };
            count
                .singleton()
                .map_or(WordRange::TOP, |n| a.range.wrapping_shl(n))
        }
        Xor | Andn | Shr | Sra | Shri | Srai | Roti | Rot => {
            if let Some(x) = a.range.singleton() {
                let y = if matches!(i.opcode, Shli | Shri | Srai | Roti) {
                    imm.singleton()
                } else {
                    c.range.singleton()
                };
                if let Some(y) = y {
                    WordRange::constant(match i.opcode {
                        Xor => x ^ y,
                        Andn => x & !y,
                        Shr | Shri => x >> (y & 63),
                        Sra | Srai => ((x as i64) >> (y & 63)) as u64,
                        _ => x.rotate_right((y & 63) as u32),
                    })
                } else {
                    WordRange::TOP
                }
            } else if matches!(i.opcode, Shr | Shri) {
                if let Some(y) = if i.opcode == Shri {
                    imm.singleton()
                } else {
                    c.range.singleton()
                } {
                    WordRange::new(a.range.min() >> (y & 63), a.range.max() >> (y & 63), 1).unwrap()
                } else {
                    WordRange::TOP
                }
            } else {
                WordRange::TOP
            }
        }
        Popc | Clz | Ctz => WordRange::new(0, 64, 1).unwrap(),
        Minu => WordRange::new(
            a.range.min().min(c.range.min()),
            a.range.max().min(c.range.max()),
            1,
        )
        .unwrap(),
        Maxu => WordRange::new(
            a.range.min().max(c.range.min()),
            a.range.max().max(c.range.max()),
            1,
        )
        .unwrap(),
        Bget => b.registers.branch[i.ra as usize].range,
        LcGet => b.registers.lc.range,
        MovSr => match i.ra {
            1 => WordRange::constant(env.deployment.mode() as u64),
            2 => b.registers.lc.range,
            3 => b.registers.ec.range,
            4 => WordRange::constant(b.registers.rrb as u64),
            6 => WordRange::constant(env.context.core as u64),
            7 => WordRange::constant(env.context.thread as u64),
            8..=15 => b.registers.branch[(i.ra - 8) as usize].range,
            23 => WordRange::constant(b.supervisor as u64),
            24..=27 => WordRange::constant(env.deployment.waits()[(i.ra - 24) as usize]),
            30 => WordRange::constant(u64::from_le_bytes(
                env.profile.hash()[..8].try_into().unwrap(),
            )),
            _ => WordRange::TOP,
        },
        // Malformed/unsupported inputs return zero instead of trapping.  Losing
        // that value would incorrectly erase predicate-controlled recovery paths.
        VarintLen => WordRange::new(0, 10, 1).unwrap(),
        VarintElen => WordRange::new(0, 8, 1).unwrap(),
        Vfindb | Vmatchlen => WordRange::new(0, 32, 1).unwrap(),
        LdLsbU => WordRange::new(0, 255, 1).unwrap(),
        LdLshU => WordRange::new(0, 65535, 1).unwrap(),
        LdLswU => WordRange::new(0, u32::MAX as u64, 1).unwrap(),
        _ => WordRange::TOP,
    };
    match i.opcode {
        Movi => {
            v.poison = false;
            v.dependencies.clear();
        }
        Mov => return a.clone(),
        Add | Sub | Addi => {
            let k = if i.opcode == Addi {
                imm.singleton()
            } else {
                c.range.singleton()
            };
            if let (Some(x), Some(k)) = (a.affine, k) {
                let offset = if i.opcode == Sub {
                    x.offset - k as i128
                } else {
                    x.offset
                        + if i.opcode == Addi {
                            i.immediate().unwrap() as i128
                        } else {
                            k as i128
                        }
                };
                let nowrap = if i.opcode == Sub {
                    a.range.min() >= k
                } else if i.opcode == Addi && i.immediate().unwrap() < 0 {
                    a.range.min() >= i.immediate().unwrap().unsigned_abs()
                } else {
                    a.range.max().checked_add(k).is_some()
                };
                if nowrap {
                    v.affine = Some(Affine { offset, ..x });
                }
            }
        }
        Mul | Shl | Shli => {
            let (source, k) = if i.opcode == Mul {
                if let Some(k) = c.range.singleton() {
                    (a, Some(k))
                } else {
                    (c, a.range.singleton())
                }
            } else {
                (
                    a,
                    if i.opcode == Shli {
                        Some(1u64 << (i.immediate().unwrap() as u64 & 63))
                    } else {
                        c.range.singleton().map(|n| 1u64 << (n & 63))
                    },
                )
            };
            if let (Some(affine), Some(k)) = (source.affine, k)
                && source.range.max().checked_mul(k).is_some()
                && k > 0
                && let (Some(scale), Some(offset)) = (
                    affine.scale.checked_mul(k),
                    affine.offset.checked_mul(k as i128),
                )
            {
                v.affine = Some(Affine {
                    scale,
                    offset,
                    ..affine
                });
                v.range = source.range.wrapping_mul(WordRange::constant(k));
            }
        }
        Bget => {
            return Value {
                poison: false,
                ..b.registers.branch[i.ra as usize].clone()
            };
        }
        LcGet => {
            return Value {
                poison: false,
                ..b.registers.lc.clone()
            };
        }
        MovSr => {
            v.poison = false;
            v.dependencies = match i.ra {
                2 => b.registers.lc.dependencies.clone(),
                3 => b.registers.ec.dependencies.clone(),
                8..=15 => b.registers.branch[(i.ra - 8) as usize].dependencies.clone(),
                _ => BTreeSet::new(),
            };
        }
        LdS | LdSa => {
            v.poison = true;
        }
        LdLsd | LdLsw | LdLsbU | LdLsh | LdLshU | LdLswU | LdLsb | LdA | LdgWait | MboxRecv => {
            v.poison = false
        }
        ScLdw | ScLdd => {
            let old = &b.registers.scalar[b.physical(Bank::Scalar, i.rd).index as usize];
            v.poison = false;
            if i.opcode == ScLdw {
                v.range = WordRange::new(0, u32::MAX as u64, 1).unwrap();
            }
            v = match cache_hit(i, b) {
                Some(false) => old.clone(),
                Some(true) => v,
                None => v.join(old, false),
            };
        }
        LdC => {
            let old = &b.registers.scalar[b.physical(Bank::Scalar, i.rd).index as usize];
            v = v.join(old, false);
        }
        Sel => {
            if let Descriptor::Predicate(p) = i.descriptor {
                let p = b.p(p);
                v = if b.registers.predicates[p as usize].truth == 2 {
                    a.clone()
                } else {
                    c.clone()
                };
                v.dependencies
                    .extend(&b.registers.predicates[p as usize].dependencies);
            }
        }
        _ => {}
    }

    if v.poison
        && !matches!(i.opcode, Mov | Sel)
        && !(matches!(i.opcode, ScLdw | ScLdd) && cache_hit(i, b) == Some(false))
    {
        v.range = v.range.join(WordRange::constant(0));
        v.affine = None;
    }
    v
}
fn value_effects(
    i: &Instruction,
    b: &Bundle,
    before: &BankFacts,
    after: &mut BankFacts,
    active: bool,
    env: &Environment<'_>,
    e: &mut Evidence,
) -> Result<()> {
    use Opcode::*;
    if matches!(i.opcode, MovSr | MovRs) {
        special(i, before, after, env)?;
    }
    if matches!(i.opcode.spec().format, Format::Cmp | Format::Tbit) {
        return compare(i, b, before, after, active);
    }
    if matches!(i.opcode.spec().format, Format::Plogic) {
        let a = &before.registers.predicates[before.p(i.ra) as usize];
        let b = &before.registers.predicates[before.p(i.rb) as usize];
        let truth = match i.opcode {
            Pnot => ((a.truth & 1) << 1) | ((a.truth & 2) >> 1),
            Pand => {
                let mut t = 0;
                for x in [false, true] {
                    for y in [false, true] {
                        if a.truth & (if x { 2 } else { 1 }) != 0
                            && b.truth & (if y { 2 } else { 1 }) != 0
                        {
                            t |= if x && y { 2 } else { 1 }
                        }
                    }
                }
                t
            }
            _ => {
                let mut t = 0;
                for x in [false, true] {
                    for y in [false, true] {
                        if a.truth & (if x { 2 } else { 1 }) != 0
                            && b.truth & (if y { 2 } else { 1 }) != 0
                        {
                            t |= if x || y { 2 } else { 1 }
                        }
                    }
                }
                t
            }
        };
        let p = before.p(i.rd) as usize;
        after.registers.predicates[p].truth = truth;
        after.registers.predicates[p].dependencies =
            a.dependencies.union(&b.dependencies).copied().collect();
        let a_facts = std::array::from_fn(|n| predicate_facts(before, before.p(i.ra), n == 1));
        let b_facts = std::array::from_fn(|n| predicate_facts(before, before.p(i.rb), n == 1));
        after.registers.predicates[p].requirements = if i.opcode == Pnot {
            [a_facts[1].clone(), a_facts[0].clone()]
        } else {
            logic_facts(a_facts, a.truth, b_facts, b.truth, i.opcode == Pand)
        };
        return Ok(());
    }
    let mut scalar = scalar_result(i, before, b.end, env);
    if matches!(
        i.opcode,
        LdLsd | LdLsb | LdLsh | LdLsw | LdLsbU | LdLshU | LdLswU | LdS | LdA | LdSa | LdC
    ) && let Some(fs) = footprints(i, before, env, e, b.pc)?
    {
        let matched = i.opcode == LdC && fs.first().is_some_and(|f| ldc_match(i, before, f));
        if matched {
            scalar = before.r(i.rd).clone();
        } else {
            scalar = super::forwarding::load(&fs, before, env.local_words);
            scalar
                .dependencies
                .extend(before.r(i.ra).dependencies.iter().copied());
            scalar.poison =
                matches!(i.opcode, LdS | LdSa) && !local_access(i, before, env).unwrap().all_valid;
            if scalar.poison {
                scalar.range = if fs.is_empty() {
                    WordRange::constant(0)
                } else {
                    scalar.range.join(WordRange::constant(0))
                };
            }
            if let Some(n) = scalar.range.singleton() {
                scalar.range = WordRange::constant(match i.opcode {
                    LdLsb => (n as i8 as i64) as u64,
                    LdLsh => (n as i16 as i64) as u64,
                    LdLsw => (n as i32 as i64) as u64,
                    _ => n,
                });
            }
        }
    }

    if i.opcode == ChkS || i.opcode == ChkA {
        return Ok(());
    }
    for a in i.accesses() {
        if let Access::Write(d) = a {
            let r = if d.binding == Binding::Physical {
                d.register
            } else {
                d.register.physical(before.registers.rrb)
            };
            if r.constant() {
                continue;
            }
            match r.bank {
                Bank::Scalar => {
                    let v = if let Descriptor::Memory(m) = i.descriptor
                        && m.post.is_some()
                        && r == before.physical(Bank::Scalar, i.ra)
                    {
                        let mut v = before.r(i.ra).clone();
                        v.range = v
                            .range
                            .wrapping_add(WordRange::constant(m.post.unwrap() as u64));
                        v.affine = None;
                        v.poison = false;
                        v
                    } else {
                        scalar.clone()
                    };
                    after.registers.scalar[r.index as usize] = v;
                    if after.registers.scalar[r.index as usize].affine.is_none()
                        && after.registers.scalar[r.index as usize]
                            .range
                            .singleton()
                            .is_none()
                    {
                        after.registers.scalar[r.index as usize].affine = after.fresh()?.affine;
                    }
                }
                Bank::Vector => {
                    let mut v = source_summary(i, before);
                    if matches!(i.opcode, Vld | Vgather) {
                        if let Some(fs) = footprints(i, before, env, e, b.pc)? {
                            v.dependencies.extend(
                                super::forwarding::load(&fs, before, env.local_words).dependencies,
                            );
                        }
                        v.poison = false;
                    }
                    if i.opcode == Vbcast
                        && let Descriptor::Typed { ty, .. } = i.descriptor
                    {
                        v = before.r(i.ra).clone();
                        v.affine = None;
                        v.range = v.range.singleton().map_or(WordRange::TOP, |bits| {
                            let width = ty.bits();
                            let mask = u64::MAX >> (64 - width);
                            let word = (bits & mask) * (u64::MAX / mask);
                            Value::vector_words([word; 4])
                        });
                    }
                    after.registers.vector[r.index as usize] = v;
                }
                Bank::Branch => {
                    let value =
                        match i.opcode {
                            Bprep => Value::constant(i.target(b.end).map_err(|x| {
                                error("target", &x, "fix the preparation relocation")
                            })? as u64),
                            BrCall => Value::constant(b.end as u64),
                            _ => before.r(i.ra).clone(),
                        };
                    after.registers.branch[r.index as usize] = Value {
                        poison: false,
                        ..value
                    };
                    after.registers.preparations[r.index as usize] = if i.opcode == Bprep {
                        Some(Preparation {
                            targets: BTreeSet::from([i.target(b.end).unwrap()]),
                            age: 0,
                        })
                    } else {
                        None
                    };
                }
                Bank::Lc if matches!(i.opcode, LcSet | LoopSet) => {
                    after.registers.lc = Value {
                        poison: false,
                        ..before.r(i.ra).clone()
                    }
                }
                Bank::Ec if i.opcode == LoopSet => {
                    if let Descriptor::Loop { epilogue } = i.descriptor {
                        after.registers.ec = Value::constant(epilogue as u64)
                    }
                }
                Bank::Rrb if i.opcode == LoopSet => after.registers.rrb = 0,
                Bank::Predicate if i.opcode == LoopSet => {
                    after.registers.predicates[r.index as usize].truth =
                        if r.index == 8 { 2 } else { 1 }
                }
                Bank::Predicate if matches!(i.opcode, ScLdw | ScLdd | ScStw | ScStd) => {
                    after.registers.predicates[r.index as usize].truth = match cache_hit(i, before)
                    {
                        Some(true) => 1,
                        Some(false) => 2,
                        None => 3,
                    }
                }
                _ => {}
            }
        }
    }
    if matches!(i.opcode, Bset | LcSet | MovRs) || i.opcode.spec().class == 0 {
        env.check(e, b.pc, DynamicCheckKind::OperandPoison);
    }
    Ok(())
}
fn compare(
    i: &Instruction,
    b: &Bundle,
    before: &BankFacts,
    after: &mut BankFacts,
    active: bool,
) -> Result<()> {
    let mode = if let Descriptor::Compare(m) = i.descriptor {
        m
    } else {
        0
    };
    let a = before.r(i.ra);
    let c = before.r(i.rb);
    let p = before.p(i.rd);
    let q = before.p(i.rd + 1);
    let t = if !active {
        1
    } else if i.opcode == Opcode::Tbit {
        a.range
            .singleton()
            .map(|n| if n & (1 << i.rb) != 0 { 2 } else { 1 })
            .unwrap_or(3)
    } else {
        truth_compare(i.opcode, a.range, c.range)
    };
    let poisoned = active && (a.poison || i.opcode != Opcode::Tbit && c.poison);
    let mut pair_truth = [t, ((t & 1) << 1) | ((t & 2) >> 1)];
    if !active {
        pair_truth = [1, 1]
    }
    if poisoned {
        pair_truth[0] |= 1;
        pair_truth[1] |= 1;
    }
    for (dst, t) in [p, q].into_iter().zip(pair_truth) {
        let old = before.registers.predicates[dst as usize].truth;
        let combined = if mode == 2 {
            let mut r = 0;
            for a in [false, true] {
                for b in [false, true] {
                    if old & (if a { 2 } else { 1 }) != 0 && t & (if b { 2 } else { 1 }) != 0 {
                        r |= if a && b { 2 } else { 1 }
                    }
                }
            }
            r
        } else if mode == 3 {
            let mut r = 0;
            for a in [false, true] {
                for b in [false, true] {
                    if old & (if a { 2 } else { 1 }) != 0 && t & (if b { 2 } else { 1 }) != 0 {
                        r |= if a || b { 2 } else { 1 }
                    }
                }
            }
            r
        } else {
            t
        };
        after.registers.predicates[dst as usize].truth =
            if poisoned { combined | 1 } else { combined };
        let deps = &mut after.registers.predicates[dst as usize].dependencies;
        if active {
            deps.extend(a.dependencies.iter().copied());
            if i.opcode != Opcode::Tbit {
                deps.extend(c.dependencies.iter().copied());
            }
        }
        if mode >= 2 {
            deps.extend(
                before.registers.predicates[dst as usize]
                    .dependencies
                    .iter()
                    .copied(),
            );
        }
        if mode >= 2 && active && i.opcode != Opcode::Tbit {
            let c = Condition {
                opcode: i.opcode,
                left: before.physical(Bank::Scalar, i.ra).index,
                right: before.physical(Bank::Scalar, i.rb).index,
                positive: dst == p,
                pc: b.pc,
            };
            let newer = std::array::from_fn(|n| {
                if n == 1 {
                    vec![c]
                } else if !poisoned {
                    vec![Condition {
                        positive: !c.positive,
                        ..c
                    }]
                } else {
                    vec![]
                }
            });
            let older = std::array::from_fn(|n| predicate_facts(before, dst, n == 1));
            after.registers.predicates[dst as usize].requirements =
                logic_facts(older, old, newer, t, mode == 2);
        }
        if mode < 2 && active && i.opcode != Opcode::Tbit {
            after.registers.predicates[dst as usize].condition = Some(Condition {
                opcode: i.opcode,
                left: before.physical(Bank::Scalar, i.ra).index,
                right: before.physical(Bank::Scalar, i.rb).index,
                positive: dst == p,
                pc: b.pc,
            });
        }
    }
    if mode < 2 || mode == 2 && before.registers.exclusive.contains(&pair(p, q)) {
        after.registers.exclusive.insert(pair(p, q));
    }
    if mode < 2 && active && !poisoned {
        after.registers.exhaustive.insert(pair(p, q));
    }
    Ok(())
}
fn special(
    i: &Instruction,
    before: &BankFacts,
    after: &mut BankFacts,
    env: &Environment<'_>,
) -> Result<()> {
    if i.opcode == Opcode::MovSr {
        if i.ra >= 16 && !matches!(i.ra, 23 | 30) && !before.supervisor {
            return Err(error(
                "privilege",
                "user reads a supervisor special register",
                "move the operation to a verified supervisor region",
            ));
        }
        return Ok(());
    }
    if !before.supervisor && !matches!(i.rd,2..=4|8..=15) {
        return Err(error(
            "privilege",
            "user writes a privileged special register",
            "use a verified supervisor service",
        ));
    }
    let value = before.r(i.ra).range.singleton();
    match i.rd {
        2 => {
            after.registers.lc = Value {
                poison: false,
                ..before.r(i.ra).clone()
            }
        }
        3 => {
            after.registers.ec = Value {
                poison: false,
                ..before.r(i.ra).clone()
            }
        }
        4 => {
            let n = value.filter(|n| *n < 64).ok_or_else(|| {
                error(
                    "rotation mapping",
                    "RRB write is not proven in 0..63",
                    "mask/prove the mapping before the quiet write",
                )
            })?;
            after.registers.rrb = n as u8;
        }
        8..=15 => {}
        23 => {
            let n = value.filter(|n| *n <= 1).ok_or_else(|| {
                error(
                    "privilege transition",
                    "PRIV value is not 0 or 1",
                    "establish the target privilege and verified next region",
                )
            })?;
            after.supervisor = n == 1;
        }
        _ => {
            return Err(error(
                "supervisor state",
                "special-register update requires a checked deployment/repair transition",
                "use the host contract; MODE, trap windows and wait configuration are not ordinary scalar writes",
            ));
        }
    }
    let _ = env;
    Ok(())
}
fn speculation_effects(
    i: &Instruction,
    b: &Bundle,
    before: &BankFacts,
    _after: &mut BankFacts,
    env: &Environment<'_>,
    e: &mut Evidence,
) -> Result<()> {
    let dependency = if i.opcode == Opcode::LdC {
        before
            .r(i.ra)
            .dependencies
            .union(&before.registers.predicates[before.p(i.guard) as usize].dependencies)
            .copied()
            .collect()
    } else {
        source_summary(i, before).dependencies
    };
    let dependent_memory = i.opcode.spec().class == 0
        && !matches!(
            i.opcode,
            Opcode::Scommit | Opcode::Sabort | Opcode::LdgWait | Opcode::DmaWait | Opcode::Fence
        );
    if dependent_memory
        && dependency.iter().any(|d| {
            before
                .resources
                .speculation
                .get(d)
                .is_none_or(|s| !s.checked || !s.bounded)
        })
    {
        return Err(error(
            "speculative dependency",
            "dependent memory operation precedes its checked bounds/recovery condition",
            "check poison/alias and prove the controlling bounds before dependent access",
        ));
    }
    let control_deps = match i.opcode {
        Opcode::BrRet => before.registers.branch[0].dependencies.clone(),
        Opcode::BrReg => before.registers.branch[i.rd as usize].dependencies.clone(),
        Opcode::BrCloop | Opcode::BrCtop => before
            .registers
            .lc
            .dependencies
            .union(&before.registers.ec.dependencies)
            .copied()
            .collect(),
        _ => BTreeSet::new(),
    };
    if control_deps.iter().any(|d| {
        before
            .resources
            .speculation
            .get(d)
            .is_none_or(|s| !s.checked || !s.bounded)
    }) {
        return Err(error(
            "speculative control",
            "counter/branch alias retains an unvalidated dependency",
            "validate bounds and the matching check before the transfer",
        ));
    }
    let observable = i.opcode.spec().name.starts_with("st.")
        || matches!(
            i.opcode,
            Opcode::Vst
                | Opcode::Scommit
                | Opcode::Stg
                | Opcode::AmoAdd
                | Opcode::AmoCas
                | Opcode::AmoSwap
                | Opcode::MboxSend
                | Opcode::DmaGet
                | Opcode::DmaGet2d
                | Opcode::DmaGather
                | Opcode::Ifetch
                | Opcode::DmaPut
                | Opcode::DmaCopy
                | Opcode::DmaScatter
                | Opcode::ScFill
                | Opcode::ScFlush
                | Opcode::ScStw
                | Opcode::ScStd
        );
    if observable
        && before
            .resources
            .speculation
            .values()
            .any(|s| !s.checked || !s.bounded)
    {
        return Err(error(
            "speculation publication",
            "observable effect precedes a controlling check",
            "move the effect after the checked bounds path or use the recovery path",
        ));
    }
    if matches!(
        i.opcode,
        Opcode::Br | Opcode::BrReg | Opcode::BrCall | Opcode::BrRet
    ) && before.registers.predicates[before.p(i.guard) as usize]
        .dependencies
        .iter()
        .any(|d| {
            before
                .resources
                .speculation
                .get(d)
                .is_none_or(|s| !s.checked || !s.bounded)
        })
    {
        return Err(error(
            "speculative control",
            "poison/dependency-derived control precedes validation",
            "validate the region before using a dependent predicate",
        ));
    }
    let _ = (b, env, e);
    Ok(())
}
fn successors(
    active: bool,
    b: &Bundle,
    before: &BankFacts,
    mut after: BankFacts,
    program: &ProgramStructure,
    env: &Environment<'_>,
    e: &mut Evidence,
) -> Result<Vec<Edge>> {
    use Opcode::*;
    let last = b.instructions.last().unwrap();
    let mut raw: Vec<(usize, BankFacts, Vec<u64>)> = vec![];
    let direct = || {
        last.target(b.end)
            .map_err(|s| error("control target", &s, "fix the relocated target"))
    };
    let native_costs =
        |target| {
            if before.registers.preparations.iter().flatten().any(|prep| {
                prep.age == 4 && prep.targets.len() == 1 && prep.targets.contains(&target)
            }) {
                vec![1]
            } else if !program.control().preparations.contains(&target) {
                // Reset and repair cannot create a token. An address absent
                // from decoded preparation targets can only use a cold transfer.
                vec![3]
            } else {
                // The proof records minimum ages and guaranteed tokens. Lost
                // provenance at a join can hide either a hit or a fallback.
                vec![1, 3]
            }
        };
    match last.opcode {
        Halt | Trap => {}
        Eret => {
            return Err(error(
                "resume contract",
                "eret needs a checked suspended-state contract",
                "verify handler entry and every retry/alternate target first",
            ));
        }
        Br if active => raw.push((direct()?, after, vec![3])),
        BrReg if active => {
            env.check(e, b.pc, DynamicCheckKind::PreparedTargetMembership);
            let prep = before.registers.preparations[last.rd as usize]
                .as_ref()
                .ok_or_else(|| {
                    error(
                        "preparation provenance",
                        "register branch has no current preparation token",
                        "dominate it with bprep and do not overwrite that branch register",
                    )
                })?;
            for target in &prep.targets {
                if !program.control().indirect.contains(target) {
                    return Err(error(
                        "indirect target",
                        "preparation target is absent from derived metadata",
                        "rebuild final-byte control metadata",
                    ));
                }
                let costs = if prep.age == 4 { vec![1] } else { vec![1, 3] };
                raw.push((*target, after.clone(), costs));
            }
        }
        BrCall => {
            let target = direct()?;
            raw.push((target, after, native_costs(target)));
        }
        BrRet => {
            env.check(e, b.pc, DynamicCheckKind::ReturnMembership);
            let known = before.registers.branch[0].range.singleton();
            for target in &program.control().returns {
                if known.is_none_or(|pc| pc == *target as u64) {
                    raw.push((*target, after.clone(), native_costs(*target)));
                }
            }
        }
        ChkS | ChkA if active => {
            if last.opcode == ChkA {
                env.check(e, b.pc, DynamicCheckKind::ActIdentityAddressWidth);
            }
            let dst = before.physical(Bank::Scalar, last.rd).index;
            let value = &before.registers.scalar[dst as usize];
            let may_fail = value.poison
                || last.opcode == ChkA
                    && !before
                        .resources
                        .act
                        .iter()
                        .any(|a| a.destination == dst && a.valid);
            if may_fail {
                let failure = after.clone();
                raw.push((direct()?, failure, vec![3]));
            }
            if last.opcode == ChkA && !before.resources.act_possible.contains(&dst) { // A definite missing identity has only its recovery edge.
            } else {
                // A check reads the old issue snapshot. It cannot refine a
                // newer physical destination or resurrect a clobbered record.
                let overwritten = after
                    .registers
                    .ready
                    .contains_key(&crate::v1::Register::new(Bank::Scalar, dst));
                if !overwritten {
                    after.registers.scalar[dst as usize].poison = false;
                }
                let validated = if last.opcode == ChkA && !overwritten {
                    after
                        .resources
                        .act
                        .iter_mut()
                        .find(|a| {
                            a.destination == dst
                                && after.resources.act_possible.contains(&dst)
                                && !e
                                    .accesses
                                    .iter()
                                    .any(|(_, _, f)| f.write && !f.disjoint(&a.footprint))
                        })
                        .and_then(|a| {
                            a.valid = true;
                            a.origin
                        })
                } else {
                    None
                };
                for d in &value.dependencies {
                    if let Some(s) = after.resources.speculation.get_mut(d) {
                        let alias_valid = validated == Some(*d)
                            && before.resources.act.iter().any(|a| {
                                a.destination == dst
                                    && a.origin == Some(*d)
                                    && a.footprint.same_address(&s.footprint)
                            });
                        if !s.alias || alias_valid {
                            s.checked = true;
                            s.checks.insert(b.pc);
                        }
                    }
                }
                raw.push((b.end, after, vec![1]));
            }
        }
        BrCloop | BrCtop => {
            if let Some(nonzero) = before.registers.lc.range.intersect(1, u64::MAX) {
                let mut taken = after.clone();
                taken.registers.lc.range = nonzero.wrapping_sub(WordRange::constant(1));
                if last.opcode == BrCtop {
                    rotate(&mut taken, before, true)
                }
                raw.push((direct()?, taken, vec![1]));
            }
            if before.registers.lc.range.contains(0) {
                if last.opcode == BrCtop
                    && let Some(ep) = before.registers.ec.range.intersect(2, u64::MAX)
                {
                    let mut taken = after.clone();
                    taken.registers.lc = Value::constant(0);
                    taken.registers.ec.range = ep.wrapping_sub(WordRange::constant(1));
                    rotate(&mut taken, before, false);
                    raw.push((direct()?, taken, vec![1]));
                }
                if last.opcode == BrCloop || before.registers.ec.range.min() <= 1 {
                    after.registers.lc = Value::constant(0);
                    if last.opcode == BrCtop {
                        after.registers.ec.range =
                            before.registers.ec.range.intersect(0, 1).unwrap();
                    }
                    raw.push((b.end, after, vec![1]));
                }
            }
        }
        NopN if active => raw.push((b.end, after, vec![last.immediate().unwrap().max(1) as u64])),
        LdgWait | DmaWait | MboxRecv | Fence => {
            let class = match last.opcode {
                LdgWait => 0,
                DmaWait => 1,
                MboxRecv => 2,
                _ => 3,
            };
            // F completion may occur at every offset. After the fixed horizon all calendars
            // are saturated; enumerating further delays cannot create another conflict.
            let costs = if env.deployment.mode() & 1 != 0 {
                vec![env.deployment.waits()[class]]
            } else {
                (1..=17).collect()
            };
            raw.push((b.end, after, costs));
        }
        _ => raw.push((b.end, after, vec![1])),
    }
    let mut out = vec![];
    for (pc, s, costs) in raw {
        for cost in costs {
            out.push(Edge {
                pc,
                state: s.clone(),
                duration: super::time::Countdown::exact(cost),
                accesses: e.accesses.clone(),
            });
        }
    }
    Ok(out)
}

fn rotate(s: &mut BankFacts, before: &BankFacts, inject: bool) {
    s.registers.rrb = before.registers.rrb.wrapping_sub(1) & 63;
    let p = before.p(15);
    s.forget_predicate(p);
    s.registers.predicates[p as usize].truth = if inject { 2 } else { 1 };
}

fn establish_bounds(s: &mut BankFacts, _p: &ProgramStructure, env: &Environment<'_>) -> Result<()> {
    let mut witnesses = vec![];
    for (id, origin) in &s.resources.speculation {
        let f = &origin.footprint;
        if f.bytes == 0 || f.space != Space::Local(env.context.core) {
            continue;
        }
        for pred in &s.registers.predicates {
            if pred.truth != 2 {
                continue;
            }
            for c in pred
                .condition
                .iter()
                .chain(pred.requirements[1].iter())
                .copied()
            {
                let a = &s.registers.scalar[c.left as usize];
                let b = &s.registers.scalar[c.right as usize];
                let op = if c.positive {
                    c.opcode
                } else {
                    negate(c.opcode)
                };
                let (source, limit, inclusive) = match op {
                    Opcode::CmpLtu | Opcode::CmpLt => (a, b, false),
                    Opcode::CmpLeu | Opcode::CmpLe => (a, b, true),
                    Opcode::CmpGtu | Opcode::CmpGt => (b, a, false),
                    Opcode::CmpGeu | Opcode::CmpGe => (b, a, true),
                    _ => continue,
                };
                if source.poison || limit.poison {
                    continue;
                }
                let relation = match (source.affine, f.affine) {
                    (Some(a), Some(b))
                        if a.symbol == b.symbol && b.scale.is_multiple_of(a.scale) =>
                    {
                        let ratio = b.scale / a.scale;
                        a.offset
                            .checked_mul(ratio as i128)
                            .and_then(|n| b.offset.checked_sub(n))
                            .map(|off| (ratio, off))
                    }
                    _ => source
                        .range
                        .singleton()
                        .and_then(|n| f.starts.singleton().map(|m| (1, m as i128 - n as i128))),
                };
                let Some((scale, offset)) = relation else {
                    continue;
                };
                let lo = (source.range.min() as i128)
                    .checked_mul(scale as i128)
                    .and_then(|n| n.checked_add(offset));
                let hi = (source.range.max() as i128)
                    .checked_mul(scale as i128)
                    .and_then(|n| n.checked_add(offset))
                    .and_then(|n| n.checked_add(f.bytes as i128));
                let (Some(lo), Some(hi)) = (lo, hi) else {
                    continue;
                };
                if lo < 0 || hi > env.profile.local_bytes as i128 || hi < lo {
                    continue;
                }
                let candidate = Footprint {
                    starts: WordRange::new(lo as u64, (hi - f.bytes as i128) as u64, 1).unwrap(),
                    ..f.clone()
                };
                if env.owned(&candidate, s, true).is_err() {
                    continue;
                }
                let literal_end = scale == 1 && hi <= limit.range.min() as i128;
                let array_end = (limit.range.max() as i128 + i128::from(inclusive))
                    .checked_mul(scale as i128)
                    .and_then(|n| n.checked_add(offset));
                let array = scale >= f.bytes
                    && offset >= 0
                    && array_end.is_some_and(|end| {
                        end >= offset
                            && end <= env.profile.local_bytes as i128
                            && env
                                .owned(
                                    &Footprint {
                                        space: f.space,
                                        starts: WordRange::constant(offset as u64),
                                        bytes: (end - offset) as u64,
                                        write: false,
                                        affine: None,
                                    },
                                    s,
                                    true,
                                )
                                .is_ok()
                    });
                if literal_end || array {
                    witnesses.push((*id, c.pc));
                }
            }
        }
    }
    for (id, pc) in witnesses {
        let origin = s.resources.speculation.get_mut(&id).unwrap();
        origin.bounded = true;
        origin.bounds.insert(pc);
    }
    Ok(())
}
