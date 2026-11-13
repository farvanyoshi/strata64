//! Explicit fabric responses and consuming wait boundaries.
use super::*;
use crate::v1::{
    Descriptor,
    diagnostic::{ExternalProgress, ProgressUnit, TagIdentity, TagKind},
    execution::{
        EventKind, ExternalEvent, RequestKey, RequestOutcome, RequestState, ResponseSlot, WaitKind,
        WaitState,
    },
};

const REGION_OFFSET: u64 = (1 << 60) - 1;
const PAGE: usize = 4096;
const MAX_FABRIC_PAGES: usize = 16384;

#[derive(Clone, Default)]
pub(super) struct Fabric {
    pages: BTreeMap<(AddressSpace, u64), std::sync::Arc<[u8; PAGE]>>,
}
impl Fabric {
    pub fn seed(&mut self, m: &MemoryBytes) -> Result<()> {
        for (n, &byte) in m.bytes.iter().enumerate() {
            let address = m.base + n as u64;
            let key = (m.space, address / PAGE as u64);
            if self.pages.len() == MAX_FABRIC_PAGES && !self.pages.contains_key(&key) {
                return Err("functional fabric memory exceeds 64 MiB of materialized pages".into());
            }
            let page = self
                .pages
                .entry(key)
                .or_insert_with(|| std::sync::Arc::new([0; PAGE]));
            std::sync::Arc::make_mut(page)[address as usize % PAGE] = byte;
        }
        Ok(())
    }

    fn read(&self, space: AddressSpace, base: u64, size: usize) -> Vec<u8> {
        (0..size)
            .map(|n| {
                let address = base + n as u64;
                self.pages
                    .get(&(space, address / PAGE as u64))
                    .map_or(0, |page| page[address as usize % PAGE])
            })
            .collect()
    }

