//! Explicit fabric responses and consuming wait boundaries.
use super::*;
use crate::v1::{
    Descriptor,
    diagnostic::{ExternalProgress, ProgressUnit, TagIdentity, TagKind},
    execution::MailboxEntry,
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
    pub requests: BTreeMap<u8, LiveRequest>,
    pub generations: [u128; 24],
    pub next: u128,
    pub wait: Option<Wait>,
    pub next_wait: u128,
}

#[derive(Clone)]
pub(super) struct Wait {
    pub state: WaitState,
    pub next: usize,
    pub expired: bool,
    pub failure: Option<RequestKey>,
    pub message: Option<MailboxEntry>,
    pub service: u64,
}
impl Wait {
    pub fn new(state: WaitState, next: usize, c: &Context) -> Self {
        let service = if state.kind == WaitKind::Dma {
            c.asynchronous.requests[&slot_index(TagKind::Dma, state.requests[0].tag.index)]
                .work
                .publication_bytes()
        } else {
            0
        };
        Self {
            state,
            next,
            expired: false,
            failure: None,
            message: None,
            service,
        }
    }
}
#[derive(Clone)]
pub(super) struct LiveRequest {
    pub state: RequestState,
    pub work: Work,
    pub cache_reservation: Option<cache::Reservation>,
    pub dependencies: BTreeMap<u8, provenance::Dependencies>,
}

#[derive(Clone)]
pub(super) enum Work {
    Empty,
    Denied,
    Word(dma::Address),
    Send(MailboxEntry),
    Transfer(dma::Transfer),
    Cache(cache::Work),
}
impl Work {
    pub fn publication_bytes(&self) -> u64 {
        match self {
            Self::Transfer(t) if t.inbound => t.total(),
            Self::Cache(w) => w.fill.as_ref().map_or(0, |(_, _, _, t)| t.total()),
            _ => 0,
        }
    }
    fn progress(&self) -> (u64, u64, bool) {
        match self {
            Self::Empty | Self::Denied | Self::Word(_) => (0, 0, true),
            Self::Send(_) => (8, 0, true),
            Self::Transfer(t) => {
                let chunk = if t.inbound { 0 } else { dma::next_chunk(t) };
                (
                    if t.inbound {
                        t.confirmed(t.total())
                    } else {
                        t.total()
                    },
                    chunk,
                    false,
                )
            }
            Self::Cache(w) => (
                w.total(),
                if w.written < w.write_bytes() { 32 } else { 0 },
                false,
            ),
        }
    }
}

pub(super) enum Effect {
    Request(Box<LiveRequest>),
    Wait(WaitState, usize),
}

pub(super) fn slot_index(bank: TagKind, index: u8) -> u8 {
    index + if bank == TagKind::Dma { 16 } else { 0 }
}

pub(super) fn supports(i: &Instruction) -> bool {
    use Opcode::*;
    matches!(
        i.opcode,
        LdgAsync
            | Stg
            | AmoAdd
            | AmoCas
            | AmoSwap
            | LdgWait
            | Fence
            | DmaWait
            | MboxSend
            | MboxRecv
    ) || dma::supports(i)
}

