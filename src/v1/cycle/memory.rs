use super::*;
use crate::v1::execution::ActState;
use std::collections::VecDeque;

#[derive(Clone)]
pub(super) struct LocalStore {
    pub address: usize,
    pub bytes: Vec<u8>,
    pub sources: provenance::Sources,
}

impl LocalStore {
    pub fn range(&self) -> Range<usize> {
        self.address..self.address + self.bytes.len()
    }

    pub fn capture(&self, core: u8) -> MemoryBytes {
        MemoryBytes {
            space: AddressSpace::Local(core),
            base: self.address as u64,
            bytes: self.bytes.clone(),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct LocalState {
    pub act: VecDeque<ActState>,
    generation: u128,
    pub ledger: provenance::Ledger,
    pub buffered: Option<Vec<LocalStore>>,
    pub commit: Option<(u128, Vec<LocalStore>)>,
}

impl LocalState {
    pub fn quiet(&self) -> bool {
        self.buffered.is_none() && self.commit.is_none()
    }

    pub fn invalidate(&mut self, range: &Range<usize>) {
        self.ledger.invalidate(range);
        for entry in &mut self.act {
            let address = entry.base as usize;
            if overlaps(range, &(address..address + usize::from(entry.width))) {
                entry.valid = false;
            }
        }
    }

    pub fn accept(&mut self, packet: &mut IssuePacket, capacity: u8) {
        self.act.retain(|a| {
            packet.retained_act.contains(&a.scalar)
                || !packet
                    .writes
                    .iter()
                    .any(|w| w.destination.bank == Bank::Scalar && w.destination.index == a.scalar)
        });
        for (scalar, base) in packet.record_act.drain(..) {
            self.generation += 1;
            if capacity > 0 {
                if self.act.len() >= usize::from(capacity) {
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
        self.ledger.accept(packet, &self.act);
    }

    pub fn forget_act(&mut self, scalar: u8) {
        self.act.retain(|a| a.scalar != scalar);
        self.ledger.forget_act(scalar);
    }

    pub fn clear_act(&mut self) {
        while let Some(entry) = self.act.pop_front() {
            self.ledger.forget_act(entry.scalar);
        }
    }

    pub fn retire(&mut self, port: &fabric::Port) {
        let stores = self
            .buffered
            .iter()
            .flatten()
            .chain(self.commit.iter().flat_map(|(_, stores)| stores))
            .map(|store| store.sources.clone());
        self.ledger.retire(stores, port);
    }
}

pub(super) fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

pub(super) fn supports(i: &Instruction) -> bool {
    use Opcode::*;
    matches!(
        i.opcode,
        LdLsb
            | LdLsbU
            | LdLsh
            | LdLshU
            | LdLsw
            | LdLswU
            | LdLsd
            | StLsb
            | StLsh
            | StLsw
            | StLsd
            | LdS
            | LdA
            | LdSa
            | LdC
            | StS
            | Vld
            | Vst
            | Vgather
            | Scommit
            | Sabort
    )
}

pub(super) fn evaluate(
    i: &Instruction,
    e: &Issue<'_>,
    packet: &mut IssuePacket,
) -> IssueResult<()> {
    use Opcode::*;
    let m = &e.context.memory;
    if m.commit.is_some() || packet.store_control.is_some() {
        return Err(Fault::new(
            Cause::Resource,
            "local operation conflicts with store commit or abort",
        )
        .into());
    }
    if matches!(i.opcode, Scommit | Sabort) {
        if !packet.accesses.is_empty() {
            return Err(Fault::new(
                Cause::Resource,
                "store epoch control needs the only active memory slot",
            )
            .into());
        }
        if i.opcode == Scommit {
            for store in m.buffered.iter().flatten() {
                let range = store.range();
                authorize(
                    e,
                    &Lease {
                        space: AddressSpace::Local(e.id.core),
                        base: range.start as u64,
                        bytes: range.len() as u64,
                        write: true,
                    },
                )?;
                packet.accesses.push((range, true));
            }
        }
        packet.store_control = Some(i.opcode == Scommit);
        return Ok(());
    }
    let base = control::clean(e.scalar(i.ra)?)?;
    if i.opcode == Vgather {
        let (offsets, poisoned) = read_vector(e, i.rb)?;
        if poisoned {
            return Err(Fault::new(Cause::Poison, "gather index vector is poisoned").into());
        }
        let target = e.context.mapped(Bank::Vector, i.rd);
        let mut sources = provenance::inputs(e, i, target, true);
        let mut result = [0u64; 4];
        for lane in 0..8 {
            let shift = (lane % 2) * 32;
            let offset = (offsets[lane / 2] >> shift) as u32;
            let range = address(e, base, i64::from(offset), 4)?;
            claim(e, packet, &range, false)?;
            let data = read::<4>(e, range.start, &mut sources);
            result[lane / 2] |= u64::from(u32::from_le_bytes(data)) << shift;
        }
        packet.sources.insert(target, sources);
        return packet.write(e, target, result, false, i.latency().unwrap());
    }
    let Descriptor::Memory(maddr) = i.descriptor else {
        unreachable!()
    };
    let width = match i.opcode {
        LdLsb | LdLsbU | StLsb => 1,
        LdLsh | LdLshU | StLsh => 2,
        LdLsw | LdLswU | StLsw => 4,
        Vld | Vst => 32,
        _ => 8,
    };
    let store = match i.opcode {
        StLsb | StLsh | StLsw | StLsd | StS => {
            Some(control::clean(e.scalar(i.rd)?)?.to_le_bytes()[..width].to_vec())
        }
        Vst => {
            let (value, poison) = read_vector(e, i.rd)?;
            if poison {
                return Err(Fault::new(Cause::Poison, "vector store uses poisoned data").into());
            }
            Some(value.into_iter().flat_map(u64::to_le_bytes).collect())
        }
        _ => None,
    };
    let dest = e.context.mapped(Bank::Scalar, i.rd);
    let record_load = |packet: &mut IssuePacket, range| {
        if !dest.constant() && matches!(i.opcode, LdS | LdSa | LdA | LdC) {
            packet.loads.push(provenance::Load {
                pc: e.bundle.pc,
                slot: e
                    .bundle
                    .instructions
                    .iter()
                    .position(|op| op.syllable == i.syllable)
                    .unwrap() as u8,
                destination: dest.index,
                range,
                alias: i.opcode != LdS,
                checked: i.opcode == LdC,
                checks: (i.opcode == LdC)
                    .then_some(e.bundle.pc)
                    .into_iter()
                    .collect(),
                bounds: Default::default(),
            });
        }
    };
    let range = match address(e, base, maddr.offset, width) {
        Ok(r) => r,
        Err(f) if f.cause == Cause::Data && matches!(i.opcode, LdS | LdSa) => {
            record_load(packet, None);
            return packet.word(
                e,
                i.rd,
                Word {
                    bits: 0,
                    poison: true,
                },
                i.latency().unwrap(),
            );
        }
        Err(f) => return Err(f.into()),
    };
    claim(e, packet, &range, store.is_some())?;
    if let Some(increment) = maddr.post {
        packet.sources.insert(
            e.context.mapped(Bank::Scalar, i.ra),
            provenance::deps(e, Bank::Scalar, i.ra)
                .into_iter()
                .chain(provenance::deps(e, Bank::Predicate, i.guard))
                .collect(),
        );
        packet.word(
            e,
            i.ra,
            Word {
                bits: base.wrapping_add_signed(increment),
                poison: false,
            },
            1,
        )?;
    }
    if let Some(bytes) = store {
        let item = LocalStore {
            address: range.start,
            bytes,
            sources: if i.opcode == StS {
                provenance::deps(e, Bank::Scalar, i.rd)
            } else {
                Default::default()
            },
        };
        if i.opcode == StS {
            if !packet.stores.is_empty()
                || m.buffered.as_ref().map_or(0, Vec::len) + packet.append.len()
                    >= usize::from(e.state.profile().ssb_entries)
            {
                return Err(Fault::new(
                    Cause::Resource,
                    "speculative store conflicts or buffer is full",
                )
                .into());
            }
            packet.append.push(item);
        } else {
            if m.buffered.is_some() || !packet.append.is_empty() {
                return Err(
                    Fault::new(Cause::Resource, "ordinary store within speculative epoch").into(),
                );
            }
            packet.stores.push(item);
        }
        return Ok(());
    }
    let latency = i.latency().unwrap();
    if i.opcode == Vld {
        let target = e.context.mapped(Bank::Vector, i.rd);
        let mut sources = provenance::inputs(e, i, target, true);
        let value = std::array::from_fn(|lane| {
            u64::from_le_bytes(read::<8>(e, range.start + lane * 8, &mut sources))
        });
        packet.sources.insert(target, sources);
        return packet.write(e, target, value, false, latency);
    }
    let retained = i.opcode == LdC
        && m.act.iter().any(|r| {
            r.valid
                && r.scalar == dest.index
                && r.width as usize == width
                && r.base == range.start as u64
        });
    let bits = if retained {
        packet.retained_act.insert(dest.index);
        if let Some(&id) = m.ledger.act.get(&dest.index) {
            packet.checks.push((id, e.bundle.pc));
        }
        packet.sources.insert(
            dest,
            m.ledger
                .dependencies(dest)
                .into_iter()
                .chain(provenance::deps(e, Bank::Predicate, i.guard))
                .collect(),
        );
        e.scalar(i.rd)?.bits
    } else {
        record_load(packet, Some(range.clone()));
        let mut sources = provenance::deps(e, Bank::Scalar, i.ra);
        sources.extend(provenance::deps(e, Bank::Predicate, i.guard));
        if dest.index != 0 && matches!(i.opcode, LdA | LdSa | LdC) {
            if m.generation
                .checked_add(packet.record_act.len() as u128 + 1)
                .is_none()
            {
                return Err(Fault::new(Cause::Resource, "ACT generation exhausted").into());
            }
            packet.record_act.push((dest.index, range.start as u64));
        }
        let bits = match i.opcode {
            LdLsb => i8::from_le_bytes(read::<1>(e, range.start, &mut sources)) as i64 as u64,
            LdLsbU => u8::from_le_bytes(read::<1>(e, range.start, &mut sources)).into(),
            LdLsh => i16::from_le_bytes(read::<2>(e, range.start, &mut sources)) as i64 as u64,
            LdLshU => u16::from_le_bytes(read::<2>(e, range.start, &mut sources)).into(),
            LdLsw => i32::from_le_bytes(read::<4>(e, range.start, &mut sources)) as i64 as u64,
            LdLswU => u32::from_le_bytes(read::<4>(e, range.start, &mut sources)).into(),
            _ => u64::from_le_bytes(read::<8>(e, range.start, &mut sources)),
        };
        packet.sources.insert(dest, sources);
        bits
    };
    packet.word(
        e,
        i.rd,
        Word {
            bits,
            poison: retained && e.scalar(i.rd)?.poison,
        },
        latency,
    )
}

pub(super) fn read_vector(e: &Issue<'_>, logical: u8) -> IssueResult<([u64; 4], bool)> {
    let r = e.context.mapped(Bank::Vector, logical);
    e.ready(r)?;
    let n = usize::from(r.index);
    Ok((e.context.regs.vector[n], e.context.regs.vector_poison[n]))
}

fn address(
    e: &Issue<'_>,
    base: u64,
    offset: i64,
    width: usize,
) -> std::result::Result<Range<usize>, Fault> {
    let address = base.wrapping_add_signed(offset);
    let start = base
        .checked_add_signed(offset)
        .and_then(|a| usize::try_from(a).ok())
        .filter(|n| n.is_multiple_of(width))
        .ok_or_else(|| {
            Fault::at(
                Cause::Data,
                address,
                "invalid local byte address or alignment",
            )
        })?;
    let end = start
        .checked_add(width)
        .filter(|n| *n <= e.core.local.len())
        .ok_or_else(|| Fault::at(Cause::Data, address, "local access exceeds store capacity"))?;
    Ok(start..end)
}

fn claim(
    e: &Issue<'_>,
    packet: &mut IssuePacket,
    range: &Range<usize>,
    write: bool,
) -> IssueResult<()> {
    authorize(
        e,
        &Lease {
            space: AddressSpace::Local(e.id.core),
            base: range.start as u64,
            bytes: range.len() as u64,
            write,
        },
    )?;
    if packet
        .accesses
        .iter()
        .any(|(r, w)| (write || *w) && overlaps(range, r))
    {
        return Err(Fault::at(
            Cause::Data,
            range.start as u64,
            "same-bundle local access overlap",
        )
        .into());
    }
    packet.accesses.push((range.clone(), write));
    Ok(())
}

fn read<const N: usize>(e: &Issue<'_>, start: usize, sources: &mut provenance::Sources) -> [u8; N] {
    std::array::from_fn(|offset| {
        let address = start + offset;
        e.context
            .memory
            .buffered
            .iter()
            .flatten()
            .rev()
            .find_map(|s| {
                address
                    .checked_sub(s.address)
                    .and_then(|i| s.bytes.get(i))
                    .map(|&byte| {
                        sources.extend(s.sources.iter().copied());
                        byte
                    })
            })
            .unwrap_or(e.core.local[address])
    })
}

pub(super) fn lease_conflict(a: &Lease, b: &Lease) -> bool {
    a.space == b.space
        && a.bytes > 0
        && b.bytes > 0
        && (a.write || b.write)
        && a.base < b.base + b.bytes
        && b.base < a.base + a.bytes
}

pub(super) fn authorize(e: &Issue<'_>, access: &Lease) -> IssueResult<()> {
    if e.context.cache.as_ref().is_some_and(|c| {
        let data = c.data_range();
        data.start < access.base.saturating_add(access.bytes) && access.base < data.end
    }) {
        return Err(Fault::at(
            Cause::Resource,
            access.base,
            "raw local access overlaps configured cache data",
        )
        .into());
    }
    authorize_cache(e, access)
}

pub(super) fn authorize_cache(e: &Issue<'_>, access: &Lease) -> IssueResult<()> {
    local_permit(e, access, false)
}

pub(super) fn local_permit(e: &Issue<'_>, access: &Lease, remote: bool) -> IssueResult<()> {
    let AddressSpace::Local(core) = access.space else {
        return Ok(());
    };
    let local = &e.state.cores[core as usize];
    let Some(end) = access
        .base
        .checked_add(access.bytes)
        .filter(|&end| end <= local.local.len() as u64)
    else {
        return Err(Fault::at(
            Cause::Data,
            access.base,
            "local extent exceeds store capacity",
        )
        .into());
    };
    let range = access.base as usize..end as usize;
    if access.write && local.readonly.iter().any(|r| overlaps(&range, r)) {
        return Err(Fault::at(
            Cause::Data,
            access.base,
            "local store targets read-only image data",
        )
        .into());
    }
    if !e.state.objects.iter().any(|object| {
        let r = &object.range;
        object.space() == access.space
            && object.holder == Some(e.id)
            && (if remote {
                r.kind == RangeKind::Owned
            } else {
                (r.kind == RangeKind::Trap) == e.context.saved.is_some()
            })
            && r.base <= access.base
            && end <= r.base + r.bytes
    }) {
        return Err(Fault::at(
            Cause::Resource,
            access.base,
            "local access lacks declared ownership",
        )
        .into());
    }
    if e.state.contexts.iter().any(|(id, c)| {
        let c = c.user();
        c.port
            .requests
            .values()
            .flat_map(|r| &r.state.leases)
            .any(|lease| lease_conflict(lease, access))
            || id.core == core
                && c.memory
                    .commit
                    .as_ref()
                    .is_some_and(|(_, stores)| stores.iter().any(|s| overlaps(&range, &s.range())))
    }) {
        return Err(Fault::at(
            Cause::Resource,
            access.base,
            "local access overlaps a request lease or commit",
        )
        .into());
    }
    Ok(())
}

impl Machine {
    pub(super) fn read_bytes(&self, addr: dma::Address, count: usize, output: &mut Vec<u8>) {
        match addr.space {
            AddressSpace::Local(core) => {
                let start = addr.offset as usize;
                output.extend_from_slice(&self.cores[core as usize].local[start..start + count]);
            }
            _ => self.fabric.read(addr.space, addr.offset, count, output),
        }
    }

    pub(super) fn write_bytes(
        &mut self,
        actor: ContextId,
        address: dma::Address,
        bytes: Vec<u8>,
        trace: &mut Vec<TraceRecord>,
    ) -> Result<()> {
        let range = MemoryBytes {
            space: address.space,
            base: address.offset,
            bytes,
        };
        match range.space {
            AddressSpace::Local(core) => {
                let start = range.base as usize;
                let span = start..start + range.bytes.len();
                Arc::make_mut(&mut self.cores[core as usize].local)[span.clone()]
                    .copy_from_slice(&range.bytes);
                self.cores[core as usize].observe_write(span.clone(), &range.bytes);
                for (id, c) in &mut self.contexts {
                    if id.core == core {
                        c.memory.invalidate(&span);
                        if let Some(saved) = &mut c.saved {
                            saved.user.memory.invalidate(&span);
                        }
                    }
                }
            }
            _ => self.fabric.write(&range)?,
        }
        trace.push(self.trace(actor, TraceKind::Publication(range)));
        Ok(())
    }
}
