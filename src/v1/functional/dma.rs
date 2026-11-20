//! DMA geometry, staged payloads and ordered external progress.
use super::*;
use crate::v1::{
    Descriptor,
    diagnostic::ProgressUnit,
    execution::{RequestOutcome, WaitKind},
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Address {
    pub space: AddressSpace,
    pub base: u64,
}
impl Address {
    pub fn lease(self, bytes: u64, write: bool) -> Lease {
        Lease {
            space: self.space,
            base: self.base,
            bytes,
            write,
        }
    }
    fn plus(self, n: u64) -> Self {
        Self {
            base: self.base + n,
            ..self
        }
    }
}

#[derive(Clone)]
pub(super) enum Rows {
    Linear(Address),
    Strided { first: Address, stride: i64 },
    List(Arc<[Option<Address>]>),
}
impl Rows {
    fn address(&self, row: u64, width: u64, offset: u64) -> Option<Address> {
        Some(match self {
            Self::Linear(address) => address.plus(row * width + offset),
            Self::Strided { first, stride } => Address {
                space: first.space,
                base: (i128::from(first.base) + i128::from(*stride) * i128::from(row)) as u64
                    + offset,
            },
            Self::List(items) => items[row as usize]?.plus(offset),
        })
    }
}

/// One captured payload, indexed by logical byte progress. A strided or list
/// command keeps its row geometry rather than allocating one entry per byte.
#[derive(Clone)]
pub(super) struct Transfer {
    pub source: Rows,
    pub destination: Rows,
    pub row_bytes: u64,
    pub rows: u64,
    pub inbound: bool,
    pub blocks: bool,
    pub snapshot: bool,
    pub staged: Option<Arc<[u8]>>,
    pub written: u64,
}
impl Transfer {
    pub fn new(source: Rows, destination: Rows, row_bytes: u64, rows: u64, inbound: bool) -> Self {
        Self {
            source,
            destination,
            row_bytes,
            rows,
            inbound,
            blocks: false,
            snapshot: false,
            staged: None,
            written: 0,
        }
    }

    pub fn total(&self) -> u64 {
        self.row_bytes * self.rows
    }
    pub fn units(&self) -> ProgressUnit {
        if self.blocks {
            ProgressUnit::Blocks
        } else {
            ProgressUnit::Bytes
        }
    }
    pub fn confirmed(&self, bytes: u64) -> u64 {
        if self.blocks {
            bytes / self.row_bytes.max(1)
        } else {
            bytes
        }
    }

    pub fn read_all(&self, machine: &Machine) -> Option<Arc<[u8]>> {
        let mut result = Vec::with_capacity(self.total() as usize);
        for row in 0..self.rows {
            let from = self.source.address(row, self.row_bytes, 0)?;
            result.extend(fabric::read(machine, from, self.row_bytes as usize));
        }
        Some(result.into())
    }

    pub fn publish(
        &self,
        machine: &mut Machine,
        id: ContextId,
        key: crate::v1::execution::RequestKey,
        source: u64,
        trace: &mut Vec<TraceRecord>,
    ) {
        let Some(data) = &self.staged else { return };
        let Rows::Linear(target) = self.destination else {
            unreachable!("inbound DMA packs rows")
        };
        if target.space == AddressSpace::InstructionStaging(id.core) {
            let stage = StagedCode {
                id: StageId {
                    owner: id,
                    tag: key.tag.index,
                    generation: key.tag.generation,
                },
                epoch: machine.installed.identity().epoch,
                destination: target.base,
                global_source: source,
                bytes: data.clone(),
                tag: key.tag,
            };
            let end = target.base + self.total();
            machine.stages.retain(|_, s| {
                s.id.owner.core != id.core
                    || s.destination >= end
                    || s.destination + s.bytes.len() as u64 <= target.base
            });
            machine
                .stages
                .insert((id, key.tag.index, key.tag.generation), stage);
            trace.push(machine.trace(
                id,
                TraceKind::Publication(MemoryBytes {
                    space: target.space,
                    base: target.base,
                    bytes: data.to_vec(),
                }),
            ));
        } else {
            fabric::write(machine, id, target, data, trace)
                .expect("leased inbound local destination");
        }
    }
}

pub(super) fn supports(i: &Instruction) -> bool {
    matches!(
        i.opcode,
        Opcode::DmaGet
            | Opcode::DmaPut
            | Opcode::DmaCopy
            | Opcode::DmaGet2d
            | Opcode::DmaGather
            | Opcode::DmaScatter
            | Opcode::Ifetch
    )
}

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>, out: &mut Changes) -> Issued<()> {
    use Opcode::*;
    let Descriptor::Dma {
        tag,
        row_bytes,
        stride,
    } = i.descriptor
    else {
        unreachable!()
    };
    if i.opcode == Ifetch && !e.context.supervisor {
        return Err(Problem::new(Cause::Privilege, "ifetch requires supervisor"));
    }
    let r = |n| control::clean(e.context.word(n)?);
    let (rd, ra, rb) = (r(i.rd)?, r(i.ra)?, r(i.rb)?);
    let block = row_bytes.map(r).transpose()?.unwrap_or(rb);
    let stride = stride.map(r).transpose()?.unwrap_or(0) as i64;
    let rows = if row_bytes.is_some() { rb } else { 1 };
    let profile = e.machine.installed.approval().profile();
    let total = block
        .checked_mul(rows)
        .filter(|&v| v <= profile.max_dma_bytes)
        .ok_or_else(|| Problem::new(Cause::Data, "DMA byte count exceeds transfer capacity"))?;
    let mut captured = vec![rd, ra, rb, block, stride as u64];
    if total == 0 {
        return fabric::allocate(i, e, out, tag, captured, vec![], fabric::Work::Empty);
    }

    let mut leases = Vec::new();
    let mut denied = false;
    let local = |base, bytes, write| {
        Address {
            space: AddressSpace::Local(e.id.core),
            base,
        }
        .lease(bytes, write)
    };
    let src;
    let dst;
    let inbound = matches!(i.opcode, DmaGet | DmaGet2d | DmaGather | Ifetch);
    let list = matches!(i.opcode, DmaGather | DmaScatter);
    if list {
        let payload = local(rd, total, inbound);
        let list_bytes = rows
            .checked_mul(8)
            .ok_or_else(|| Problem::new(Cause::Data, "DMA list extent overflow"))?;
        let list = local(ra, list_bytes, false);
        for l in [&payload, &list] {
            fabric::check_local(e, l, false, false)?;
        }
        if ownership::conflict(&payload, &list) {
            return Err(Problem::new(
                Cause::Resource,
                "DMA list overlaps writable payload",
            ));
        }
        // A read lease freezes list contents through external service. This
        // snapshot is equivalent to reading the protected list at service.
        let mut addresses = Vec::with_capacity(rows as usize);
        for raw in e.core.local[ra as usize..(ra + list_bytes) as usize]
            .as_chunks::<8>()
            .0
        {
            let value = u64::from_le_bytes(*raw);
            captured.push(value);
            let address = fabric::global(e, value, block, !inbound);
            match address {
                Ok(address) => {
                    if matches!(address.space, AddressSpace::Local(_)) {
                        let lease = address.lease(block, !inbound);
                        if ownership::conflict(&lease, &payload)
                            || ownership::conflict(&lease, &list)
                        {
                            return Err(Problem::new(
                                Cause::Resource,
                                "DMA list entry overlaps protected local operand",
                            ));
                        }
                        leases.push(lease);
                    }
                    addresses.push(Some(address));
                }
                Err(problem)
                    if problem.cause == Cause::Data || problem.cause == Cause::Resource =>
                {
                    addresses.push(None)
                }
                Err(problem) => return Err(problem),
            }
        }
        leases.extend([payload, list]);
        let addresses = Rows::List(addresses.into());
        let payload = Rows::Linear(Address {
            space: AddressSpace::Local(e.id.core),
            base: rd,
        });
        (src, dst) = if inbound {
            (addresses, payload)
        } else {
            (payload, addresses)
        };
    } else if i.opcode == DmaGet2d {
        let last = i128::from(ra) + i128::from(rows - 1) * i128::from(stride);
        let last = u64::try_from(last)
            .map_err(|_| Problem::at(Cause::Data, ra, "2D row endpoint overflow"))?;
        let low = ra.min(last);
        let extent = ra
            .max(last)
            .checked_sub(low)
            .and_then(|v| v.checked_add(block))
            .ok_or_else(|| Problem::at(Cause::Data, ra, "2D extent overflow"))?;
        let range = dma_global(e, low, extent, false, &mut leases, &mut denied)?;
        let output = local(rd, total, true);
        fabric::check_local(e, &output, false, false)?;
        leases.push(output);
        src = Rows::Strided {
            first: range.plus(ra - low),
            stride,
        };
        dst = Rows::Linear(Address {
            space: AddressSpace::Local(e.id.core),
            base: rd,
        });
    } else {
        let a = if i.opcode == DmaPut {
            let l = local(ra, total, false);
            fabric::check_local(e, &l, false, false)?;
            leases.push(l);
            Address {
                space: AddressSpace::Local(e.id.core),
                base: ra,
            }
        } else {
            dma_global(e, ra, total, false, &mut leases, &mut denied)?
        };
        let b = match i.opcode {
            DmaGet => {
                let l = local(rd, total, true);
                fabric::check_local(e, &l, false, false)?;
                leases.push(l);
                Address {
                    space: AddressSpace::Local(e.id.core),
                    base: rd,
                }
            }
            Ifetch => {
                if !rd.is_multiple_of(4)
                    || !total.is_multiple_of(4)
                    || rd
                        .checked_add(total)
                        .is_none_or(|end| end > profile.code_bytes())
                    || !matches!(a.space, AddressSpace::Dram | AddressSpace::Shared)
                {
                    return Err(Problem::at(
                        Cause::Data,
                        rd,
                        "invalid instruction staging address/extent",
                    ));
                }
                let permissions = &e.machine.installed.permissions()[usize::from(e.id.core)];
                if permissions
                    .code
                    .iter()
                    .any(|r| (r.first_pc as u64) * 4 < rd + total && rd < (r.end_pc as u64) * 4)
                {
                    return Err(Problem::at(
                        Cause::Resource,
                        rd,
                        "ifetch overlaps executable bytes",
                    ));
                }
                let b = Address {
                    space: AddressSpace::InstructionStaging(e.id.core),
                    base: rd,
                };
                ownership::permit(e.machine, e.id, &b.lease(total, true), false, false)?;
                leases.push(b.lease(total, true));
                b
            }
            _ => dma_global(e, rd, total, true, &mut leases, &mut denied)?,
        };
        src = Rows::Linear(a);
        dst = Rows::Linear(b);
    }
    if !list
        && i.opcode != DmaCopy
        && leases.iter().enumerate().any(|(n, l)| {
            leases[..n]
                .iter()
                .any(|other| ownership::conflict(l, other))
        })
    {
        return Err(Problem::new(
            Cause::Resource,
            "DMA source and destination leases overlap",
        ));
    }
    let snapshot = i.opcode == DmaCopy
        && matches!((&src, &dst), (Rows::Linear(a), Rows::Linear(b))
            if ownership::conflict(&a.lease(total, false), &b.lease(total, true)));
    let mut transfer = Transfer::new(src, dst, block, rows, inbound);
    transfer.blocks = list;
    transfer.snapshot = snapshot;
    fabric::allocate(
        i,
        e,
        out,
        tag,
        captured,
        leases,
        if denied {
            fabric::Work::Denied
        } else {
            fabric::Work::Transfer(transfer)
        },
    )
}

