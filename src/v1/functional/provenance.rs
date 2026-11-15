//! Concrete speculative load identities carried by accepted dataflow.
use super::*;
use crate::v1::{Access, Descriptor};
use std::ops::Range;

pub(super) type Dependencies = BTreeSet<u128>;

#[derive(Clone)]
pub(super) struct Origin {
    pub pc: usize,
    pub slot: u8,
    pub destination: u8,
    pub alias: bool,
    pub range: Option<Range<usize>>,
    pub checks: BTreeSet<usize>,
    pub checked: bool,
    pub bounds: BTreeSet<usize>,
}

#[derive(Clone, Default)]
pub(super) struct Provenance {
    sequence: u128,
    pub origins: BTreeMap<u128, Origin>,
    pub registers: BTreeMap<Register, Dependencies>,
    pub act: BTreeMap<u8, u128>,
}

impl Provenance {
    pub fn get(&self, r: Register) -> Dependencies {
        self.registers.get(&r).cloned().unwrap_or_default()
    }

    pub fn clear(&mut self, r: Register) {
        self.registers.remove(&r);
        if r.bank == Bank::Scalar
            && let Some(id) = self.act.remove(&r.index)
        {
            self.origins.get_mut(&id).unwrap().checked = false;
        }
    }

    pub fn clear_act(&mut self) {
        for id in std::mem::take(&mut self.act).values() {
            self.origins.get_mut(id).unwrap().checked = false;
        }
    }

    pub fn retire(&mut self, memory: &memory::ContextMemory, requests: &fabric::Async) {
        let live: Dependencies = self
            .registers
            .values()
            .chain(memory.stores.iter().flatten().map(|s| &s.dependencies))
            .chain(
                memory
                    .commit
                    .iter()
                    .flat_map(|(_, stores)| stores.iter().map(|s| &s.dependencies)),
            )
            .chain(
                requests
                    .requests
                    .values()
                    .flat_map(|r| r.dependencies.values()),
            )
            .flatten()
            .copied()
            .chain(self.act.values().copied())
            .collect();
        self.origins.retain(|id, _| live.contains(id));
    }

    pub fn invalidate(&mut self, range: Range<usize>) {
        for origin in self.origins.values_mut() {
            if origin.alias
                && origin
                    .range
                    .as_ref()
                    .is_some_and(|r| r.start < range.end && range.start < r.end)
            {
                origin.checked = false;
            }
        }
    }

    pub fn issue_load(&mut self, origin: Origin) -> u128 {
        self.sequence = self
            .sequence
            .checked_add(1)
            .expect("modeled origin generations fit the cycle lifetime");
        self.origins.insert(self.sequence, origin);
        self.sequence
    }

