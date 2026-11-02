//! Register/tag scheduling analysis. This is not whole-deployment memory/lease approval.
//! Engines must never execute a program merely because this individual pass succeeds.
use super::{
    Access, Bank, Bundle, Descriptor, Format, Instruction, Opcode,
    effects::{Binding, Register, ResourceEffect, TagBank, Visibility},
    profile::MachineProfile,
    structure::ProgramStructure,
};
use crate::Result;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Truth {
    False,
    True,
    Unknown,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    ready: BTreeMap<Register, u8>,
    ports: [[u8; 16]; 7],
    values: [Option<u64>; 64],
    clean: [bool; 64],
    vclean: [bool; 32],
    bvalues: [Option<u64>; 8],
    predicates: [Truth; 16],
    exclusive: BTreeSet<(u8, u8)>,
    exhaustive: BTreeSet<(u8, u8)>,
    lc: Option<u64>,
    ec: Option<u64>,
    async_tags: [bool; 16],
    dma_tags: [bool; 8],
    ssb: u8,
    commit: u8,
}
impl Default for State {
    fn default() -> Self {
        let mut p = [Truth::False; 16];
        p[0] = Truth::True;
        Self {
            ready: BTreeMap::new(),
            ports: [[0; 16]; 7],
            values: [Some(0); 64],
            clean: [true; 64],
            vclean: [true; 32],
            bvalues: [Some(0); 8],
            predicates: p,
            exclusive: BTreeSet::new(),
            exhaustive: BTreeSet::new(),
            lc: Some(0),
            ec: Some(0),
            async_tags: [false; 16],
            dma_tags: [false; 8],
            ssb: 0,
            commit: 0,
        }
    }
}
fn pair(a: u8, b: u8) -> (u8, u8) {
    if a < b { (a, b) } else { (b, a) }
}
impl State {
    fn excludes(&self, a: u8, b: u8) -> bool {
        self.predicates[a as usize] == Truth::False
            || self.predicates[b as usize] == Truth::False
            || (a != b && self.exclusive.contains(&pair(a, b)))
    }
    fn covers(&self, a: u8, b: u8) -> bool {
        self.predicates[a as usize] == Truth::True
            || self.predicates[b as usize] == Truth::True
            || (a != b && self.exhaustive.contains(&pair(a, b)))
    }
    fn forget_predicate(&mut self, p: u8) {
        self.exclusive.retain(|(a, b)| *a != p && *b != p);
        self.exhaustive.retain(|(a, b)| *a != p && *b != p);
        self.predicates[p as usize] = Truth::Unknown;
    }
    fn quiet(&self) -> bool {
        self.ready.values().all(|n| *n == 0)
            && self.ssb == 0
            && self.commit == 0
            && !self.async_tags.iter().any(|x| *x)
            && !self.dma_tags.iter().any(|x| *x)
    }
    fn age(&mut self, n: u64) {
        let n = n.min(16) as usize;
        for v in self.ready.values_mut() {
            *v = v.saturating_sub(n as u8);
        }
        self.ready.retain(|_, v| *v != 0);
        self.commit = self.commit.saturating_sub(n as u8);
        for p in &mut self.ports {
            let old = *p;
            for (i, v) in p.iter_mut().enumerate() {
                *v = old.get(i + n).copied().unwrap_or(0);
            }
        }
    }
    fn join(&mut self, other: &Self) -> Result<bool> {
        if self.async_tags != other.async_tags || self.dma_tags != other.dma_tags {
            return Err("tag lifetimes disagree at join".into());
        }
        let old = self.clone();
        for (r, n) in &other.ready {
            self.ready
                .entry(*r)
                .and_modify(|a| *a = (*a).max(*n))
                .or_insert(*n);
        }
        for (a, b) in self
            .ports
            .iter_mut()
            .flatten()
            .zip(other.ports.iter().flatten())
        {
            *a = (*a).max(*b);
        }
        for (a, b) in self.values.iter_mut().zip(other.values) {
            if *a != b {
                *a = None;
            }
        }
        for (a, b) in self.clean.iter_mut().zip(other.clean) {
            *a &= b;
        }
        for (a, b) in self.vclean.iter_mut().zip(other.vclean) {
            *a &= b;
        }
        for (a, b) in self.bvalues.iter_mut().zip(other.bvalues) {
            if *a != b {
                *a = None;
            }
        }
        for (a, b) in self.predicates.iter_mut().zip(other.predicates) {
            if *a != b {
                *a = Truth::Unknown;
            }
        }
        self.exclusive = self
            .exclusive
            .intersection(&other.exclusive)
            .copied()
            .collect();
        self.exhaustive = self
            .exhaustive
            .intersection(&other.exhaustive)
            .copied()
            .collect();
        if self.lc != other.lc {
            self.lc = None;
        }
        if self.ec != other.ec {
            self.ec = None;
        }
        self.ssb = self.ssb.max(other.ssb);
        self.commit = self.commit.max(other.commit);
        Ok(*self != old)
    }
}
#[derive(Clone, Debug)]
pub struct TimingAnalysis {
    pub visited_states: usize,
    pub reachable_mappings: BTreeMap<usize, BTreeSet<u8>>,
    pub max_writebacks: [u8; 7],
}
/// period=1 for switch-on-wait/local schedules, period=4 for fixed interleave.
/// Roots start at reset. Handler and repaired-state contracts need separate entry facts.
pub fn analyze(
    program: &ProgramStructure,
    profile: &MachineProfile,
    period: u8,
) -> Result<TimingAnalysis> {
    if !matches!(period, 1 | 4) {
        return Err("unsupported issue period".into());
    }
    let mut incoming: BTreeMap<(usize, u8), State> = program
        .roots
        .iter()
        .map(|pc| ((*pc, 0), State::default()))
        .collect();
    let mut queue: VecDeque<_> = incoming.keys().copied().collect();
    let mut out = TimingAnalysis {
        visited_states: 0,
        reachable_mappings: BTreeMap::new(),
        max_writebacks: [0; 7],
    };
    while let Some((pc, rrb)) = queue.pop_front() {
        out.visited_states += 1;
        if out.visited_states > 1_000_000 {
            return Err("timing dataflow state limit exceeded".into());
        }
        out.reachable_mappings.entry(pc).or_default().insert(rrb);
        let before = incoming[&(pc, rrb)].clone();
        let bundle = &program.bundles[&pc];
        let loc = |e: String| format!("bundle {pc}, RRB {rrb}: {e}");
        if (program.control.calls.contains(&pc)
            || program.control.returns.contains(&pc)
            || program.control.indirect.contains(&pc))
            && !before.quiet()
        {
            return Err(loc("control entry requires quiet incoming state".into()));
        }
        if (program.control.calls.contains(&pc) || program.control.returns.contains(&pc))
            && rrb != 0
        {
            return Err(loc("native entry requires RRB=0".into()));
        }
        let mut after = step(bundle, &before, rrb, profile).map_err(loc)?;
        for (bank, p) in after.ports.iter().enumerate() {
            out.max_writebacks[bank] = out.max_writebacks[bank].max(*p.iter().max().unwrap());
        }
        let last = bundle.instructions.last().unwrap();
        let successors = program.edges.get(&pc).cloned().unwrap_or_default();
        let new_rrbs: Vec<u8> = if last.opcode == Opcode::LoopSet {
            vec![0]
        } else if last.opcode == Opcode::MovRs && last.rd == 4 {
            match before.values[Register::new(Bank::Scalar, last.ra).physical(rrb).index as usize] {
                Some(n) if n < 64 => vec![n as u8],
                Some(_) => vec![],
                None => (0..64).collect(),
            }
        } else {
            vec![rrb]
        };
        for next in successors {
            let taken = next != bundle.end;
            if last.opcode == Opcode::BrCloop
                && ((before.lc == Some(0) && taken)
                    || (before.lc.is_some_and(|n| n != 0) && !taken))
            {
                continue;
            }
            if last.opcode == Opcode::BrCtop {
                let branch = before.lc.is_some_and(|n| n != 0)
                    || before.lc == Some(0) && before.ec.is_some_and(|n| n > 1);
                let fall = before.lc == Some(0) && before.ec.is_some_and(|n| n <= 1);
                if (branch && !taken) || (fall && taken) {
                    continue;
                }
            }
            if last.opcode == Opcode::BrCloop {
                after.lc = if taken {
                    before.lc.map(|n| n.saturating_sub(1))
                } else {
                    before.lc
                };
            }
            if last.opcode == Opcode::BrCtop {
                after.lc = if taken && before.lc.is_some_and(|n| n != 0) {
                    before.lc.map(|n| n - 1)
                } else {
                    before.lc
                };
                after.ec = if taken && before.lc == Some(0) {
                    before.ec.map(|n| n.saturating_sub(1))
                } else if taken && before.lc.is_none() {
                    None
                } else {
                    before.ec
                };
            }
            let cost = match last.opcode {
                Opcode::NopN if last.guard == 0 => last.immediate().unwrap().max(1) as u64,
                Opcode::Br if taken || last.guard == 0 => 3,
                Opcode::ChkS | Opcode::ChkA if taken => 3,
                _ => 1,
            };
            let cost = cost.div_ceil(period as u64) * period as u64;
            for r in &new_rrbs {
                let mapping = if last.opcode == Opcode::BrCtop && taken {
                    r.wrapping_sub(1) & 63
                } else {
                    *r
                };
                let mut s = after.clone();
                s.age(cost);
                let key = (next, mapping);
                if let Some(prior) = incoming.get_mut(&key) {
                    if prior.join(&s).map_err(&loc)? {
                        queue.push_back(key);
                    }
                } else {
                    incoming.insert(key, s);
                    queue.push_back(key);
                }
            }
        }
    }
    Ok(out)
}
fn port(bank: Bank) -> Option<usize> {
    match bank {
        Bank::Scalar => Some(0),
        Bank::Vector => Some(1),
        Bank::Predicate => Some(2),
        Bank::Branch => Some(3),
        Bank::Lc => Some(4),
        Bank::Ec => Some(5),
        Bank::Rrb => Some(6),
        Bank::Special => None,
    }
}
fn step(bundle: &Bundle, before: &State, rrb: u8, profile: &MachineProfile) -> Result<State> {
    let mut after = before.clone();
    let boundary = bundle.instructions.iter().any(|i| {
        matches!(
            i.opcode,
            Opcode::BrCall
                | Opcode::BrRet
                | Opcode::Halt
                | Opcode::LoopSet
                | Opcode::MovRs
                | Opcode::ScCfg
        )
    });
    if boundary && !before.quiet() {
        return Err("quiet point has pending writes or open resources".into());
    }
    if bundle
        .instructions
        .iter()
        .any(|i| matches!(i.opcode, Opcode::BrCall | Opcode::BrRet))
        && rrb != 0
    {
        return Err("native ABI requires RRB=0".into());
    }
    let mut writers: BTreeMap<Register, Vec<(&Instruction, u8, Visibility)>> = BTreeMap::new();
    for i in &bundle.instructions {
        if before.commit > 0 && i.opcode.spec().class == 0 {
            return Err("memory operation during pending commit".into());
        }
        if before.ssb > 0
            && i.opcode.spec().class == 0
            && !matches!(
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
        {
            return Err("memory command not permitted in open store epoch".into());
        }
        for a in i.accesses() {
            match a {
                Access::Read(r) => {
                    let r = r.physical(rrb);
                    if !r.constant() && before.ready.get(&r).copied().unwrap_or(0) > 0 {
                        return Err(format!("{r:?} read before ready"));
                    }
                }
                Access::Write(d) => {
                    let r = if d.binding == Binding::Physical {
                        d.register
                    } else {
                        d.register.physical(rrb)
                    };
                    if r.constant() {
                        continue;
                    }
                    if before.ready.get(&r).copied().unwrap_or(0) > 0 {
                        return Err(format!("{r:?} reused before prior write completes"));
                    }
                    let unconditional = matches!(i.descriptor, Descriptor::Compare(1));
                    let guard = if unconditional {
                        0
                    } else {
                        Register::new(Bank::Predicate, i.guard).physical(rrb).index
                    };
                    writers.entry(r).or_default().push((i, guard, d.visibility));
                }
            }
        }
    }
    let mut predicate_groups = vec![];
    for (r, group) in &writers {
        let reduction = if r.bank == Bank::Predicate && group.len() > 1 {
            let modes: Vec<_> = group
                .iter()
                .map(|(i, _, _)| {
                    if let Descriptor::Compare(n) = i.descriptor {
                        Some(n)
                    } else {
                        None
                    }
                })
                .collect();
            if modes.iter().any(|m| m.is_some_and(|n| n >= 2)) {
                if !modes.iter().all(|m| *m == modes[0])
                    || !matches!(modes[0], Some(2 | 3))
                    || !group.iter().all(|(i, _, _)| i.rd == group[0].0.rd)
                {
                    return Err("mixed predicate reductions/writes".into());
                }
                true
            } else {
                false
            }
        } else {
            false
        };
        if !reduction {
            for (n, (_, a, _)) in group.iter().enumerate() {
                for (_, b, _) in &group[n + 1..] {
                    if !before.excludes(*a, *b) {
                        return Err(format!("unproved overlapping writes to {r:?}"));
                    }
                }
            }
        }
        let mut latencies = BTreeSet::new();
        for (_, _, when) in group {
            let latency = match when {
                Visibility::Fixed(n) => *n,
                Visibility::WaitCompletion => 1,
            };
            if latency == 0 || latency > 16 {
                return Err("unsupported destination latency".into());
            }
            after
                .ready
                .entry(*r)
                .and_modify(|n| *n = (*n).max(latency))
                .or_insert(latency);
            if *when != Visibility::WaitCompletion {
                latencies.insert(latency);
            }
        }
        if let Some(bank) = port(r.bank) {
            for l in latencies {
                after.ports[bank][l as usize - 1] = after.ports[bank][l as usize - 1]
                    .checked_add(1)
                    .ok_or("writeback reservation overflow")?;
            }
        }
        if r.bank == Bank::Predicate {
            after.forget_predicate(r.index);
            predicate_groups.push((r.index, group));
        }
    }
    let p = &profile.writeback;
    let budgets = [
        p.scalar,
        p.vector,
        p.predicate_bits,
        p.branch,
        p.lc,
        p.ec,
        p.rrb,
    ];
    for (bank, calendar) in after.ports.iter().enumerate() {
        if calendar.iter().any(|n| *n > budgets[bank]) {
            return Err(format!("writeback budget exceeded for bank {bank}"));
        }
    }
    let pair_commit = bundle.instructions.len() == 2
        && bundle
            .instructions
            .iter()
            .all(|i| matches!(i.opcode, Opcode::Scommit | Opcode::Sabort));
    if pair_commit {
        let a = Register::new(Bank::Predicate, bundle.instructions[0].guard)
            .physical(rrb)
            .index;
        let b = Register::new(Bank::Predicate, bundle.instructions[1].guard)
            .physical(rrb)
            .index;
        if !before.excludes(a, b) || !before.covers(a, b) {
            return Err("commit/abort guards must be proven exclusive and exhaustive".into());
        }
        after.ssb = 0;
        after.commit = 16;
    }
    for i in &bundle.instructions {
        let g = Register::new(Bank::Predicate, i.guard).physical(rrb).index;
        let always = before.predicates[g as usize] == Truth::True;
        let (value, clean) = scalar_result(i, before, rrb, bundle.end);
        for a in i.accesses() {
            if let Access::Write(d) = a {
                let r = if d.binding == Binding::Physical {
                    d.register
                } else {
                    d.register.physical(rrb)
                };
                if r.constant() {
                    continue;
                }
                match r.bank {
                    Bank::Scalar => {
                        let val = if matches!(i.descriptor,Descriptor::Memory(m) if m.post.is_some())
                            && r == Register::new(Bank::Scalar, i.ra).physical(rrb)
                        {
                            if let Descriptor::Memory(m) = i.descriptor {
                                before.values[r.index as usize]
                                    .map(|v| v.wrapping_add_signed(m.post.unwrap()))
                            } else {
                                None
                            }
                        } else {
                            value
                        };
                        after.values[r.index as usize] =
                            if always || val == before.values[r.index as usize] {
                                val
                            } else {
                                None
                            };
                        after.clean[r.index as usize] =
                            clean && (always || before.clean[r.index as usize]);
                    }
                    Bank::Vector => {
                        let c = i.accesses().iter().all(|a| match a {
                            Access::Read(r) if r.bank == Bank::Vector => {
                                before.vclean[r.physical(rrb).index as usize]
                            }
                            Access::Read(r) if r.bank == Bank::Scalar => {
                                before.clean[r.physical(rrb).index as usize]
                            }
                            _ => true,
                        });
                        after.vclean[r.index as usize] =
                            c && (always || before.vclean[r.index as usize]);
                    }
                    Bank::Branch => {
                        after.bvalues[r.index as usize] = if always {
                            match i.opcode {
                                Opcode::Bprep => Some(i.target(bundle.end)? as u64),
                                Opcode::BrCall => Some(bundle.end as u64),
                                _ => {
                                    before.values[Register::new(Bank::Scalar, i.ra)
                                        .physical(rrb)
                                        .index
                                        as usize]
                                }
                            }
                        } else {
                            None
                        }
                    }
                    _ => {}
                }
            }
        }
        if matches!(i.opcode, Opcode::LcSet | Opcode::LoopSet)
            || i.opcode == Opcode::MovRs && i.rd == 2
        {
            after.lc =
                before.values[Register::new(Bank::Scalar, i.ra).physical(rrb).index as usize];
        }
        if i.opcode == Opcode::LoopSet {
            if let Descriptor::Loop { epilogue } = i.descriptor {
                after.ec = Some(epilogue as u64);
            }
            for p in 8..16 {
                after.predicates[p] = if p == 8 { Truth::True } else { Truth::False };
            }
        }
        if i.opcode == Opcode::MovRs && i.rd == 3 {
            after.ec =
                before.values[Register::new(Bank::Scalar, i.ra).physical(rrb).index as usize];
        }
        for e in i.resources() {
            match e {
                ResourceEffect::Allocate(bank, k) => {
                    let tags = if bank == TagBank::Async {
                        &mut after.async_tags[..]
                    } else {
                        &mut after.dma_tags[..]
                    };
                    if tags[k as usize] {
                        return Err("tag reused before consuming wait".into());
                    }
                    tags[k as usize] = true;
                }
                ResourceEffect::Consume(bank, k) => {
                    let tags = if bank == TagBank::Async {
                        &mut after.async_tags[..]
                    } else {
                        &mut after.dma_tags[..]
                    };
                    if !tags[k as usize] {
                        return Err("wait on unallocated tag".into());
                    }
                    tags[k as usize] = false;
                }
                ResourceEffect::SsbAppend => {
                    after.ssb = after.ssb.checked_add(1).ok_or("SSB occupancy overflow")?;
                    if after.ssb > 16 {
                        return Err("SSB capacity exceeded".into());
                    }
                }
                ResourceEffect::SsbCommit if !pair_commit => {
                    if always {
                        after.ssb = 0;
                    }
                    after.commit = 16;
                }
                ResourceEffect::SsbAbort if !pair_commit => {
                    if always {
                        after.ssb = 0;
                    }
                }
                ResourceEffect::Cancel(_, _) => {
                    return Err(
                        "tag.cancel requires a verified suspended/completed-tag entry contract"
                            .into(),
                    );
                }
                _ => {}
            }
        }
    }
    for (r, group) in &writers {
        if matches!(r.bank, Bank::Scalar | Bank::Vector) {
            let guards: Vec<_> = group.iter().map(|(_, g, _)| *g).collect();
            let covered = guards
                .iter()
                .any(|g| before.predicates[*g as usize] == Truth::True)
                || guards
                    .iter()
                    .enumerate()
                    .any(|(n, a)| guards[n + 1..].iter().any(|b| before.covers(*a, *b)));
            let all_clean = group.iter().all(|(i, _, _)| {
                if r.bank == Bank::Scalar {
                    scalar_result(i, before, rrb, bundle.end).1
                } else if matches!(i.opcode, Opcode::Vld | Opcode::Vgather) {
                    true
                } else {
                    i.accesses().iter().all(|a| match a {
                        Access::Read(r) if r.bank == Bank::Vector => {
                            before.vclean[r.physical(rrb).index as usize]
                        }
                        Access::Read(r) if r.bank == Bank::Scalar => {
                            before.clean[r.physical(rrb).index as usize]
                        }
                        _ => true,
                    })
                }
            });
            if r.bank == Bank::Scalar {
                after.clean[r.index as usize] =
                    all_clean && (covered || before.clean[r.index as usize]);
                if group.len() > 1 {
                    after.values[r.index as usize] = None;
                }
            } else {
                after.vclean[r.index as usize] =
                    all_clean && (covered || before.vclean[r.index as usize]);
            }
        }
    }
    // Prove exclusion from actual compare definitions, never even/odd numbering alone.
    for i in &bundle.instructions {
        if let Descriptor::Compare(mode) = i.descriptor {
            let a = Register::new(Bank::Predicate, i.rd).physical(rrb).index;
            let b = Register::new(Bank::Predicate, i.rd + 1).physical(rrb).index;
            let g = Register::new(Bank::Predicate, i.guard).physical(rrb).index;
            let safe_pair_writers=bundle.instructions.iter().all(|other| {
                if !other.accesses().iter().any(|x|matches!(x,Access::Write(d) if d.register.bank==Bank::Predicate&&[a,b].contains(&d.register.physical(rrb).index))) {return true;}
                matches!(other.descriptor,Descriptor::Compare(other_mode) if (mode<2&&other_mode<2)||mode==other_mode)
                    && Register::new(Bank::Predicate,other.rd).physical(rrb).index==a
                    && Register::new(Bank::Predicate,other.rd+1).physical(rrb).index==b
            });
            if !safe_pair_writers {
                continue;
            }
            if mode < 3
                && (mode == 1
                    || before.predicates[g as usize] == Truth::True
                    || before.excludes(a, b))
            {
                after.exclusive.insert(pair(a, b));
            }
            let clean = before.clean
                [Register::new(Bank::Scalar, i.ra).physical(rrb).index as usize]
                && (i.opcode.spec().format == Format::Tbit
                    || before.clean
                        [Register::new(Bank::Scalar, i.rb).physical(rrb).index as usize]);
            if mode < 2 && before.predicates[g as usize] == Truth::True && clean {
                after.exhaustive.insert(pair(a, b));
            }
        }
    }
    for (p, _) in predicate_groups {
        if p == 0 {
            after.predicates[0] = Truth::True;
        }
    }
    Ok(after)
}
fn scalar_result(i: &Instruction, b: &State, rrb: u8, _end: usize) -> (Option<u64>, bool) {
    let a = b.values[Register::new(Bank::Scalar, i.ra).physical(rrb).index as usize];
    let c = b.values[Register::new(Bank::Scalar, i.rb).physical(rrb).index as usize];
    let clean = i.accesses().iter().all(|x| match x {
        Access::Read(r) if r.bank == Bank::Scalar => b.clean[r.physical(rrb).index as usize],
        Access::Read(r) if r.bank == Bank::Vector => b.vclean[r.physical(rrb).index as usize],
        _ => true,
    });
    let val = match i.opcode {
        Opcode::Movi => i.immediate().map(|v| v as u64),
        Opcode::Mov => a,
        Opcode::Addi => a.map(|v| v.wrapping_add_signed(i.immediate().unwrap())),
        Opcode::Add => a.zip(c).map(|(a, c)| a.wrapping_add(c)),
        Opcode::Sub => a.zip(c).map(|(a, c)| a.wrapping_sub(c)),
        Opcode::And => a.zip(c).map(|(a, c)| a & c),
        Opcode::Or => a.zip(c).map(|(a, c)| a | c),
        Opcode::Xor => a.zip(c).map(|(a, c)| a ^ c),
        Opcode::Bget => b.bvalues[i.ra as usize],
        Opcode::LcGet => b.lc,
        Opcode::MovSr => match i.ra {
            2 => b.lc,
            3 => b.ec,
            4 => Some(rrb as u64),
            8..=15 => b.bvalues[(i.ra - 8) as usize],
            _ => None,
        },
        _ => None,
    };
    let clean = match i.opcode {
        Opcode::LdS | Opcode::LdSa => false,
        Opcode::LdLsd
        | Opcode::LdLsw
        | Opcode::LdLsbU
        | Opcode::LdLsh
        | Opcode::LdLshU
        | Opcode::LdLswU
        | Opcode::LdLsb
        | Opcode::LdA
        | Opcode::LdgWait
        | Opcode::MboxRecv
        | Opcode::MovSr
        | Opcode::Bget
        | Opcode::LcGet => true,
        Opcode::ScLdw | Opcode::ScLdd => {
            b.clean[Register::new(Bank::Scalar, i.rd).physical(rrb).index as usize]
        }
        _ => clean,
    };
    (if clean { val } else { None }, clean)
}