fn dma_global(
    e: &Issue<'_>,
    raw: u64,
    bytes: u64,
    write: bool,
    leases: &mut Vec<Lease>,
    denied: &mut bool,
) -> Issued<Address> {
    let address = fabric::decode_global(e.machine, raw, bytes)?;
    let lease = address.lease(bytes, write);
    if matches!(lease.space, AddressSpace::Local(_)) {
        if fabric::grant_remote(e, raw, &lease).is_ok() {
            leases.push(lease);
        } else {
            // Receiver grant failure is reported by the request's tag. The
            // protected local operands remain leased until discard.
            *denied = true;
        }
    }
    Ok(address)
}

pub(super) fn service(machine: &mut Machine) {
    for core in 0..machine.cores.len() {
        machine.cores[core].dma_available = u64::from(
            machine
                .installed
                .approval()
                .profile()
                .local_ports()
                .dma_bytes,
        );
        let ids: Vec<_> = machine
            .contexts
            .keys()
            .filter(|id| usize::from(id.core) == core)
            .copied()
            .collect();
        if ids.is_empty() {
            continue;
        }
        let start = machine.cores[core].dma_cursor % ids.len();
        let mut capacity = machine.cores[core].dma_available;
        for offset in 0..ids.len() {
            let id = ids[(start + offset) % ids.len()];
            let asynchronous = machine.contexts.get_mut(&id).unwrap().user_async_mut();
            let Some(wait) = &mut asynchronous.wait else {
                continue;
            };
            if wait.state.kind != WaitKind::Dma {
                continue;
            }
            let key = wait.state.requests[0];
            let success = asynchronous
                .requests
                .get(&fabric::slot_index(key.tag.bank, key.tag.index))
                .is_some_and(|r| {
                    r.state.key == key
                        && matches!(r.state.outcome, Some(RequestOutcome::Success(_)))
                });
            if !success {
                continue;
            }
            let used = wait.service.min(capacity);
            wait.service -= used;
            capacity -= used;
        }
        machine.cores[core].dma_cursor = (start + 1) % ids.len();
        machine.cores[core].dma_available = capacity;
    }
}

