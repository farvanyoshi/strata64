//! Issue-bound provenance for concrete recovery snapshots. Writeback carries
//! the physical destination, so rotation never redirects an origin.
use super::*;
use crate::v1::{Access, verify::model::Condition};
use std::collections::BTreeSet;

pub(super) type Sources = BTreeSet<u128>;

#[derive(Clone)]
pub(super) struct Load {
    pub pc: usize,
    pub slot: u8,
    pub destination: u8,
    pub range: Option<Range<usize>>,
    pub alias: bool,
    pub checked: bool,
    pub checks: BTreeSet<usize>,
    pub bounds: BTreeSet<usize>,
}

#[derive(Clone, Default)]
pub(super) struct Ledger {
    next: u128,
    pub loads: BTreeMap<u128, Load>,
    pub values: BTreeMap<Register, Sources>,
    pub act: BTreeMap<u8, u128>,
}

impl Ledger {
    pub fn dependencies(&self, register: Register) -> Sources {
        self.values.get(&register).cloned().unwrap_or_default()
    }

    pub fn assign(&mut self, register: Register, sources: Sources) {
        if sources.is_empty() {
            self.values.remove(&register);
        } else {
            self.values.insert(register, sources);
        }
    }

    pub fn forget_act(&mut self, register: u8) {
        if let Some(id) = self.act.remove(&register) {
            self.loads.get_mut(&id).unwrap().checked = false;
        }
    }

    pub fn load(&mut self, origin: Load) -> u128 {
        // At most two loads are issued per cycle, and the modeled lifetime
        // cannot approach the counter limit.
        self.next += 1;
        let target = Register::new(Bank::Scalar, origin.destination);
        self.values.entry(target).or_default().insert(self.next);
        self.loads.insert(self.next, origin);
        self.next
    }

    pub fn invalidate(&mut self, bytes: &Range<usize>) {
        for load in self.loads.values_mut() {
            if load.alias
                && load
                    .range
                    .as_ref()
                    .is_some_and(|r| memory::overlaps(r, bytes))
            {
                load.checked = false;
            }
        }
    }

    pub fn retire(&mut self, stores: impl Iterator<Item = Sources>, port: &fabric::Port) {
        let live: Sources = self
            .values
            .values()
            .flatten()
            .copied()
            .chain(self.act.values().copied())
            .chain(stores.flatten())
            .chain(
                port.requests
                    .values()
                    .flat_map(|r| r.sources.values().flatten().copied()),
            )
            .collect();
        self.loads.retain(|name, _| live.contains(name));
    }

    pub fn accept(
        &mut self,
        packet: &mut IssuePacket,
        act: &std::collections::VecDeque<crate::v1::execution::ActState>,
    ) {
        for write in &packet.writes {
            let target = write.destination;
            if target.bank == Bank::Scalar && !packet.retained_act.contains(&target.index) {
                self.forget_act(target.index);
            }
            self.assign(target, packet.sources.remove(&target).unwrap_or_default());
        }
        for load in packet.loads.drain(..) {
            let register = load.destination;
            let record_act = load.alias && load.range.is_some();
            let generation = self.load(load);
            if record_act && act.iter().any(|record| record.scalar == register) {
                self.act.insert(register, generation);
            }
        }
        self.act.retain(|r, id| {
            if act.iter().any(|entry| entry.scalar == *r) {
                true
            } else {
                self.loads.get_mut(id).unwrap().checked = false;
                false
            }
        });
        for (id, pc) in packet.checks.drain(..) {
            let load = self.loads.get_mut(&id).unwrap();
            if !load.alias || self.act.values().any(|&name| name == id) {
                load.checked = true;
                load.checks.insert(pc);
            }
        }
        for (id, pc) in packet.bounds.drain(..) {
            self.loads.get_mut(&id).unwrap().bounds.insert(pc);
        }
    }
}

pub(super) fn deps(e: &Issue<'_>, bank: Bank, n: u8) -> Sources {
    e.context
        .memory
        .ledger
        .dependencies(e.context.mapped(bank, n))
}