pub(super) fn allocate(
    i: &Instruction,
    e: &Issue<'_>,
    out: &mut Changes,
    index: u8,
    captured: Vec<u64>,
    leases: Vec<Lease>,
    work: Work,
) -> Issued<()> {
    let c = e.context;
    let bank = if dma::supports(i) || matches!(i.opcode, Opcode::ScFill | Opcode::ScFlush) {
        TagKind::Dma
    } else {
        TagKind::Async
    };
    let profile = e.machine.installed.approval().profile();
    if index
        >= match bank {
            TagKind::Dma => profile.dma_tags,
            TagKind::Async => profile.async_tags,
        }
    {
        return Err(Problem::new(
            Cause::Resource,
            "request tag exceeds the machine profile",
        ));
    }
    let slot = slot_index(bank, index);
    if c.asynchronous.requests.contains_key(&slot)
        || out.fabric.iter().any(|effect| {
            matches!(effect, Effect::Request(r)
                if r.state.key.tag.bank == bank && r.state.key.tag.index == index)
        })
    {
        return Err(Problem::new(
            Cause::Resource,
            "request tag is still allocated",
        ));
    }
    if leases.iter().any(|l| {
        out.memory_claims
            .iter()
            .any(|prior| ownership::conflict(prior, l))
    }) {
        return Err(Problem::new(
            Cause::Resource,
            "new request lease conflicts with another bundle operation",
        ));
    }
    out.memory_claims.extend(leases.iter().cloned());
    let sequence = c
        .asynchronous
        .next
        .checked_add(1 + out.fabric.len() as u128)
        .ok_or_else(|| Problem::new(Cause::Resource, "request sequence exhausted"))?;
    let generation = c.asynchronous.generations[usize::from(slot)]
        .checked_add(1)
        .ok_or_else(|| Problem::new(Cause::Resource, "tag generation exhausted"))?;
    let tag = TagIdentity {
        bank,
        index,
        generation,
    };
    let now = e.machine.cycle;
    let unit = match &work {
        Work::Transfer(t) => t.units(),
        _ => ProgressUnit::Bytes,
    };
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
    out.fabric.push(Effect::Request(Box::new(LiveRequest {
        state,
        work,
        cache_reservation: None,
        dependencies: BTreeMap::new(),
    })));
    Ok(())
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
    if dma::supports(i) {
        return dma::evaluate(i, e, out);
    }
    let now = e.machine.cycle;
    if matches!(i.opcode, LdgWait | DmaWait | Fence | MboxRecv) {
        let scalar_dest =
            matches!(i.opcode, LdgWait | MboxRecv).then(|| c.physical(Bank::Scalar, i.rd));
        if let Some(dest) = scalar_dest {
            c.ready(dest)?;
        }
        let (kind, requests, class) = match i.opcode {
            LdgWait | DmaWait => {
                let dma = i.opcode == DmaWait;
                let slot = slot_index(
                    if dma { TagKind::Dma } else { TagKind::Async },
                    if dma { i.rd } else { i.ra },
                );
                let r = c
                    .asynchronous
                    .requests
                    .get(&slot)
                    .ok_or_else(|| Problem::new(Cause::Resource, "wait names a free tag"))?;
                (
                    if dma { WaitKind::Dma } else { WaitKind::Async },
                    vec![r.state.key],
                    usize::from(dma),
                )
            }
            MboxRecv => (WaitKind::Mailbox, vec![], 2),
            _ => {
                let mut keys: Vec<_> = c
                    .asynchronous
                    .requests
                    .values()
                    .map(|r| r.state.key)
                    .collect();
                keys.sort_by_key(|k| k.sequence);
                (WaitKind::Fence, keys, 3)
            }
        };
        let deadline = (e.core.mode & 1 != 0).then(|| now + u128::from(c.waits[class]));
        out.fabric.push(Effect::Wait(
            WaitState {
                sequence: c.asynchronous.next_wait + 1,
                kind,
                pc: e.bundle.pc,
                start: now,
                deadline,
                destination: scalar_dest,
                requests,
                latched: None,
                publication_cycle: None,
            },
            e.bundle.end,
        ));
        return Ok(());
    }

    let raw = control::clean(c.word(i.ra)?)?;
    let data = if i.opcode != LdgAsync {
        Some(control::clean(c.word(i.rb)?)?)
    } else {
        None
    };
    let expected = if let Descriptor::Expected(reg) = i.descriptor {
        Some(control::clean(c.word(reg)?)?)
    } else {
        None
    };
    let captured = std::iter::once(raw).chain(data).chain(expected).collect();
    if i.opcode == MboxSend {
        if raw >= u64::from(e.machine.installed.approval().profile().cores()) * 4 {
            return Err(Problem::at(Cause::Data, raw, "invalid mailbox route"));
        }
        let to = ContextId {
            core: (raw / 4) as u8,
            thread: (raw % 4) as u8,
        };
        let value = data.unwrap();
        let release = ownership::release(e.machine, e.id, to, value);
        if let Some(key) = release
            && (e
                .machine
                .mailboxes
                .values()
                .flatten()
                .any(|m| m.ownership_release == Some(key))
                || c.asynchronous
                    .requests
                    .values()
                    .any(|r| matches!(&r.work,Work::Send(m) if m.ownership_release==Some(key)))
                || out.fabric.iter().any(|effect| {
                    matches!(effect, Effect::Request(r)
                        if matches!(&r.work, Work::Send(m) if m.ownership_release == Some(key)))
                }))
        {
            return Err(Problem::new(
                Cause::Resource,
                "ownership release already has a send",
            ));
        }
        let message = MailboxEntry {
            sender: e.id,
            recipient: to,
            sequence: c.asynchronous.next + 1 + out.fabric.len() as u128,
            value,
            ownership_release: release,
        };
        return allocate(i, e, out, i.rd, captured, vec![], Work::Send(message));
    }
    if !raw.is_multiple_of(8) {
        return Err(Problem::at(Cause::Data, raw, "misaligned global word"));
    }
    let write = i.opcode != LdgAsync;
    let address = global(e, raw, 8, write)?;
    let leases = if matches!(address.space, AddressSpace::Local(_)) {
        vec![address.lease(8, write)]
    } else {
        vec![]
    };
    allocate(i, e, out, i.rd, captured, leases, Work::Word(address))
}

