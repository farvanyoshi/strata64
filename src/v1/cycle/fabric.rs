//! Ordered external transactions. The fabric commits only a validated event
//! batch. Wait latching and consumption run at separate core boundaries.
use super::*;
use crate::v1::{
    diagnostic::{ExternalProgress, ProgressUnit, TagIdentity, TagKind},
    execution::{
        EventKind, ExternalEvent, MailboxEntry, RequestKey, RequestOutcome, RequestState,
        ResponseSlot, WaitKind, WaitState,
    },
};
use std::collections::VecDeque;

const PAGE: usize = 4096;
const MAX_PAGES: usize = 64 * 1024 * 1024 / PAGE;

#[derive(Clone, Default)]
pub(super) struct Fabric {
    pages: BTreeMap<(AddressSpace, u64), Arc<[u8; PAGE]>>,
    pub mailbox: BTreeMap<ContextId, VecDeque<MailboxEntry>>,
}

impl Fabric {
    pub fn write(&mut self, data: &MemoryBytes) -> Result<()> {
        let mut offset = 0;
        while offset < data.bytes.len() {
            let address = data.base + offset as u64;
            let key = (data.space, address / PAGE as u64);
            if self.pages.len() == MAX_PAGES && !self.pages.contains_key(&key) {
                return Err("cycle simulator fabric memory budget exhausted".into());
            }
            let page = self.pages.entry(key).or_insert_with(|| Arc::new([0; PAGE]));
            let page_offset = address as usize % PAGE;
            let length = (PAGE - page_offset).min(data.bytes.len() - offset);
            Arc::make_mut(page)[page_offset..page_offset + length]
                .copy_from_slice(&data.bytes[offset..offset + length]);
            offset += length;
        }
        Ok(())
    }

    pub fn read(&self, space: AddressSpace, base: u64, bytes: usize, output: &mut Vec<u8>) {
        for offset in 0..bytes {
            let address = base + offset as u64;
            let key = (space, address / PAGE as u64);
            output.push(
                self.pages
                    .get(&key)
                    .map_or(0, |page| page[address as usize % PAGE]),
            );
        }
    }