    pub fn snapshot(
        &self,
        profile: &crate::v1::profile::MachineProfile,
    ) -> impl Iterator<Item = MemoryBytes> + '_ {
        let (dram, shared) = (profile.dram_bytes(), profile.shared_bytes());
        self.pages.iter().map(move |(&(space, page), bytes)| {
            let base = page * PAGE as u64;
            let capacity = if space == AddressSpace::Dram {
                dram
            } else {
                shared
            };
            let length = (capacity - base).min(PAGE as u64) as usize;
            MemoryBytes {
                space,
                base,
                bytes: bytes[..length].to_vec(),
            }
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct Async {
    pub requests: BTreeMap<u8, RequestState>,
    pub generations: [u128; 24],
    pub next: u128,
    pub wait: Option<(WaitState, usize)>,
    pub next_wait: u128,
}

pub(super) enum Effect {
    Request(RequestState),
    Wait(WaitState, usize),
}

pub(super) fn supports(i: &Instruction) -> bool {
    use Opcode::*;
    matches!(
        i.opcode,
        LdgAsync | Stg | AmoAdd | AmoCas | AmoSwap | LdgWait | Fence
    )
}

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>, out: &mut Changes) -> Issued<()> {
    use Opcode::*;
    let c = e.context;
    if !c.memory.quiet() {
        return Err(Problem::new(
            Cause::Resource,
            "fabric command or wait during a store epoch or commit",
        ));
    }
    let now = e.machine.cycle;
    if matches!(i.opcode, LdgWait | Fence) {
        let (kind, destination, requests, class) = if i.opcode == LdgWait {
            let r = c
                .asynchronous
                .requests
                .get(&i.ra)
                .ok_or_else(|| Problem::new(Cause::Resource, "wait names a free async tag"))?;
            let destination = c.physical(Bank::Scalar, i.rd);
            c.ready(destination)?;
            (WaitKind::Async, Some(destination), vec![r.key], 0)
        } else {
            let mut requests: Vec<_> = c.asynchronous.requests.values().map(|r| r.key).collect();
            requests.sort_by_key(|r| r.sequence);
            (WaitKind::Fence, None, requests, 3)
        };
        let deadline = if e.core.mode & 1 != 0 {
            Some(now + u128::from(c.waits[class]))
        } else {
            None
        };
        out.fabric.push(Effect::Wait(
            WaitState {
                sequence: c.asynchronous.next_wait + 1,
                kind,
                pc: e.bundle.pc,
                start: now,
                deadline,
                destination,
                requests,
                latched: None,
                publication_cycle: None,
            },
            e.bundle.end,
        ));
        return Ok(());
    }

    let address = control::clean(c.word(i.ra)?)?;
    let (space, offset) = address_range(e.machine, address, 8)?;
    if !offset.is_multiple_of(8) || !matches!(space, AddressSpace::Dram | AddressSpace::Shared) {
        return Err(Problem::at(
            Cause::Data,
            address,
            "global word requires aligned DRAM/shared address",
        ));
    }
    let mut captured = vec![address];
    if i.opcode != LdgAsync {
        captured.push(control::clean(c.word(i.rb)?)?);
    }
    if let Descriptor::Expected(reg) = i.descriptor {
        captured.push(control::clean(c.word(reg)?)?);
    }
    if c.asynchronous.requests.contains_key(&i.rd)
        || out
            .fabric
            .iter()
            .any(|f| matches!(f, Effect::Request(r) if r.key.tag.index == i.rd))
    {
        return Err(Problem::new(
            Cause::Resource,
            "async tag is still allocated",
        ));
    }
    let sequence = c.asynchronous.next + 1 + out.fabric.len() as u128;
    let generation = c.asynchronous.generations[usize::from(i.rd)] + 1;
    let tag = TagIdentity {
        bank: TagKind::Async,
        index: i.rd,
        generation,
    };
    out.fabric.push(Effect::Request(RequestState {
        key: RequestKey {
            context: e.id,
            tag,
            sequence,
        },
        opcode: i.opcode,
        issue_pc: e.bundle.pc,
        issued: now,
        ready: now + 1,
        captured,
        leases: vec![],
        outcome: None,
        progress: ExternalProgress {
            tag,
            completed: 0,
            unit: ProgressUnit::Bytes,
            irreversible: false,
        },
    }));
    Ok(())
}

fn address_range(machine: &Machine, address: u64, bytes: u64) -> Issued<(AddressSpace, u64)> {
    let p = machine.installed.approval().profile();
    let (space, capacity) = match address >> 60 {
        0 => (AddressSpace::Dram, p.dram_bytes()),
        1 => (AddressSpace::Shared, p.shared_bytes()),
        2 => {
            return Err(Problem::unsupported(
                "remote-local scalar fabric access is pending",
            ));
        }
        _ => {
            return Err(Problem::at(
                Cause::Data,
                address,
                "unsupported or invalid global region",
            ));
        }
    };
    let offset = address & REGION_OFFSET;
    if offset.checked_add(bytes).is_none_or(|end| end > capacity) {
        return Err(Problem::at(
            Cause::Data,
            address,
            "global address exceeds physical range",
        ));
    }
    Ok((space, offset))
}

pub(super) fn slots(machine: &Machine) -> Vec<ResponseSlot> {
    machine
        .contexts
        .values()
        .flat_map(|c| c.asynchronous.requests.values())
        .filter(|r| r.outcome.is_none())
        .map(|r| ResponseSlot {
            key: r.key,
            earliest: r.ready,
            success_bytes: 0,
            minimum_confirmed: 0,
            maximum_confirmed: 0,
            unit: ProgressUnit::Bytes,
            error_allowed: true,
            atomic_progress: true,
            chunk_limit: 0,
        })
        .collect()
}

pub(super) fn apply(machine: &mut Machine, events: &[ExternalEvent]) -> Result<()> {
    use Opcode::*;
    let mut fabric = machine.fabric.clone();
    let mut outcomes = Vec::new();
    let mut consumed = BTreeSet::new();
    for event in events {
        let EventKind::Response { request, outcome } = &event.kind else {
            return Err("functional subset accepts only terminal scalar fabric responses".into());
        };
        if event.cycle != machine.cycle {
            return Err("external response is outside the current boundary".into());
        }
        let r = machine
            .contexts
            .get(&request.context)
            .and_then(|c| {
                c.asynchronous
                    .requests
                    .values()
                    .filter(|r| {
                        r.outcome.is_none()
                            && !consumed.contains(&(request.context, r.key.sequence))
                    })
                    .min_by_key(|r| r.key.sequence)
            })
            .filter(|r| r.key == *request && machine.cycle >= r.ready)
            .ok_or("response tag is stale, too early or not next in fabric order")?;
        consumed.insert((request.context, request.sequence));
        match outcome {
            RequestOutcome::Error { confirmed: 0 } => {
                outcomes.push((*request, outcome.clone(), 0, false))
            }
            RequestOutcome::Success(bytes) if bytes.is_empty() => {
                let (space, address) =
                    address_range(machine, r.captured[0], 8).map_err(|p| p.message)?;
                let a = u64::from_le_bytes(fabric.read(space, address, 8).try_into().unwrap());
                let update = match r.opcode {
                    LdgAsync => None,
                    Stg | AmoSwap => Some(r.captured[1]),
                    AmoAdd => Some(a.wrapping_add(r.captured[1])),
                    AmoCas => (a == r.captured[2]).then_some(r.captured[1]),
                    _ => unreachable!(),
                };
                if let Some(value) = update {
                    fabric.seed(&MemoryBytes {
                        space,
                        base: address,
                        bytes: value.to_le_bytes().to_vec(),
                    })?;
                }
                let result = if r.opcode == Stg { 0 } else { a };
                outcomes.push((
                    *request,
                    RequestOutcome::Success(result.to_le_bytes().to_vec()),
                    8,
                    update.is_some(),
                ));
            }
            _ => return Err("invalid scalar request response data or progress".into()),
        }
    }
    machine.fabric = fabric;
    for (key, outcome, completed, irreversible) in outcomes {
        let r = machine
            .contexts
            .get_mut(&key.context)
            .unwrap()
            .asynchronous
            .requests
            .get_mut(&key.tag.index)
            .unwrap();
        r.outcome = Some(outcome);
        r.progress.completed = completed;
        r.progress.irreversible = irreversible;
    }
    Ok(())
}

pub(super) fn publish(machine: &mut Machine, trace: &mut Vec<TraceRecord>) {
    let now = machine.cycle;
    let ids: Vec<_> = machine.contexts.keys().copied().collect();
    for id in ids {
        let c = &machine.contexts[&id];
        let Some((wait, next)) = &c.asynchronous.wait else {
            continue;
        };
        if c.fault.is_some()
            || now <= wait.start
            || wait.deadline.is_some_and(|deadline| now < deadline)
        {
            continue;
        }
        let next = *next;
        let mut pending = false;
        let mut error = None;
        let mut word = 0;
        for key in &wait.requests {
            let r = &c.asynchronous.requests[&key.tag.index];
            match &r.outcome {
                Some(RequestOutcome::Success(bytes)) if wait.kind == WaitKind::Async => {
                    word = u64::from_le_bytes(bytes.as_slice().try_into().unwrap());
                }
                Some(RequestOutcome::Success(_)) => {}
                Some(RequestOutcome::Error { .. }) if error.is_none() => error = Some(r.progress),
                Some(RequestOutcome::Error { .. }) => {}
                None => pending = true,
            }
        }
        let (cause, external) = if error.is_some() {
            (Some(Cause::External), error)
        } else if pending && wait.deadline.is_some() {
            (Some(Cause::Deadline), None)
        } else if pending {
            continue;
        } else {
            (None, None)
        };
        let seq = wait.sequence;
        if let Some(cause) = cause {
            let ready = c.pending.iter().map(|w| w.ready_cycle).max().unwrap_or(now);
            let record = FaultRecord {
                context: id,
                cause,
                pc: wait.pc,
                bad_address: None,
                detected_cycle: now,
                ready_cycle: ready,
                retryable: false,
                external,
                message: "explicit wait failed".into(),
            };
            machine.contexts.get_mut(&id).unwrap().fault = Some(record.clone());
            trace.push(machine.trace(id, TraceKind::Fault(record)));
            continue;
        }
        let c = machine.contexts.get_mut(&id).unwrap();
        let (wait, _) = c.asynchronous.wait.take().unwrap();
        if wait.kind == WaitKind::Async {
            c.asynchronous.requests.remove(&wait.requests[0].tag.index);
        }
        let result = wait
            .destination
            .filter(|r| r.index != 0)
            .map(|destination| PendingResult {
                destination,
                ready_cycle: now,
                value: [word, 0, 0, 0],
                poisoned: false,
            });
        if let Some(w) = &result {
            c.memory.act.retain(|a| a.scalar != w.destination.index);
            c.publish(w);
        }
        c.pc = next;
        c.issue_at = now;
        c.issue = c.issue.wrapping_add(1);
        let core = &mut machine.cores[usize::from(id.core)];
        c.fetch = core.rom.get(&next).cloned();
        core.fetch_counts[0] = core.fetch_counts[0].wrapping_add(1);
        trace.push(machine.trace(id, TraceKind::WaitPublication { sequence: seq }));
        if let Some(w) = result {
            trace.push(machine.trace(id, TraceKind::Writeback(w)));
        }
    }
}