pub(super) fn decode_global(machine: &Machine, raw: u64, bytes: u64) -> Issued<dma::Address> {
    let p = machine.installed.approval().profile();
    let (space, base, capacity) = match raw >> 60 {
        0 => (AddressSpace::Dram, raw & REGION_OFFSET, p.dram_bytes()),
        1 => (AddressSpace::Shared, raw & REGION_OFFSET, p.shared_bytes()),
        2 if (raw >> 48) & 0xfff < u64::from(p.cores()) && (raw >> 32) & 0x3fff == 0 => (
            AddressSpace::Local(((raw >> 48) & 0xfff) as u8),
            raw & 0xffff_ffff,
            p.local_bytes().min(1 << 32),
        ),
        _ => {
            return Err(Problem::at(
                Cause::Data,
                raw,
                "invalid global region or remote-local address",
            ));
        }
    };
    if base.checked_add(bytes).is_none_or(|end| end > capacity) {
        return Err(Problem::at(
            Cause::Data,
            raw,
            "global range crosses the physical region",
        ));
    }
    Ok(dma::Address { space, base })
}

pub(super) fn global(e: &Issue<'_>, raw: u64, bytes: u64, write: bool) -> Issued<dma::Address> {
    let address = decode_global(e.machine, raw, bytes)?;
    grant_remote(e, raw, &address.lease(bytes, write))?;
    Ok(address)
}

pub(super) fn grant_remote(e: &Issue<'_>, raw: u64, access: &Lease) -> Issued<()> {
    if matches!(access.space, AddressSpace::Local(_)) {
        if (raw >> 46) & 3 != u64::from(e.id.thread) {
            return Err(Problem::at(
                Cause::Resource,
                raw,
                "remote-local pointer does not name the issuing owner thread",
            ));
        }
        ownership::permit(e.machine, e.id, access, true, false)?;
    }
    Ok(())
}

pub(super) fn check_local(e: &Issue<'_>, lease: &Lease, remote: bool, cache: bool) -> Issued<()> {
    if lease
        .base
        .checked_add(lease.bytes)
        .is_none_or(|end| end > e.machine.installed.approval().profile().local_bytes())
    {
        return Err(Problem::at(
            Cause::Data,
            lease.base,
            "local DMA extent exceeds physical store",
        ));
    }
    ownership::permit(e.machine, e.id, lease, remote, cache)
}