/// External outbound transfers advance in at most 32-byte chunks, with
/// descriptor row boundaries. Confirmed block counts are distinct from the
/// byte cursor so a partial last block remains irreversible.
pub(super) fn advance(
    t: &mut Transfer,
    machine: &mut Machine,
    id: ContextId,
    bytes: u64,
    trace: &mut Vec<TraceRecord>,
) -> Result<bool> {
    let row = t.written / t.row_bytes;
    let offset = t.written % t.row_bytes;
    let Some(to) = t.destination.address(row, t.row_bytes, offset) else {
        return Ok(false);
    };
    let Some(from) = t.source.address(row, t.row_bytes, offset) else {
        return Ok(false);
    };
    if t.snapshot && t.staged.is_none() {
        t.staged = t.read_all(machine);
    }
    reserve_chunk(machine, from, to, bytes)?;
    let payload = if let Some(snapshot) = &t.staged {
        snapshot[t.written as usize..(t.written + bytes) as usize].to_vec()
    } else {
        fabric::read(machine, from, bytes as usize)
    };
    fabric::write(machine, id, to, &payload, trace)?;
    t.written += bytes;
    Ok(true)
}

/// Fabric events fix the external order. Local endpoints still draw from
/// their core's explicit DMA capacity at the same boundary.
pub(super) fn reserve_chunk(
    machine: &mut Machine,
    from: Address,
    to: Address,
    bytes: u64,
) -> Result<()> {
    for (index, core) in machine.cores.iter_mut().enumerate() {
        let space = AddressSpace::Local(index as u8);
        if space == from.space || space == to.space {
            core.dma_available = core
                .dma_available
                .checked_sub(bytes)
                .ok_or("external chunk exceeds the core's remaining DMA service")?;
        }
    }
    Ok(())
}

pub(super) fn next_chunk(t: &Transfer) -> u64 {
    if t.written == t.total() {
        0
    } else {
        (t.row_bytes - t.written % t.row_bytes).min(32)
    }
}
