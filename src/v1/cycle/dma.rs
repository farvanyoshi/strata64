//! Descriptor capture and byte-cursor execution for the V1 DMA channel.
use super::*;
use crate::v1::{
    diagnostic::TagKind,
    execution::{RequestKey, WaitKind},
    install::{StageId, StagedCode},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Address {
    pub space: AddressSpace,
    pub offset: u64,
}

impl Address {
    pub fn lease(self, bytes: u64, write: bool) -> Lease {
        Lease {
            space: self.space,
            base: self.offset,
            bytes,
            write,
        }
    }
}

#[derive(Clone)]
enum Rows {
    Regular { address: Address, stride: i64 },
    List(Arc<[Option<Address>]>),
}

impl Rows {
    fn address(&self, row: u64, offset: u64) -> Option<Address> {
        let mut a = match self {
            Self::Regular { address, stride } => {
                let start = i128::from(address.offset) + i128::from(row) * i128::from(*stride);
                Address {
                    offset: u64::try_from(start).ok()?,
                    ..*address
                }
            }
            Self::List(list) => list[row as usize]?,
        };
        a.offset = a.offset.checked_add(offset)?;
        Some(a)
    }

    fn contiguous(&self) -> Option<Address> {
        match self {
            Self::Regular { address, .. } => Some(*address),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(super) struct Transfer {
    source: Rows,
    destination: Rows,
    width: u64,
    count: u64,
    pub inbound: bool,
    pub blocks: bool,
    overlap: bool,
    pub written: u64,
    image: Option<Arc<[u8]>>,
}

impl Transfer {
    pub fn total(&self) -> u64 {
        self.width * self.count
    }
    pub fn units(&self, bytes: u64) -> u64 {
        if self.blocks {
            bytes / self.width
        } else {
            bytes
        }
    }
    pub fn next_chunk(&self) -> u64 {
        (self.total() - self.written)
            .min(32)
            .min(self.width - self.written % self.width)
    }

    fn gather(&self, m: &Machine) -> Option<Arc<[u8]>> {
        let mut output = Vec::with_capacity(self.total() as usize);
        for row in 0..self.count {
            m.read_bytes(
                self.source.address(row, 0)?,
                self.width as usize,
                &mut output,
            );
        }
        Some(output.into())
    }

    pub fn receive(&mut self, m: &Machine) -> bool {
        self.image = self.gather(m);
        self.image.is_some()
    }

    pub fn chunk(
        &mut self,
        m: &mut Machine,
        id: ContextId,
        length: u64,
        trace: &mut Vec<TraceRecord>,
    ) -> Result<bool> {
        if length == 0 || length > self.next_chunk() {
            return Err("DMA chunk crosses a descriptor or service boundary".into());
        }
        let start = self.written;
        let (row, column) = (start / self.width, start % self.width);
        let Some(output) = self.destination.address(row, column) else {
            return Ok(false);
        };
        let Some(input) = self.source.address(row, column) else {
            return Ok(false);
        };
        reserve_service(m, input, output, length)?;
        let mut payload = Vec::with_capacity(length as usize);
        if self.overlap {
            if self.image.is_none() {
                self.image = self.gather(m);
            }
            let Some(copy) = &self.image else {
                return Ok(false);
            };
            payload.extend_from_slice(&copy[start as usize..(start + length) as usize]);
        } else {
            m.read_bytes(input, length as usize, &mut payload);
        }
        m.write_bytes(id, output, payload, trace)?;
        self.written += length;
        Ok(true)
    }

    pub fn publish(
        self,
        m: &mut Machine,
        key: RequestKey,
        raw_source: u64,
        trace: &mut Vec<TraceRecord>,
    ) {
        let Some(bytes) = self.image else { return };
        let target = self
            .destination
            .contiguous()
            .expect("packed inbound DMA destination");
        if target.space == AddressSpace::InstructionStaging(key.context.core) {
            let id = StageId {
                owner: key.context,
                tag: key.tag.index,
                generation: key.tag.generation,
            };
            let last = target.offset + bytes.len() as u64;
            m.stages.retain(|_, stage| {
                stage.id.owner.core != key.context.core
                    || stage.destination >= last
                    || stage.destination + stage.bytes.len() as u64 <= target.offset
            });
            trace.push(m.trace(
                key.context,
                TraceKind::Publication(MemoryBytes {
                    space: target.space,
                    base: target.offset,
                    bytes: bytes.to_vec(),
                }),
            ));
            m.stages.insert(
                id,
                StagedCode {
                    id,
                    epoch: m.installed.identity().epoch,
                    destination: target.offset,
                    global_source: raw_source,
                    bytes,
                    tag: key.tag,
                },
            );
        } else {
            m.write_bytes(key.context, target, bytes.to_vec(), trace)
                .expect("leased inbound publication");
        }
    }
}

pub(super) fn supports(op: Opcode) -> bool {
    matches!(
        op,
        Opcode::DmaGet
            | Opcode::DmaPut
            | Opcode::DmaCopy
            | Opcode::DmaGet2d
            | Opcode::DmaGather
            | Opcode::DmaScatter
            | Opcode::Ifetch
    )
}

pub(super) fn issue(i: &Instruction, e: &Issue<'_>, packet: &mut IssuePacket) -> IssueResult<()> {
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
        return Err(Fault::new(Cause::Privilege, "instruction staging requires supervisor").into());
    }
    let scalar = |register| control::clean(e.scalar(register)?);
    let rd = scalar(i.rd)?;
    let ra = scalar(i.ra)?;
    let rb = scalar(i.rb)?;
    let width = row_bytes.map(scalar).transpose()?.unwrap_or(rb);
    let count = if row_bytes.is_some() { rb } else { 1 };
    let stride = stride.map(scalar).transpose()?.unwrap_or(0) as i64;
    let total = width
        .checked_mul(count)
        .filter(|&n| n <= e.state.profile().max_dma_bytes)
        .ok_or_else(|| Fault::new(Cause::Data, "DMA size exceeds profile"))?;
    let mut captured = vec![rd, ra, rb, width, stride as u64];
    let mut leases = vec![];
    let mut target = fabric::Target::Empty;
    if total > 0 {
        let inbound = matches!(i.opcode, DmaGet | DmaGet2d | DmaGather | Ifetch);
        let mut local = |base, bytes, write| {
            let lease = Lease {
                space: AddressSpace::Local(e.id.core),
                base,
                bytes,
                write,
            };
            memory::authorize(e, &lease)?;
            leases.push(lease);
            Ok::<_, IssueError>(Address {
                space: AddressSpace::Local(e.id.core),
                offset: base,
            })
        };
        let mut receiver_leases = Vec::new();
        let mut denied = false;
        let mut global = |raw, bytes, write, list| -> IssueResult<Option<Address>> {
            let address = fabric::decode_global(e.state.profile(), raw, bytes)?;
            if matches!(address.space, AddressSpace::Local(_)) {
                let lease = address.lease(bytes, write);
                if fabric::grant_remote(e, raw, &lease).is_err() {
                    if list {
                        return Ok(None);
                    }
                    denied = true;
                } else {
                    receiver_leases.push(lease);
                }
            }
            Ok(Some(address))
        };
        let packed = |address| Rows::Regular {
            address,
            stride: width as i64,
        };
        let blocks = matches!(i.opcode, DmaGather | DmaScatter);
        let (source, destination) = if blocks {
            let payload = packed(local(rd, total, inbound)?);
            let list_bytes = count
                .checked_mul(8)
                .ok_or_else(|| Fault::new(Cause::Data, "DMA address list size overflow"))?;
            local(ra, list_bytes, false)?;
            let mut addresses = Vec::new();
            for word in e.core.local[ra as usize..(ra + list_bytes) as usize]
                .as_chunks::<8>()
                .0
            {
                let raw = u64::from_le_bytes(*word);
                captured.push(raw);
                addresses.push(match global(raw, width, !inbound, true) {
                    Ok(address) => address,
                    Err(IssueError::Fault(_)) => None,
                    Err(other) => return Err(other),
                });
            }
            let listed = Rows::List(addresses.into());
            if inbound {
                (listed, payload)
            } else {
                (payload, listed)
            }
        } else if i.opcode == DmaGet2d {
            let last = i128::from(ra) + i128::from(count - 1) * i128::from(stride);
            let last = u64::try_from(last)
                .map_err(|_| Fault::at(Cause::Data, ra, "DMA row address overflow"))?;
            let lo = ra.min(last);
            let extent = ra
                .max(last)
                .checked_sub(lo)
                .and_then(|n| n.checked_add(width))
                .ok_or_else(|| Fault::at(Cause::Data, ra, "DMA row envelope overflow"))?;
            let mut first = global(lo, extent, false, false)?.unwrap();
            first.offset += ra - lo;
            (
                Rows::Regular {
                    address: first,
                    stride,
                },
                packed(local(rd, total, true)?),
            )
        } else {
            let from = if i.opcode == DmaPut {
                local(ra, total, false)?
            } else {
                global(ra, total, false, false)?.unwrap()
            };
            let to = match i.opcode {
                DmaGet => local(rd, total, true)?,
                Ifetch => {
                    if !matches!(from.space, AddressSpace::Dram | AddressSpace::Shared)
                        || !rd.is_multiple_of(4)
                        || !total.is_multiple_of(4)
                        || rd
                            .checked_add(total)
                            .is_none_or(|end| end > e.state.profile().code_bytes())
                    {
                        return Err(Fault::at(Cause::Data, rd, "invalid staging interval").into());
                    }
                    if e.permits
                        .code
                        .iter()
                        .any(|p| (p.first_pc as u64) * 4 < rd + total && rd < (p.end_pc as u64) * 4)
                    {
                        return Err(Fault::at(
                            Cause::Resource,
                            rd,
                            "staging overlaps installed code",
                        )
                        .into());
                    }
                    let staging = AddressSpace::InstructionStaging(e.id.core);
                    let lease = Lease {
                        space: staging,
                        base: rd,
                        bytes: total,
                        write: true,
                    };
                    if e.context
                        .port
                        .requests
                        .values()
                        .flat_map(|r| &r.state.leases)
                        .any(|old| memory::lease_conflict(&lease, old))
                    {
                        return Err(Fault::at(
                            Cause::Resource,
                            rd,
                            "staging overlaps a live request",
                        )
                        .into());
                    }
                    leases.push(lease);
                    Address {
                        space: staging,
                        offset: rd,
                    }
                }
                _ => global(rd, total, true, false)?.unwrap(),
            };
            (packed(from), packed(to))
        };
        for a in &receiver_leases {
            if leases.iter().any(|b| memory::lease_conflict(a, b)) && i.opcode != DmaCopy {
                return Err(
                    Fault::new(Cause::Resource, "DMA receiver overlaps a local operand").into(),
                );
            }
        }
        if leases.iter().enumerate().any(|(n, lease)| {
            leases[..n]
                .iter()
                .any(|prior| memory::lease_conflict(prior, lease))
        }) {
            return Err(Fault::new(
                Cause::Resource,
                "DMA command overlaps its own local operands",
            )
            .into());
        }
        if !blocks
            && i.opcode != DmaCopy
            && receiver_leases.iter().enumerate().any(|(n, lease)| {
                receiver_leases[..n]
                    .iter()
                    .any(|prior| memory::lease_conflict(prior, lease))
            })
        {
            return Err(Fault::new(Cause::Resource, "DMA receiver leases overlap").into());
        }
        if blocks {
            receiver_leases.append(&mut leases);
            leases = receiver_leases;
        } else {
            leases.extend(receiver_leases);
        }
        let overlap = i.opcode == DmaCopy
            && source
                .contiguous()
                .zip(destination.contiguous())
                .is_some_and(|(a, b)| {
                    a.space == b.space && a.offset < b.offset + total && b.offset < a.offset + total
                });
        target = if denied {
            fabric::Target::Denied(total)
        } else {
            fabric::Target::Transfer(Transfer {
                source,
                destination,
                width,
                count,
                inbound,
                overlap,
                blocks,
                image: None,
                written: 0,
            })
        };
    }
    fabric::submit(i, e, packet, (TagKind::Dma, tag), captured, leases, target)
}

pub(super) fn service(m: &mut Machine) {
    let capacity = u64::from(m.profile().local_ports().dma_bytes);
    for (n, core) in m.cores.iter_mut().enumerate() {
        core.dma_available = capacity;
        let ids: Vec<_> = m
            .contexts
            .keys()
            .filter(|id| id.core as usize == n)
            .copied()
            .collect();
        if ids.is_empty() {
            continue;
        }
        let start = core.dma_cursor;
        for offset in 0..ids.len() {
            let c = m
                .contexts
                .get_mut(&ids[(start + offset) % ids.len()])
                .unwrap()
                .user_mut();
            let Some(wait) = &mut c.port.wait else {
                continue;
            };
            if wait.state.kind != WaitKind::Dma || wait.state.start >= m.cycle {
                continue;
            }
            let Some(request) = c.port.requests.get(&fabric::slot(wait.state.requests[0])) else {
                continue;
            };
            if matches!(
                request.state.outcome,
                Some(crate::v1::execution::RequestOutcome::Success(_))
            ) {
                let amount = wait.remaining_bytes.min(core.dma_available);
                wait.remaining_bytes -= amount;
                core.dma_available -= amount;
            }
        }
        core.dma_cursor = (start + 1) % ids.len();
    }
}

pub(super) fn reserve_service(
    m: &mut Machine,
    from: Address,
    to: Address,
    length: u64,
) -> Result<()> {
    for (id, core) in m.cores.iter_mut().enumerate() {
        let space = AddressSpace::Local(id as u8);
        if from.space == space || to.space == space {
            core.dma_available = core
                .dma_available
                .checked_sub(length)
                .ok_or("chunk exceeds remaining core DMA service")?;
        }
    }
    Ok(())
}