pub(super) fn read(machine: &Machine, address: dma::Address, bytes: usize) -> Vec<u8> {
    match address.space {
        AddressSpace::Local(core) => machine.cores[usize::from(core)].local
            [address.base as usize..address.base as usize + bytes]
            .to_vec(),
        _ => machine.fabric.read(address.space, address.base, bytes),
    }
}

pub(super) fn write(
    machine: &mut Machine,
    id: ContextId,
    address: dma::Address,
    bytes: &[u8],
    trace: &mut Vec<TraceRecord>,
) -> Result<()> {
    match address.space {
        AddressSpace::Local(core) => {
            let store = memory::Store::new(address.base as usize, bytes.to_vec());
            machine.publish_store(id, core, &store, trace);
        }
        _ => {
            let m = MemoryBytes {
                space: address.space,
                base: address.base,
                bytes: bytes.to_vec(),
            };
            machine.fabric.seed(&m)?;
            trace.push(machine.trace(id, TraceKind::Publication(m)));
        }
    }
    Ok(())
}

pub(super) fn slots(machine: &Machine) -> Vec<ResponseSlot> {
    machine
        .contexts
        .values()
        .flat_map(|c| c.user().asynchronous.requests.values())
        .filter(|r| r.state.outcome.is_none() && !matches!(r.work, Work::Empty))
        .map(|r| {
            let (maximum_confirmed, chunk_limit, atomic_progress) = r.work.progress();
            ResponseSlot {
                key: r.state.key,
                earliest: r.state.ready,
                success_bytes: 0,
                minimum_confirmed: match &r.work {
                    Work::Transfer(t) if !t.inbound => t.written,
                    _ => r.state.progress.completed,
                },
                maximum_confirmed,
                unit: if matches!(&r.work,Work::Transfer(t) if !t.inbound) {
                    ProgressUnit::Bytes
                } else {
                    r.state.progress.unit
                },
                error_allowed: true,
                atomic_progress,
                chunk_limit,
            }
        })
        .collect()
}

pub(super) fn complete_empty(machine: &mut Machine) {
    for r in machine
        .contexts
        .values_mut()
        .flat_map(|c| c.user_async_mut().requests.values_mut())
    {
        if r.state.ready <= machine.cycle
            && r.state.outcome.is_none()
            && matches!(r.work, Work::Empty)
        {
            r.state.outcome = Some(RequestOutcome::Success(vec![]));
        }
    }
}

pub(super) fn apply(
    machine: &mut Machine,
    events: &[ExternalEvent],
    trace: &mut Vec<TraceRecord>,
) -> Result<()> {
    let mut last = None;
    for event in events {
        let (id, order, key) = match event.kind {
            EventKind::Progress { request, .. } => (
                request.context,
                (0, request.context, request.sequence, 0),
                Some(request),
            ),
            EventKind::Response { request, .. } => (
                request.context,
                (0, request.context, request.sequence, 1),
                Some(request),
            ),
            EventKind::InterruptLevel { context, line, .. } => {
                (context, (1, context, u128::from(line), 0), None)
            }
        };
        if event.cycle != machine.cycle || last.is_some_and(|old| old >= order) {
            return Err("external events are outside their boundary or out of order".into());
        }
        last = Some(order);
        if let EventKind::InterruptLevel { line, high, .. } = event.kind {
            if line >= machine.installed.approval().profile().interrupt_lines {
                return Err("interrupt line outside profile".into());
            }
            let c = machine
                .contexts
                .get_mut(&id)
                .ok_or("interrupt context is not enabled")?;
            let bit = 1 << line;
            if high {
                c.trap.levels |= bit;
                c.trap.pending |= bit;
            } else {
                c.trap.levels &= !bit;
            }
            trace.push(machine.trace(id, TraceKind::External(event.clone())));
            continue;
        }
        let key = key.unwrap();
        let slot = slot_index(key.tag.bank, key.tag.index);
        let c = machine
            .contexts
            .get(&key.context)
            .ok_or("fabric request context is absent")?
            .user();
        let first = c
            .asynchronous
            .requests
            .values()
            .filter(|r| r.state.outcome.is_none())
            .min_by_key(|r| r.state.key.sequence);
        if !first.is_some_and(|r| r.state.key == key && r.state.ready <= machine.cycle) {
            return Err("fabric request is stale, too early or out of order".into());
        }
        let mut request = machine
            .contexts
            .get_mut(&key.context)
            .unwrap()
            .user_async_mut()
            .requests
            .remove(&slot)
            .unwrap();
        trace.push(machine.trace(key.context, TraceKind::External(event.clone())));
        match &event.kind {
            EventKind::Progress { confirmed, .. } => {
                advance(&mut request, *confirmed, machine, trace)?
            }
            EventKind::Response { outcome, .. } => respond(&mut request, outcome, machine, trace)?,
            EventKind::InterruptLevel { .. } => unreachable!(),
        }
        machine
            .contexts
            .get_mut(&key.context)
            .unwrap()
            .user_async_mut()
            .requests
            .insert(slot, request);
    }
    Ok(())
}