    pub fn snapshot(&self, p: &MachineProfile) -> impl Iterator<Item = MemoryBytes> + '_ {
        let dram = p.dram_bytes();
        let shared = p.shared_bytes();
        self.pages.iter().map(move |(&(space, page), bytes)| {
            let base = page * PAGE as u64;
            let end = if space == AddressSpace::Dram {
                dram
            } else {
                shared
            };
            MemoryBytes {
                space,
                base,
                bytes: bytes[..(end - base).min(PAGE as u64) as usize].to_vec(),
            }
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct Port {
    pub requests: BTreeMap<u8, Request>,
    pub generations: [u128; 24],
    pub sequence: u128,
    pub wait_sequence: u128,
    pub wait: Option<Wait>,
}

#[derive(Clone)]
pub(super) struct Request {
    pub state: RequestState,
    pub target: Target,
    pub sources: BTreeMap<u8, provenance::Sources>,
}

#[derive(Clone)]
pub(super) enum Target {
    Empty,
    Denied(u64),
    Transfer(dma::Transfer),
    Cache(cache::Transaction),
    Word(dma::Address),
    Message(MailboxEntry),
}

#[derive(Clone)]
pub(super) struct Wait {
    pub state: WaitState,
    pub next: usize,
    pub failure: Option<ExternalProgress>,
    pub expired: bool,
    pub message: Option<MailboxEntry>,
    pub remaining_bytes: u64,
}

pub(super) enum Command {
    Submit(Request),
    Start(Wait),
}

pub(super) fn supports(op: Opcode) -> bool {
    use Opcode::*;
    matches!(
        op,
        LdgAsync
            | Stg
            | AmoAdd
            | AmoSwap
            | AmoCas
            | LdgWait
            | DmaWait
            | Fence
            | MboxSend
            | MboxRecv
    )
}

pub(super) fn evaluate(
    i: &Instruction,
    e: &Issue<'_>,
    packet: &mut IssuePacket,
) -> IssueResult<()> {
    use Opcode::*;
    if !e.context.memory.quiet() {
        return Err(Fault::new(
            Cause::Resource,
            "fabric command while speculative epoch is open",
        )
        .into());
    }
    let port = &e.context.port;
    let now = e.state.cycle;
    if matches!(i.opcode, LdgWait | DmaWait | Fence | MboxRecv) {
        let destination =
            matches!(i.opcode, LdgWait | MboxRecv).then(|| e.context.mapped(Bank::Scalar, i.rd));
        if let Some(r) = destination {
            e.ready(r)?;
        }
        let (kind, class, requests) = match i.opcode {
            LdgWait | DmaWait => {
                let dma = i.opcode == DmaWait;
                let index = if dma { 16 + i.rd } else { i.ra };
                let r = port
                    .requests
                    .get(&index)
                    .ok_or_else(|| Fault::new(Cause::Resource, "wait has no allocated tag"))?;
                (
                    if dma { WaitKind::Dma } else { WaitKind::Async },
                    usize::from(dma),
                    vec![r.state.key],
                )
            }
            MboxRecv => (WaitKind::Mailbox, 2, vec![]),
            _ => {
                let mut requests: Vec<_> = port.requests.values().map(|r| r.state.key).collect();
                requests.sort_by_key(|r| r.sequence);
                (WaitKind::Fence, 3, requests)
            }
        };
        let deadline = (e.core.mode & 1 != 0).then(|| now + u128::from(e.context.waits[class]));
        let sequence = port
            .wait_sequence
            .checked_add(1)
            .ok_or_else(|| Fault::new(Cause::Resource, "wait sequence exhausted"))?;
        let remaining_bytes = if kind == WaitKind::Dma {
            match &port.requests[&slot(requests[0])].target {
                Target::Transfer(transfer) if transfer.inbound => transfer.total(),
                Target::Cache(work) => work.publication(),
                _ => 0,
            }
        } else {
            0
        };
        packet.fabric.push(Command::Start(Wait {
            state: WaitState {
                sequence,
                kind,
                pc: e.bundle.pc,
                start: now,
                deadline,
                destination,
                requests,
                latched: None,
                publication_cycle: None,
            },
            next: e.bundle.end,
            failure: None,
            expired: false,
            message: None,
            remaining_bytes,
        }));
        return Ok(());
    }
    let raw = control::clean(e.scalar(i.ra)?)?;
    let mut operands = vec![raw];
    if i.opcode != LdgAsync {
        operands.push(control::clean(e.scalar(i.rb)?)?);
    }
    if let Descriptor::Expected(reg) = i.descriptor {
        operands.push(control::clean(e.scalar(reg)?)?);
    }
    let seq = port
        .sequence
        .checked_add(packet.fabric.len() as u128 + 1)
        .ok_or_else(|| Fault::new(Cause::Resource, "external request sequence exhausted"))?;
    let mut leases = Vec::new();
    let target = if i.opcode == MboxSend {
        let recipient = ContextId {
            core: (raw >> 2) as u8,
            thread: (raw & 3) as u8,
        };
        if raw >= u64::from(e.state.profile().cores()) * 4
            || !e.state.contexts.contains_key(&recipient)
        {
            return Err(Fault::at(Cause::Data, raw, "mailbox route is not enabled").into());
        }
        let release = ownership::release(e.state, e.id, recipient, operands[1]);
        if let Some(key) = release
            && (e
                .state
                .fabric
                .mailbox
                .values()
                .flatten()
                .any(|m| m.ownership_release == Some(key))
                || port.requests.values().any(
                    |r| matches!(&r.target, Target::Message(m) if m.ownership_release == Some(key)),
                )
                || packet.fabric.iter().any(|command| {
                    matches!(command, Command::Submit(r)
                if matches!(&r.target, Target::Message(m) if m.ownership_release == Some(key)))
                }))
        {
            return Err(Fault::new(
                Cause::Resource,
                "ownership release already has a pending delivery",
            )
            .into());
        }
        Target::Message(MailboxEntry {
            sender: e.id,
            recipient,
            sequence: seq,
            value: operands[1],
            ownership_release: release,
        })
    } else {
        if !raw.is_multiple_of(8) {
            return Err(Fault::at(Cause::Data, raw, "global word is not aligned").into());
        }
        let address = decode_global(e.state.profile(), raw, 8)?;
        let lease = address.lease(8, i.opcode != LdgAsync);
        if matches!(address.space, AddressSpace::Local(_)) {
            grant_remote(e, raw, &lease)?;
            leases.push(lease);
        }
        Target::Word(address)
    };
    submit(
        i,
        e,
        packet,
        (TagKind::Async, i.rd),
        operands,
        leases,
        target,
    )
}

pub(super) fn submit(
    i: &Instruction,
    e: &Issue<'_>,
    packet: &mut IssuePacket,
    (bank, index): (TagKind, u8),
    captured: Vec<u64>,
    leases: Vec<Lease>,
    target: Target,
) -> IssueResult<()> {
    let port = &e.context.port;
    let key_slot = index + if bank == TagKind::Dma { 16 } else { 0 };
    if port.requests.contains_key(&key_slot) || packet.fabric.iter().any(|effect| {
        matches!(effect, Command::Submit(r) if slot(r.state.key) == key_slot
            || leases.iter().any(|l| r.state.leases.iter().any(|other| memory::lease_conflict(l, other))))
    }) {
        return Err(Fault::new(Cause::Resource, "tag allocation conflicts with another request or lease").into());
    }
    let sequence = port
        .sequence
        .checked_add(packet.fabric.len() as u128 + 1)
        .ok_or_else(|| Fault::new(Cause::Resource, "fabric sequence exhausted"))?;
    let generation = port.generations[key_slot as usize]
        .checked_add(1)
        .ok_or_else(|| Fault::new(Cause::Resource, "fabric generation exhausted"))?;
    let tag = TagIdentity {
        bank,
        index,
        generation,
    };
    let unit = if matches!(&target, Target::Transfer(t) if t.blocks) {
        ProgressUnit::Blocks
    } else {
        ProgressUnit::Bytes
    };
    let now = e.state.cycle;
    let state = RequestState {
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
        leases,
        outcome: None,
        progress: ExternalProgress {
            tag,
            completed: 0,
            unit,
            irreversible: false,
        },
    };
    packet.fabric.push(Command::Submit(Request {
        state,
        target,
        sources: crate::v1::verify::memory::capture_registers(i)
            .into_iter()
            .filter_map(|n| {
                let sources = provenance::deps(e, Bank::Scalar, n);
                (!sources.is_empty()).then_some((n, sources))
            })
            .collect(),
    }));
    Ok(())
}

pub(super) fn decode_global(p: &MachineProfile, raw: u64, bytes: u64) -> IssueResult<dma::Address> {
    let (space, offset, cap) = match raw >> 60 {
        0 => (AddressSpace::Dram, raw & ((1 << 60) - 1), p.dram_bytes()),
        1 => (
            AddressSpace::Shared,
            raw & ((1 << 60) - 1),
            p.shared_bytes(),
        ),
        2 if ((raw >> 48) & 4095) < u64::from(p.cores()) && (raw >> 32) & 0x3fff == 0 => (
            AddressSpace::Local(((raw >> 48) & 4095) as u8),
            raw & 0xffff_ffff,
            p.local_bytes().min(1 << 32),
        ),
        _ => return Err(Fault::at(Cause::Data, raw, "invalid global address region").into()),
    };
    if bytes > cap || offset > cap - bytes {
        return Err(Fault::at(Cause::Data, raw, "global range exceeds region capacity").into());
    }
    Ok(dma::Address { space, offset })
}

pub(super) fn grant_remote(e: &Issue<'_>, raw: u64, lease: &Lease) -> IssueResult<()> {
    if matches!(lease.space, AddressSpace::Local(_)) {
        if (raw >> 46) & 3 != u64::from(e.id.thread) {
            return Err(Fault::at(
                Cause::Resource,
                raw,
                "remote-local pointer names another owner",
            )
            .into());
        }
        memory::local_permit(e, lease, true)?;
    }
    Ok(())
}

pub(super) fn slot(key: RequestKey) -> u8 {
    key.tag.index + if key.tag.bank == TagKind::Dma { 16 } else { 0 }
}

pub(super) fn complete_empty(m: &mut Machine) {
    for request in m
        .contexts
        .values_mut()
        .flat_map(|c| c.user_mut().port.requests.values_mut())
    {
        if request.state.ready <= m.cycle
            && request.state.outcome.is_none()
            && matches!(request.target, Target::Empty)
        {
            request.state.outcome = Some(RequestOutcome::Success(vec![]));
        }
    }
}

pub(super) fn slots(m: &Machine) -> Vec<ResponseSlot> {
    m.contexts
        .values()
        .flat_map(|c| c.user().port.requests.values())
        .filter(|r| r.state.outcome.is_none() && !matches!(r.target, Target::Empty))
        .map(|r| {
            let (min, max, chunk, unit, atomic) = match &r.target {
                Target::Transfer(t) if t.inbound => {
                    (0, t.units(t.total()), 0, r.state.progress.unit, false)
                }
                Target::Transfer(t) => (
                    t.written,
                    t.total(),
                    t.next_chunk(),
                    ProgressUnit::Bytes,
                    false,
                ),
                Target::Cache(work) => (
                    work.written,
                    work.total(),
                    if work.written < work.output() { 32 } else { 0 },
                    ProgressUnit::Bytes,
                    false,
                ),
                Target::Message(_) => (0, 8, 0, ProgressUnit::Bytes, true),
                _ => (0, 0, 0, ProgressUnit::Bytes, true),
            };
            ResponseSlot {
                key: r.state.key,
                earliest: r.state.ready,
                success_bytes: 0,
                minimum_confirmed: min,
                maximum_confirmed: max,
                unit,
                error_allowed: true,
                atomic_progress: atomic,
                chunk_limit: chunk,
            }
        })
        .collect()
}
pub(super) fn events(
    m: &mut Machine,
    events: &[ExternalEvent],
    trace: &mut Vec<TraceRecord>,
) -> Result<()> {
    for event in events {
        let id = match &event.kind {
            EventKind::InterruptLevel { context, .. } => *context,
            EventKind::Response { request, .. } | EventKind::Progress { request, .. } => {
                request.context
            }
        };
        trace.push(m.trace(id, TraceKind::External(event.clone())));
        match &event.kind {
            EventKind::InterruptLevel {
                context,
                line,
                high,
            } => {
                let c = m
                    .contexts
                    .get_mut(context)
                    .ok_or("external IRQ context missing")?;
                let bit = 1u16 << line;
                if *high {
                    c.irq_levels |= bit;
                    c.irq_pending |= bit;
                } else {
                    c.irq_levels &= !bit;
                }
            }
            EventKind::Response { request, outcome } => respond(m, *request, outcome, trace)?,
            EventKind::Progress { request, confirmed } => progress(m, *request, *confirmed, trace)?,
        }
    }
    Ok(())
}

fn respond(
    m: &mut Machine,
    key: RequestKey,
    outcome: &RequestOutcome,
    trace: &mut Vec<TraceRecord>,
) -> Result<()> {
    let mut first = eligible(m, key)?;
    let mut progress = first.state.progress;
    let (success, error) = match outcome {
        RequestOutcome::Success(bytes) if bytes.is_empty() => (true, 0),
        RequestOutcome::Error { confirmed } => (false, *confirmed),
        _ => return Err("functional memory payload comes from the simulated fabric".into()),
    };
    let mut result = 0u64;
    match &mut first.target {
        Target::Word(address) => {
            if error != 0 {
                return Err("global word error cannot report a committed effect".into());
            }
            if success {
                let mut word = Vec::with_capacity(8);
                m.read_bytes(*address, 8, &mut word);
                let old = u64::from_le_bytes(word.try_into().unwrap());
                let op = first.state.opcode;
                let operands = &first.state.captured;
                let replacement = match op {
                    Opcode::LdgAsync => None,
                    Opcode::Stg | Opcode::AmoSwap => Some(operands[1]),
                    Opcode::AmoAdd => Some(old.wrapping_add(operands[1])),
                    Opcode::AmoCas => (old == operands[2]).then_some(operands[1]),
                    _ => unreachable!("word fabric opcode"),
                };
                if let Some(value) = replacement {
                    m.write_bytes(key.context, *address, value.to_le_bytes().to_vec(), trace)?;
                }
                result = if op == Opcode::Stg { 0 } else { old };
                progress.completed = 8;
                progress.irreversible = replacement.is_some();
            }
        }
        Target::Cache(work) => {
            if success {
                let remaining = work.output() - work.written;
                if remaining != 0 {
                    work.chunk(m, key.context, remaining, trace)?;
                    progress.irreversible = true;
                }
                work.capture_fill(m);
                progress.completed = work.total();
                service_arriving(m, key);
            } else if error != work.written {
                return Err("cache response disagrees with its committed writeback prefix".into());
            }
            first.state.progress = progress;
            first.state.outcome = Some(if success {
                RequestOutcome::Success(vec![])
            } else {
                outcome.clone()
            });
            m.contexts
                .get_mut(&key.context)
                .unwrap()
                .user_mut()
                .port
                .requests
                .insert(slot(key), first);
            return Ok(());
        }
        Target::Denied(_) => {
            if error != 0 {
                return Err("denied receiver cannot confirm progress".into());
            }
            first.state.outcome = Some(RequestOutcome::Error { confirmed: 0 });
            m.contexts
                .get_mut(&key.context)
                .unwrap()
                .user_mut()
                .port
                .requests
                .insert(slot(key), first);
            return Ok(());
        }
        Target::Empty => return Err("zero-work DMA has no external response".into()),
        Target::Transfer(t) => {
            let mut failed = !success;
            if success && t.inbound {
                failed = !t.receive(m);
                if !failed {
                    progress.completed = t.units(t.total());
                    service_arriving(m, key);
                }
            } else if success {
                let remaining = t.total() - t.written;
                if remaining != 0 {
                    failed = !t.chunk(m, key.context, remaining, trace)?;
                    progress.irreversible |= !failed;
                }
                progress.completed = t.units(t.written);
            } else if error != t.written {
                return Err("terminal DMA error must preserve exact committed prefix".into());
            }
            first.state.progress = progress;
            first.state.outcome = Some(if failed {
                RequestOutcome::Error {
                    confirmed: progress.completed,
                }
            } else {
                RequestOutcome::Success(vec![])
            });
            m.contexts
                .get_mut(&key.context)
                .unwrap()
                .user_mut()
                .port
                .requests
                .insert(slot(key), first);
            return Ok(());
        }
        Target::Message(message) => {
            if !matches!(error, 0 | 8) {
                return Err("mailbox delivery is atomic".into());
            }
            if success || error == 8 {
                let depth = usize::from(m.profile().mailbox_depth);
                let fifo = m
                    .fabric
                    .mailbox
                    .get_mut(&message.recipient)
                    .ok_or("mailbox destination is absent")?;
                if fifo.len() >= depth {
                    return Err("mailbox is full at the external boundary".into());
                }
                fifo.push_back(message.clone());
                progress.completed = 8;
                progress.irreversible = true;
            }
        }
    }
    let state = &mut m
        .contexts
        .get_mut(&key.context)
        .unwrap()
        .user_mut()
        .port
        .requests
        .get_mut(&slot(key))
        .unwrap()
        .state;
    state.progress = progress;
    state.outcome = Some(if success {
        RequestOutcome::Success(result.to_le_bytes().to_vec())
    } else {
        outcome.clone()
    });
    Ok(())
}

fn service_arriving(m: &mut Machine, key: RequestKey) {
    let available = &mut m.cores[key.context.core as usize].dma_available;
    if let Some(wait) = &mut m
        .contexts
        .get_mut(&key.context)
        .unwrap()
        .user_mut()
        .port
        .wait
        && wait.state.requests.first() == Some(&key)
        && wait.state.kind == WaitKind::Dma
    {
        let bytes = wait.remaining_bytes.min(*available);
        *available -= bytes;
        wait.remaining_bytes -= bytes;
    }
}

fn eligible(m: &Machine, key: RequestKey) -> Result<Request> {
    let first = m
        .contexts
        .get(&key.context)
        .ok_or("response context is absent")?
        .user()
        .port
        .requests
        .values()
        .filter(|r| r.state.outcome.is_none())
        .min_by_key(|r| r.state.key.sequence)
        .ok_or("response context has no pending request")?;
    if first.state.key != key || first.state.ready > m.cycle {
        return Err("response is stale, too early or out of request order".into());
    }
    Ok(first.clone())
}

fn progress(
    m: &mut Machine,
    key: RequestKey,
    confirmed: u64,
    trace: &mut Vec<TraceRecord>,
) -> Result<()> {
    let mut request = eligible(m, key)?;
    request.state.progress.completed = match &mut request.target {
        Target::Transfer(transfer) if !transfer.inbound => {
            let next = transfer.next_chunk();
            if next == 0 || confirmed != transfer.written + next {
                return Err("progress must confirm the next complete DMA chunk".into());
            }
            if !transfer.chunk(m, key.context, next, trace)? {
                return Err("invalid DMA list entry must terminate with a tag error".into());
            }
            transfer.units(transfer.written)
        }
        Target::Cache(work) => {
            let next = (work.output() - work.written).min(32);
            if next == 0 || confirmed != work.written + next {
                return Err("progress must confirm the next complete cache chunk".into());
            }
            work.chunk(m, key.context, next, trace)?;
            work.written
        }
        _ => return Err("progress requires outbound DMA or a dirty cache writeback".into()),
    };
    request.state.progress.irreversible = true;
    m.contexts
        .get_mut(&key.context)
        .unwrap()
        .user_mut()
        .port
        .requests
        .insert(slot(key), request);
    Ok(())
}

pub(super) fn latch(m: &mut Machine) {
    let now = m.cycle;
    for (&id, active) in &mut m.contexts {
        let c = active.user_mut();
        let Some(wait) = &mut c.port.wait else {
            continue;
        };
        if now <= wait.state.start
            || wait.state.deadline.is_some_and(|at| now < at)
            || wait.expired
            || wait.state.latched.is_some()
        {
            continue;
        }
        if wait.state.requests.iter().any(|key| {
            !c.port
                .requests
                .get(&slot(*key))
                .is_some_and(|r| r.state.key == *key)
        }) {
            continue;
        }
        let mut word = 0u64;
        let mut ready = wait.remaining_bytes == 0;
        if wait.state.kind == WaitKind::Mailbox {
            wait.message = m.fabric.mailbox[&id].front().cloned();
            ready = wait.message.is_some();
            word = wait.message.as_ref().map_or(0, |m| m.value);
        } else {
            for key in &wait.state.requests {
                let request = &c.port.requests[&slot(*key)].state;
                match &request.outcome {
                    Some(error @ RequestOutcome::Error { .. }) => {
                        wait.failure = Some(request.progress);
                        wait.state.latched = Some(error.clone());
                        break;
                    }
                    Some(RequestOutcome::Success(bytes)) if wait.state.kind == WaitKind::Async => {
                        word = u64::from_le_bytes(bytes.as_slice().try_into().unwrap());
                    }
                    Some(RequestOutcome::Success(_)) => {}
                    None => ready = false,
                }
            }
        }
        if wait.failure.is_none() && ready {
            wait.state.latched = Some(RequestOutcome::Success(word.to_le_bytes().to_vec()));
        } else if wait.failure.is_none() {
            wait.expired = wait.state.deadline.is_some();
        }
    }
}

pub(super) fn publish(m: &mut Machine, trace: &mut Vec<TraceRecord>) {
    let now = m.cycle;
    let ids: Vec<_> = m.contexts.keys().copied().collect();
    for id in ids {
        let c = m.contexts.get_mut(&id).unwrap();
        if c.fault.is_some() {
            continue;
        }
        let Some(wait) = &mut c.port.wait else {
            continue;
        };
        if wait.expired || wait.failure.is_some() {
            wait.state.publication_cycle = Some(now);
            let external = wait.failure;
            let cause = if wait.expired {
                Cause::Deadline
            } else {
                Cause::External
            };
            m.fault_with_progress(
                id,
                Fault::new(cause, "explicit wait failed"),
                external,
                trace,
            );
            continue;
        }
        let Some(RequestOutcome::Success(result)) = &wait.state.latched else {
            continue;
        };
        let value = u64::from_le_bytes(result.as_slice().try_into().unwrap());
        let wait = c.port.wait.take().unwrap();
        if wait.state.kind == WaitKind::Async {
            c.port.requests.remove(&slot(wait.state.requests[0]));
        } else if wait.state.kind == WaitKind::Dma {
            let key = wait.state.requests[0];
            let request = c.port.requests.remove(&slot(key)).unwrap();
            match request.target {
                Target::Transfer(transfer) if transfer.inbound => {
                    transfer.publish(m, key, request.state.captured[1], trace)
                }
                Target::Cache(work) => work.publish(m, id, trace),
                _ => {}
            }
            ownership::consumed(m, key);
        } else if wait.state.kind == WaitKind::Mailbox {
            let actual = m.fabric.mailbox.get_mut(&id).unwrap().pop_front();
            debug_assert_eq!(actual, wait.message);
            ownership::acquire(m, &actual.expect("latched FIFO head"));
        }
        let c = m.contexts.get_mut(&id).unwrap();
        let writeback = wait
            .state
            .destination
            .filter(|r| !r.constant())
            .map(|destination| PendingResult {
                destination,
                value: [value, 0, 0, 0],
                poisoned: false,
                ready_cycle: now,
            });
        if let Some(result) = &writeback {
            c.memory.forget_act(result.destination.index);
            c.memory
                .ledger
                .assign(result.destination, Default::default());
            c.forget_scalar(result.destination.index);
            c.writeback(result);
        }
        c.retire_origins();
        c.pc = wait.next;
        c.entry = crate::v1::verify::entry::EntryKind::ControlFlow;
        c.issues = c.issues.wrapping_add(1);
        let core = &mut m.cores[id.core as usize];
        let permits = &m.installed.permissions()[id.core as usize];
        c.fetch = FetchLatch {
            ready: now,
            bundle: core.code.bundle(
                c.pc,
                permits,
                m.installed.approval().profile().max_syllables,
            ),
        };
        core.count_fetch(0);
        trace.push(m.trace(
            id,
            TraceKind::WaitPublication {
                sequence: wait.state.sequence,
            },
        ));
        if let Some(w) = writeback {
            trace.push(m.trace(id, TraceKind::Writeback(w)));
        }
    }
}
