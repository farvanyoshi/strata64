use super::*;
use crate::v1::{Descriptor, execution::ActState, profile::MachineProfile};
use std::{collections::VecDeque, ops::Range};

#[derive(Clone)]
pub(super) struct Store {
    base: usize,
    pub(super) bytes: Vec<u8>,
    pub(super) dependencies: provenance::Dependencies,
}
impl Store {
    pub(super) fn new(base: usize, bytes: Vec<u8>) -> Self {
        Self {
            base,
            bytes,
            dependencies: BTreeSet::new(),
        }
    }
    pub(super) fn range(&self) -> Range<usize> {
        self.base..self.base + self.bytes.len()
    }
    pub(super) fn snapshot(&self, core: u8) -> MemoryBytes {
        MemoryBytes {
            space: AddressSpace::Local(core),
            base: self.base as u64,
            bytes: self.bytes.clone(),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct ContextMemory {
    pub act: VecDeque<ActState>,
    generation: u128,
    pub stores: Option<Vec<Store>>,
    pub commit: Option<(u128, Vec<Store>)>,
}
impl ContextMemory {
    pub(super) fn quiet(&self) -> bool {
        self.stores.is_none() && self.commit.is_none()
    }

    pub(super) fn invalidate_range(&mut self, store: &Store) {
        for entry in &mut self.act {
            if overlaps(
                &store.range(),
                &(entry.base as usize..entry.base as usize + usize::from(entry.width)),
            ) {
                entry.valid = false;
            }
        }
    }

    pub(super) fn accept(
        &mut self,
        cycle: u128,
        profile: &MachineProfile,
        id: ContextId,
        writes: &[PendingResult],
        effects: Effects,
        stores: &mut Vec<(u128, ContextId, Store)>,
    ) {
        self.act.retain(|a| {
            effects.preserve.contains(&a.scalar)
                || !writes
                    .iter()
                    .any(|w| w.destination.bank == Bank::Scalar && w.destination.index == a.scalar)
        });
        for effect in effects.actions {
            match effect {
                Action::Ordinary(store) => stores.push((cycle + 1, id, store)),
                Action::Buffered(store) => self.stores.get_or_insert_with(Vec::new).push(store),
                Action::Abort => self.stores = None,
                Action::Commit => {
                    self.commit = Some((
                        cycle + u128::from(profile.commit_cycles),
                        self.stores.take().unwrap_or_default(),
                    ));
                }
                Action::Record(scalar, base) => {
                    self.generation += 1;
                    if profile.act_entries != 0 {
                        if self.act.len() == usize::from(profile.act_entries) {
                            self.act.pop_front();
                        }
                        self.act.push_back(ActState {
                            scalar,
                            generation: self.generation,
                            base,
                            width: 8,
                            valid: true,
                        });
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Effects {
    pub actions: Vec<Action>,
    pub preserve: BTreeSet<u8>,
}

pub(super) enum Action {
    Ordinary(Store),
    Buffered(Store),
    Record(u8, u64),
    Commit,
    Abort,
}

pub(super) fn supports(i: &Instruction) -> bool {
    use Opcode::*;
    matches!(
        i.opcode,
        LdLsd
            | LdLsw
            | LdLswU
            | LdLsh
            | LdLshU
            | LdLsb
            | LdLsbU
            | StLsd
            | StLsw
            | StLsh
            | StLsb
            | LdS
            | LdA
            | LdSa
            | LdC
            | StS
            | Scommit
            | Sabort
            | Vld
            | Vst
            | Vgather
    )
}

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>, out: &mut Changes) -> Issued<()> {
    use Opcode::*;
    let c = e.context;
    if c.memory.commit.is_some() {
        return Err(Problem::new(
            Cause::Resource,
            "memory operation during store commit",
        ));
    }
    if matches!(i.opcode, Scommit | Sabort) {
        if !out.memory.actions.is_empty() {
            return Err(Problem::new(
                Cause::Resource,
                "multiple active store epoch controls",
            ));
        }
        out.memory.actions.push(if i.opcode == Scommit {
            for store in c.memory.stores.iter().flatten() {
                let range = store.range();
                let lease = Lease {
                    space: AddressSpace::Local(e.id.core),
                    base: range.start as u64,
                    bytes: range.len() as u64,
                    write: true,
                };
                ownership::permit(e.machine, e.id, &lease, false, false)?;
                // Overlapping entries in the same commit publish in store order.
                out.memory_claims.push(lease);
            }
            Action::Commit
        } else {
            Action::Abort
        });
        return Ok(());
    }
    let base = control::clean(c.word(i.ra)?)?;
    if i.opcode == Vgather {
        let (offsets, poison) = c.vector(i.rb)?;
        if poison {
            return Err(Problem::new(Cause::Poison, "gather offsets are poisoned"));
        }
        let mut words = [0u64; 4];
        let dest = c.physical(Bank::Vector, i.rd);
        let mut deps = provenance::source(e, i, true, dest);
        for lane in 0..8 {
            let shift = 32 * (lane % 2);
            let offset = (offsets[lane / 2] >> shift) as u32;
            let range = address(base, i64::from(offset), 4, e)?;
            footprint(&range, false, e, out)?;
            let (bytes, forwarded) = load(e, range);
            deps.extend(forwarded);
            let bits = u32::from_le_bytes(bytes.try_into().unwrap());
            words[lane / 2] |= u64::from(bits) << shift;
        }
        out.dependencies.insert(dest, deps);
        return out.write(c, dest, words, false, e.visible(i));
    }
    let Descriptor::Memory(addressing) = i.descriptor else {
        unreachable!()
    };
    let width = usize::from(i.opcode.spec().width);
    let store = matches!(i.opcode, StLsd | StLsw | StLsh | StLsb | StS | Vst);
    // Capture every store operand before inspecting the address.
    let data = if !store {
        None
    } else if i.opcode == Vst {
        let (words, poison) = c.vector(i.rd)?;
        if poison {
            return Err(Problem::new(Cause::Poison, "vector store data is poisoned"));
        }
        Some(words.into_iter().flat_map(u64::to_le_bytes).collect())
    } else {
        let bits = control::clean(c.word(i.rd)?)?;
        Some(bits.to_le_bytes()[..width].to_vec())
    };
    let destination = c.physical(Bank::Scalar, i.rd);
    let record = |out: &mut Changes, range| {
        if destination.index != 0 && matches!(i.opcode, LdS | LdA | LdSa | LdC) {
            out.speculation.push((
                destination,
                provenance::Origin {
                    pc: e.bundle.pc,
                    slot: e
                        .bundle
                        .instructions
                        .iter()
                        .position(|inst| inst.syllable == i.syllable)
                        .unwrap() as u8,
                    destination: destination.index,
                    alias: i.opcode != LdS,
                    range,
                    checked: i.opcode == LdC,
                    checks: if i.opcode == LdC {
                        BTreeSet::from([e.bundle.pc])
                    } else {
                        BTreeSet::new()
                    },
                    bounds: BTreeSet::new(),
                },
            ));
        }
    };
    let range = match address(base, addressing.offset, width, e) {
        Ok(range) => range,
        Err(problem) if matches!(i.opcode, LdS | LdSa) && problem.cause == Cause::Data => {
            record(out, None);
            return out.scalar(
                c,
                i.rd,
                Word {
                    bits: 0,
                    poison: true,
                },
                e.visible(i),
            );
        }
        Err(problem) => return Err(problem),
    };
    footprint(&range, store, e, out)?;
    if let Some(increment) = addressing.post {
        let reg = c.physical(Bank::Scalar, i.ra);
        out.dependencies.insert(
            reg,
            c.provenance
                .get(reg)
                .into_iter()
                .chain(c.provenance.get(c.physical(Bank::Predicate, i.guard)))
                .collect(),
        );
        out.scalar(
            c,
            i.ra,
            Word {
                bits: base.wrapping_add_signed(increment),
                poison: false,
            },
            e.machine.cycle + 1,
        )?;
    }
    if let Some(bytes) = data {
        let mut store = Store::new(range.start, bytes);
        if i.opcode == StS {
            store.dependencies = c.provenance.get(destination);
            if out
                .memory
                .actions
                .iter()
                .any(|a| matches!(a, Action::Ordinary(_)))
            {
                return Err(Problem::new(
                    Cause::Resource,
                    "ordinary store alongside speculative append",
                ));
            }
            let count = c.memory.stores.as_ref().map_or(0, Vec::len)
                + out
                    .memory
                    .actions
                    .iter()
                    .filter(|a| matches!(a, Action::Buffered(_)))
                    .count();
            if count >= usize::from(e.machine.installed.approval().profile().ssb_entries) {
                return Err(Problem::new(
                    Cause::Resource,
                    "speculative store buffer full",
                ));
            }
            out.buffered_writes.push(store.clone());
            out.memory.actions.push(Action::Buffered(store));
        } else {
            if c.memory.stores.is_some() || !out.buffered_writes.is_empty() {
                return Err(Problem::new(
                    Cause::Resource,
                    "ordinary store in speculative epoch",
                ));
            }
            out.memory.actions.push(Action::Ordinary(store));
        }
        return Ok(());
    }
    if i.opcode == Vld {
        let (bytes, forwarded) = load(e, range);
        let dest = c.physical(Bank::Vector, i.rd);
        let deps = provenance::source(e, i, true, dest)
            .into_iter()
            .chain(forwarded)
            .collect();
        out.dependencies.insert(dest, deps);
        let words = std::array::from_fn(|n| {
            u64::from_le_bytes(bytes[8 * n..8 * n + 8].try_into().unwrap())
        });
        return out.write(
            c,
            c.physical(Bank::Vector, i.rd),
            words,
            false,
            e.visible(i),
        );
    }
    let rd = c.physical(Bank::Scalar, i.rd).index;
    let at = range.start as u64;
    if i.opcode == LdC
        && c.memory
            .act
            .iter()
            .any(|a| a.scalar == rd && a.valid && a.base == at && usize::from(a.width) == width)
    {
        out.memory.preserve.insert(rd);
        let mut deps = c.provenance.get(destination);
        if let Some(&id) = c.provenance.act.get(&rd) {
            out.checks.push((BTreeSet::from([id]), e.bundle.pc));
        }
        deps.extend(c.provenance.get(c.physical(Bank::Predicate, i.guard)));
        out.dependencies.insert(destination, deps);
        return out.scalar(c, i.rd, c.word(i.rd)?, e.visible(i));
    }
    record(out, Some(range.clone()));
    let (value, forwarded) = load(e, range);
    let deps = c
        .provenance
        .get(c.physical(Bank::Scalar, i.ra))
        .into_iter()
        .chain(c.provenance.get(c.physical(Bank::Predicate, i.guard)))
        .chain(forwarded)
        .collect();
    out.dependencies.insert(destination, deps);
    let mut bytes = [0; 8];
    bytes[..width].copy_from_slice(&value);
    let raw = u64::from_le_bytes(bytes);
    let bits = match i.opcode {
        LdLsb => (raw as i8) as i64 as u64,
        LdLsh => (raw as i16) as i64 as u64,
        LdLsw => (raw as i32) as i64 as u64,
        _ => raw,
    };
    out.scalar(
        c,
        i.rd,
        Word {
            bits,
            poison: false,
        },
        e.visible(i),
    )?;
    if rd != 0 && matches!(i.opcode, LdA | LdSa | LdC) {
        out.memory.actions.push(Action::Record(rd, at));
    }
    Ok(())
}

fn address(base: u64, offset: i64, width: usize, e: &Issue<'_>) -> Issued<Range<usize>> {
    let start = i128::from(base) + i128::from(offset);
    if start < 0 || start + width as i128 > e.core.local.len() as i128 || start % width as i128 != 0
    {
        return Err(Problem::at(
            Cause::Data,
            start as u64,
            "local address out of range or misaligned",
        ));
    }
    Ok(start as usize..start as usize + width)
}

fn footprint(range: &Range<usize>, write: bool, e: &Issue<'_>, out: &mut Changes) -> Issued<()> {
    let lease = Lease {
        space: AddressSpace::Local(e.id.core),
        base: range.start as u64,
        bytes: range.len() as u64,
        write,
    };
    ownership::permit(e.machine, e.id, &lease, false, false)?;
    out.claim_memory(&lease)
}

fn load(e: &Issue<'_>, range: Range<usize>) -> (Vec<u8>, provenance::Dependencies) {
    let mut bytes = e.core.local[range.clone()].to_vec();
    let mut dependencies = BTreeSet::new();
    if let Some(stores) = &e.context.memory.stores {
        let mut covered = 0u32;
        for store in stores.iter().rev() {
            let start = range.start.max(store.base);
            let end = range.end.min(store.range().end);
            for address in start..end {
                let n = address - range.start;
                let bit = 1 << n;
                if covered & bit == 0 {
                    bytes[n] = store.bytes[address - store.base];
                    dependencies.extend(&store.dependencies);
                    covered |= bit;
                }
            }
        }
    }
    (bytes, dependencies)
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}