fn advance(
    request: &mut LiveRequest,
    confirmed: u64,
    machine: &mut Machine,
    trace: &mut Vec<TraceRecord>,
) -> Result<()> {
    let id = request.state.key.context;
    match &mut request.work {
        Work::Transfer(t) if !t.inbound => {
            let bytes = dma::next_chunk(t);
            let next = t.written + bytes;
            if bytes == 0 || confirmed != next {
                return Err(
                    "DMA progress must report the exact byte cursor of the next chunk".into(),
                );
            }
            if !dma::advance(t, machine, id, bytes, trace)? {
                return Err("invalid DMA list entry must terminate through a tag error".into());
            }
        }
        Work::Cache(w) if w.written < w.write_bytes() => {
            let count = (w.line - w.written % w.line).min(32);
            if confirmed != w.written + count {
                return Err("cache progress must confirm the next exact dirty chunk".into());
            }
            w.advance(machine, id, count, trace)?;
        }
        _ => return Err("request cannot advance external write progress".into()),
    }
    request.state.progress.completed = match &request.work {
        Work::Transfer(t) => t.confirmed(t.written),
        _ => confirmed,
    };
    request.state.progress.irreversible = true;
    Ok(())
}

fn respond(
    r: &mut LiveRequest,
    outcome: &RequestOutcome,
    machine: &mut Machine,
    trace: &mut Vec<TraceRecord>,
) -> Result<()> {
    use Opcode::*;
    let id = r.state.key.context;
    let success = matches!(outcome,RequestOutcome::Success(bytes) if bytes.is_empty());
    if let RequestOutcome::Success(bytes) = outcome
        && !bytes.is_empty()
    {
        return Err("functional response data is computed by the interpreter".into());
    }
    let error = match outcome {
        RequestOutcome::Error { confirmed } => Some(*confirmed),
        _ => None,
    };
    let mut value = 0;
    let mut completed = r.state.progress.completed;
    let mut irreversible = r.state.progress.irreversible;
    let mut failed = error.is_some();
    match &mut r.work {
        Work::Empty => return Err("zero-work request completes locally".into()),
        Work::Denied => {
            if error.is_some_and(|confirmed| confirmed != 0) {
                return Err("a denied DMA grant cannot confirm progress".into());
            }
            failed = true;
        }
        Work::Word(address) => {
            if success {
                let old = u64::from_le_bytes(read(machine, *address, 8).try_into().unwrap());
                let update = match r.state.opcode {
                    LdgAsync => None,
                    Stg | AmoSwap => Some(r.state.captured[1]),
                    AmoAdd => Some(old.wrapping_add(r.state.captured[1])),
                    AmoCas => (old == r.state.captured[2]).then_some(r.state.captured[1]),
                    _ => unreachable!(),
                };
                if let Some(data) = update {
                    write(machine, id, *address, &data.to_le_bytes(), trace)?;
                }
                value = if r.state.opcode == Stg { 0 } else { old };
                completed = 8;
                irreversible = update.is_some();
            } else if error != Some(0) {
                return Err("scalar request errors confirm zero bytes".into());
            }
        }
        Work::Send(message) => {
            if success || error == Some(8) {
                let depth = usize::from(machine.installed.approval().profile().mailbox_depth);
                let queue = machine
                    .mailboxes
                    .get_mut(&message.recipient)
                    .ok_or("mailbox route absent")?;
                if queue.len() >= depth {
                    return Err("mailbox is full at the requested fabric event".into());
                }
                queue.push_back(message.clone());
                completed = 8;
                irreversible = true;
            } else if error != Some(0) {
                return Err("mailbox error progress must be zero or eight bytes".into());
            }
        }
        Work::Transfer(t) => {
            if success && t.inbound {
                t.staged = t.read_all(machine);
                if t.staged.is_none() {
                    failed = true;
                } else {
                    completed = t.confirmed(t.total());
                }
            } else if success {
                // A terminal response can supply the last (or only) chunk.
                let remaining = t.total() - t.written;
                if remaining != 0 {
                    if remaining > dma::next_chunk(t) {
                        return Err("outbound DMA success needs the preceding chunk events".into());
                    }
                    if dma::advance(t, machine, id, remaining, trace)? {
                        irreversible = true;
                    } else {
                        failed = true;
                    }
                }
                completed = t.confirmed(t.written);
            } else if error != Some(t.written) {
                return Err("DMA error progress disagrees with the committed byte prefix".into());
            }
        }
        Work::Cache(w) => {
            if success {
                if w.written < w.write_bytes() {
                    let remaining = w.write_bytes() - w.written;
                    if remaining > 32 {
                        return Err("cache response requires earlier dirty writeback chunks".into());
                    }
                    w.advance(machine, id, remaining, trace)?;
                    irreversible = true;
                }
                if let Some((_, _, _, t)) = &mut w.fill {
                    t.staged = t.read_all(machine);
                }
                completed = w.total();
            } else if error != Some(completed) {
                return Err("cache error progress disagrees with the committed prefix".into());
            }
        }
    }
    if !failed
        && r.work.publication_bytes() != 0
        && let Some(wait) = machine
            .contexts
            .get_mut(&id)
            .unwrap()
            .user_async_mut()
            .wait
            .as_mut()
        && wait.state.kind == WaitKind::Dma
        && wait.state.requests[0] == r.state.key
    {
        let capacity = &mut machine.cores[id.core as usize].dma_available;
        let used = (*capacity).min(wait.service);
        *capacity -= used;
        wait.service -= used;
    }
    r.state.progress.completed = completed;
    r.state.progress.irreversible = irreversible;
    r.state.outcome = Some(if failed {
        RequestOutcome::Error {
            confirmed: completed,
        }
    } else {
        RequestOutcome::Success(if r.state.key.tag.bank == TagKind::Async {
            value.to_le_bytes().to_vec()
        } else {
            vec![]
        })
    });
    Ok(())
}