pub(super) fn inputs(e: &Issue<'_>, i: &Instruction, target: Register, active: bool) -> Sources {
    use Opcode::*;
    let mut sources = deps(e, Bank::Predicate, i.guard);
    if !active || matches!(i.opcode, Movi | Bprep | BrCall) {
        return sources;
    }
    if i.opcode == Sel {
        let Descriptor::Predicate(p) = i.descriptor else {
            unreachable!()
        };
        let selected =
            if e.context.regs.predicate[e.context.mapped(Bank::Predicate, p).index as usize] {
                i.ra
            } else {
                i.rb
            };
        sources.extend(deps(e, Bank::Predicate, p));
        sources.extend(deps(e, Bank::Scalar, selected));
    } else if matches!(i.opcode, BrCloop | BrCtop) {
        if matches!(target.bank, Bank::Lc | Bank::Ec) {
            sources.extend(e.context.memory.ledger.dependencies(target));
        }
    } else if matches!(i.descriptor, Descriptor::Compare(2 | 3)) {
        sources.extend(deps(e, Bank::Scalar, i.ra));
        if i.opcode != Tbit {
            sources.extend(deps(e, Bank::Scalar, i.rb));
        }
    } else if i.opcode != LoopSet || target.bank == Bank::Lc {
        for access in i.accesses() {
            if let Access::Read(r) = access {
                sources.extend(deps(e, r.bank, r.index));
            }
        }
    }
    sources
}

pub(super) fn predicate_facts(c: &Context, index: usize) -> Vec<Condition> {
    let truth = c.regs.predicate[index];
    let mut facts = c.requirements[index][usize::from(truth)].clone();
    if let Some(mut condition) = c.conditions[index]
        && !c.regs.scalar_poison[condition.left as usize]
        && !c.regs.scalar_poison[condition.right as usize]
    {
        condition.positive ^= !truth;
        if !facts.contains(&condition) {
            facts.push(condition);
        }
    }
    facts
}

pub(super) fn observe(e: &Issue<'_>, out: &mut IssuePacket) {
    let c = e.context;
    for (p, &truth) in c.regs.predicate.iter().enumerate() {
        if !truth || e.ready(Register::new(Bank::Predicate, p as u8)).is_err() {
            continue;
        }
        for condition in predicate_facts(c, p) {
            use Opcode::*;
            let (index, limit, inclusive) = match (condition.opcode, condition.positive) {
                (CmpLt | CmpLtu, true) | (CmpGe | CmpGeu, false) => {
                    (condition.left, condition.right, false)
                }
                (CmpLe | CmpLeu, true) | (CmpGt | CmpGtu, false) => {
                    (condition.left, condition.right, true)
                }
                (CmpGt | CmpGtu, true) | (CmpLe | CmpLeu, false) => {
                    (condition.right, condition.left, false)
                }
                (CmpGe | CmpGeu, true) | (CmpLt | CmpLtu, false) => {
                    (condition.right, condition.left, true)
                }
                _ => continue,
            };
            if [index, limit].iter().any(|&n| {
                c.regs.scalar_poison[n as usize] || e.ready(Register::new(Bank::Scalar, n)).is_err()
            }) {
                continue;
            }
            let index = c.regs.scalar[index as usize];
            let limit = c.regs.scalar[limit as usize];
            let less = if matches!(condition.opcode, CmpLt | CmpLe | CmpGt | CmpGe) {
                (index as i64) < (limit as i64)
            } else {
                index < limit
            };
            if less || inclusive && index == limit {
                for (&id, load) in &c.memory.ledger.loads {
                    if load.range.as_ref().is_some_and(|r| {
                        e.state.objects.iter().any(|object| {
                            object.range.context.core == e.id.core
                                && object.holder == Some(e.id)
                                && object.range.base <= r.start as u64
                                && r.end as u64 <= object.range.base + object.range.bytes
                        })
                    }) {
                        // The verifier checks the relationship between this
                        // witnessed comparison and the original load footprint.
                        out.bounds.push((id, condition.pc));
                    }
                }
            }
        }
    }
}