    pub fn observe_bounds(&mut self, e: &Issue<'_>) {
        let c = e.context;
        for origin in self.origins.values_mut() {
            let Some(range) = &origin.range else { continue };
            for (p, pred) in c.predicates.iter().enumerate() {
                if !c.registers.predicate[p]
                    || c.ready(Register::new(Bank::Predicate, p as u8)).is_err()
                {
                    continue;
                }
                for cmp in pred.condition.iter().chain(&pred.requirements[1]) {
                    let Some((index, limit, inclusive, signed)) = cmp.upper_bound() else {
                        continue;
                    };
                    let index = index as usize;
                    let limit = limit as usize;
                    let bits = &c.registers.scalar;
                    let poison = &c.registers.scalar_poison;
                    if poison[index]
                        || poison[limit]
                        || [index, limit]
                            .into_iter()
                            .any(|r| c.ready(Register::new(Bank::Scalar, r as u8)).is_err())
                    {
                        continue;
                    }
                    let less = if signed {
                        (bits[index] as i64) < (bits[limit] as i64)
                    } else {
                        bits[index] < bits[limit]
                    };
                    if (less || inclusive && bits[index] == bits[limit])
                        && e.machine.objects.iter().any(|o| {
                            o.range.context.core == e.id.core
                                && o.owner.holder() == Some(e.id)
                                && o.range.base <= range.start as u64
                                && range.end as u64 <= o.range.base + o.range.bytes
                        })
                    {
                        // This records the executed comparison and captured
                        // valid footprint together. Whether that comparison
                        // proved bounds for this origin is checked separately
                        // by the matched return contract.
                        origin.bounds.insert(cmp.pc);
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Comparison {
    pub opcode: Opcode,
    pub left: u8,
    pub right: u8,
    pub positive: bool,
    pub pc: usize,
}
impl Comparison {
    fn upper_bound(self) -> Option<(u8, u8, bool, bool)> {
        use Opcode::*;
        let signed = matches!(self.opcode, CmpLt | CmpLe | CmpGt | CmpGe);
        let (reversed, inclusive) = match (self.opcode, self.positive) {
            (CmpLt | CmpLtu, true) | (CmpGe | CmpGeu, false) => (false, false),
            (CmpLe | CmpLeu, true) | (CmpGt | CmpGtu, false) => (false, true),
            (CmpGt | CmpGtu, true) | (CmpLe | CmpLeu, false) => (true, false),
            (CmpGe | CmpGeu, true) | (CmpLt | CmpLtu, false) => (true, true),
            _ => return None,
        };
        let (a, b) = if reversed {
            (self.right, self.left)
        } else {
            (self.left, self.right)
        };
        Some((a, b, inclusive, signed))
    }
}

#[derive(Clone, Default)]
pub(super) struct Predicate {
    pub condition: Option<Comparison>,
    pub requirements: [Vec<Comparison>; 2],
    pub complement: Option<u8>,
}
impl Predicate {
    fn facts(&self, truth: bool) -> Vec<Comparison> {
        let mut facts = self.requirements[usize::from(truth)].clone();
        if let Some(mut c) = self.condition
            && (truth || self.complement.is_some())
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

    pub(super) fn logic(a: &Self, at: bool, b: &Self, bt: bool, and: bool) -> Self {
        let result = if and { at && bt } else { at || bt };
        let mut requirements = [Vec::new(), Vec::new()];
        let facts = &mut requirements[usize::from(result)];
        facts.extend(a.facts(at));
        for fact in b.facts(bt) {
            if !facts.contains(&fact) {
                facts.push(fact);
            }
        }
        facts.truncate(16);
        Self {
            requirements,
            ..Self::default()
        }
    }
}

pub(super) fn predicate_logic(i: &Instruction, c: &Context, out: &mut Changes) {
    let ra = c.physical(Bank::Predicate, i.ra).index as usize;
    let rb = c.physical(Bank::Predicate, i.rb).index as usize;
    let dst = c.physical(Bank::Predicate, i.rd).index;
    let a = &c.predicates[ra];
    let pred = if i.opcode == Opcode::Pnot {
        Predicate {
            requirements: [a.facts(true), a.facts(false)],
            ..Predicate::default()
        }
    } else {
        Predicate::logic(
            a,
            c.registers.predicate[ra],
            &c.predicates[rb],
            c.registers.predicate[rb],
            i.opcode == Opcode::Pand,
        )
    };
    out.predicates.push((dst, pred));
}

pub(super) fn source(e: &Issue<'_>, i: &Instruction, active: bool, dest: Register) -> Dependencies {
    let c = e.context;
    let dependencies = |r| c.provenance.get(r);
    let guard = c.physical(Bank::Predicate, i.guard);
    let guard_deps = dependencies(guard);
    if !active || matches!(i.opcode, Opcode::Movi | Opcode::Bprep | Opcode::BrCall) {
        return guard_deps;
    }
    let scalar = |n| c.physical(Bank::Scalar, n);
    use Opcode::*;
    let target = match i.opcode {
        Bget => Some(Register::new(Bank::Branch, i.ra)),
        LcGet => Some(Register::new(Bank::Lc, 0)),
        MovSr => match i.ra {
            2 => Some(Register::new(Bank::Lc, 0)),
            3 => Some(Register::new(Bank::Ec, 0)),
            8..=15 => Some(Register::new(Bank::Branch, i.ra - 8)),
            _ => return guard_deps,
        },
        BrCloop | BrCtop => Some(dest),
        LoopSet if dest.bank != Bank::Lc => return guard_deps,
        Sel => {
            let Descriptor::Predicate(p) = i.descriptor else {
                unreachable!()
            };
            let pred = c.physical(Bank::Predicate, p);
            let mut deps = dependencies(scalar(if c.registers.predicate[pred.index as usize] {
                i.ra
            } else {
                i.rb
            }));
            deps.extend(dependencies(pred));
            deps.extend(guard_deps);
            return deps;
        }
        _ => None,
    };
    if let Some(r) = target {
        return dependencies(r).into_iter().chain(guard_deps).collect();
    }
    let mut deps = guard_deps;
    for access in i.accesses() {
        if let Access::Read(r) = access {
            let r = r.physical(c.registers.rrb);
            deps.extend(dependencies(r));
        }
    }
    deps
}

pub(super) fn observe(
    i: &Instruction,
    e: &Issue<'_>,
    out: &mut Changes,
    active: bool,
    first_write: usize,
    first_request: usize,
) {
    if active && matches!(i.opcode, Opcode::Pand | Opcode::Por | Opcode::Pnot) {
        predicate_logic(i, e.context, out);
    }
    for w in &out.writes[first_write..] {
        let r = w.destination;
        // Memory evaluation records precise data dependencies because reload,
        // ACT retention, post-updates and byte forwarding have different reads.
        out.dependencies
            .entry(r)
            .or_insert_with(|| source(e, i, active, r));
    }
    if out.fabric.len() > first_request
        && let Some(last) = out.fabric.last_mut()
        && let fabric::Effect::Request(r) = last
        && r.state.issue_pc == e.bundle.pc
        && r.state.issued == e.machine.cycle
        && r.state.opcode == i.opcode
        && active
    {
        r.dependencies = i
            .accesses()
            .into_iter()
            .filter_map(|a| match a {
                Access::Read(r) if r.bank == Bank::Scalar => {
                    let deps = e
                        .context
                        .provenance
                        .get(r.physical(e.context.registers.rrb));
                    (!deps.is_empty()).then_some((r.index, deps))
                }
                _ => None,
            })
            .collect();
    }
}

pub(super) fn apply(c: &mut Context, out: &mut Changes) {
    let p = &mut c.provenance;
    for w in &out.writes {
        let r = w.destination;
        let deps = out.dependencies.remove(&r).unwrap_or_default();
        if r.bank != Bank::Scalar || !out.memory.preserve.contains(&r.index) {
            p.clear(r);
        }
        if deps.is_empty() {
            p.registers.remove(&r);
        } else {
            p.registers.insert(r, deps);
        }
    }
    for (destination, origin) in out.speculation.drain(..) {
        let alias = origin.alias && origin.range.is_some();
        let id = p.issue_load(origin);
        p.registers.entry(destination).or_default().insert(id);
        if alias
            && out
                .memory
                .actions
                .iter()
                .any(|a| matches!(a, memory::Action::Record(r, _) if *r == destination.index))
        {
            p.act.insert(destination.index, id);
        }
    }
    for (ids, pc) in out.checks.drain(..) {
        for id in ids {
            if let Some(origin) = p.origins.get_mut(&id) {
                origin.checked = true;
                origin.checks.insert(pc);
            }
        }
    }
}