pub(super) fn latch(machine: &mut Machine) {
    let now = machine.cycle;
    for (&id, c) in &mut machine.contexts {
        let asynchronous = c.user_async_mut();
        let Some(wait) = &mut asynchronous.wait else {
            continue;
        };
        let state = &mut wait.state;
        if state.latched.is_some()
            || wait.expired
            || now <= state.start
            || state.deadline.is_some_and(|deadline| now < deadline)
        {
            continue;
        }
        if state.requests.iter().any(|key| {
            asynchronous
                .requests
                .get(&slot_index(key.tag.bank, key.tag.index))
                .is_none_or(|r| r.state.key != *key)
        }) {
            // A handler may discard a terminal tag while this wait is suspended.
            // Only a verified alternate return may leave the invalidated wait.
            continue;
        }
        let mut pending = wait.service != 0;
        let mut word = [0; 8];
        for key in &state.requests {
            let r = &asynchronous.requests[&slot_index(key.tag.bank, key.tag.index)];
            match &r.state.outcome {
                Some(RequestOutcome::Success(bytes)) if state.kind == WaitKind::Async => {
                    word.copy_from_slice(bytes);
                }
                Some(RequestOutcome::Error { .. }) => {
                    wait.failure = Some(*key);
                    state.latched = r.state.outcome.clone();
                    break;
                }
                Some(RequestOutcome::Success(_)) => {}
                None => pending = true,
            }
        }
        if state.kind == WaitKind::Mailbox {
            wait.message = machine.mailboxes[&id].front().cloned();
            pending = wait.message.is_none();
            if let Some(message) = &wait.message {
                word = message.value.to_le_bytes();
            }
        }
        if state.latched.is_none() {
            if !pending {
                state.latched = Some(RequestOutcome::Success(word.to_vec()));
            } else if state.deadline.is_some() {
                wait.expired = true;
            }
        }
        let failure = wait
            .failure
            .map(|key| asynchronous.requests[&slot_index(key.tag.bank, key.tag.index)].clone());
        if let Some(saved) = &mut c.suspended
            && saved.failure.is_none()
            && let Some(failure) = failure
        {
            saved.failure = Some(Box::new(failure));
        }
    }
}

pub(super) fn publish(machine: &mut Machine, trace: &mut Vec<TraceRecord>) {
    let now = machine.cycle;
    let ids: Vec<_> = machine.contexts.keys().copied().collect();
    for id in ids {
        let c = &machine.contexts[&id];
        let Some(pending) = &c.asynchronous.wait else {
            continue;
        };
        let cause = if pending.expired {
            Some(Cause::Deadline)
        } else if pending.failure.is_some() {
            Some(Cause::External)
        } else {
            None
        };
        if let Some(cause) = cause {
            let external = pending.failure.map(|key| {
                c.asynchronous.requests[&slot_index(key.tag.bank, key.tag.index)]
                    .state
                    .progress
            });
            let record = trap::record(machine, id, cause, None, external, "explicit wait failed");
            machine
                .contexts
                .get_mut(&id)
                .unwrap()
                .asynchronous
                .wait
                .as_mut()
                .unwrap()
                .state
                .publication_cycle = Some(now);
            trap::enter(machine, id, record, trace);
            continue;
        }
        let Some(RequestOutcome::Success(bytes)) = &pending.state.latched else {
            continue;
        };
        let mut word = u64::from_le_bytes(bytes.as_slice().try_into().unwrap());
        let pending = machine
            .contexts
            .get_mut(&id)
            .unwrap()
            .asynchronous
            .wait
            .take()
            .unwrap();
        let wait = pending.state;
        let next = pending.next;
        let seq = wait.sequence;
        if matches!(wait.kind, WaitKind::Async | WaitKind::Dma) {
            let key = wait.requests[0];
            let r = machine
                .contexts
                .get_mut(&id)
                .unwrap()
                .asynchronous
                .requests
                .remove(&slot_index(key.tag.bank, key.tag.index))
                .unwrap();
            if wait.kind == WaitKind::Dma {
                match &r.work {
                    Work::Transfer(t) if t.inbound => {
                        t.publish(machine, id, key, r.state.captured[1], trace)
                    }
                    Work::Cache(w) => w.publish(machine, id, key, trace),
                    _ => {}
                }
                ownership::consume(machine, key);
            }
        } else if wait.kind == WaitKind::Mailbox {
            let message = machine.mailboxes.get_mut(&id).unwrap().pop_front().unwrap();
            debug_assert_eq!(pending.message.as_ref(), Some(&message));
            ownership::acquire(machine, &message);
            word = message.value;
        }
        let c = machine.contexts.get_mut(&id).unwrap();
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
            c.forget_scalar(w.destination.index);
            c.publish(w);
        }
        c.provenance.retire(&c.memory, &c.asynchronous);
        c.pc = next;
        c.entry = crate::v1::verify::entry::EntryKind::ControlFlow;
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
