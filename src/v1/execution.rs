//! Concrete V1 boundary data and backend contracts shared by independent engines.
//! The backend owns all instruction evaluation, clocks, arbitration and capture.
use super::{
    Opcode, Register,
    deployment::ContextId,
    diagnostic::{ExternalProgress, FaultRecord, HostStop, ProgressUnit, TagIdentity, TagKind},
    install::{InstallationBackend, InstalledDeployment, InstalledIdentity},
    verify::{
        VerificationOptions,
        inputs::AnalysisInputs,
        resume::{
            ResumeCapture, ResumeRegisters, ResumeStateView, ValidatedResume, validate_resume,
        },
    },
};
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};

pub const FORMAT_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionBinding {
    pub version: u32,
    pub installation: InstalledIdentity,
}
impl ExecutionBinding {
    pub fn installed(deployment: &InstalledDeployment) -> Self {
        Self {
            version: FORMAT_VERSION,
            installation: deployment.identity(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AddressSpace {
    Local(u8),
    InstructionStaging(u8),
    Shared,
    Dram,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryBytes {
    pub space: AddressSpace,
    pub base: u64,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestKey {
    pub context: ContextId,
    pub tag: TagIdentity,
    /// Monotonic per-context issue order, shared across request banks.
    pub sequence: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestOutcome {
    Success(Vec<u8>),
    Error { confirmed: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind {
    /// Ordered DMA chunk in the response slot's progress units. The engine
    /// checks its exact descriptor extent before applying the external effect.
    Progress { request: RequestKey, confirmed: u64 },
    Response {
        request: RequestKey,
        outcome: RequestOutcome,
    },
    InterruptLevel {
        context: ContextId,
        line: u8,
        high: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalEvent {
    pub cycle: u128,
    pub kind: EventKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scenario {
    pub binding: ExecutionBinding,
    pub initial_memory: Vec<MemoryBytes>,
    pub events: Vec<ExternalEvent>,
}

fn valid_context(installed: &InstalledDeployment, id: ContextId) -> bool {
    installed.image(id.core).is_some_and(|image| {
        image
            .deployment()
            .entries()
            .iter()
            .any(|entry| entry.context == id)
    })
}
fn valid_tag(tag: TagIdentity, profile: &super::profile::MachineProfile) -> bool {
    tag.generation != 0
        && tag.index
            < match tag.bank {
                TagKind::Async => profile.async_tags,
                TagKind::Dma => profile.dma_tags,
            }
}
fn key(event: &ExternalEvent) -> (u128, u8, ContextId, u128, u8) {
    match event.kind {
        EventKind::Progress { request, .. } => {
            (event.cycle, 0, request.context, request.sequence, 0)
        }
        EventKind::Response { request, .. } => {
            (event.cycle, 0, request.context, request.sequence, 1)
        }
        EventKind::InterruptLevel { context, line, .. } => {
            (event.cycle, 1, context, line.into(), 0)
        }
    }
}

impl Scenario {
    pub fn validate(&self, installed: &InstalledDeployment) -> Result<()> {
        if self.binding != ExecutionBinding::installed(installed) {
            return Err("scenario version or installed deployment differs".into());
        }
        let profile = installed.approval().profile();
        let mut ranges = Vec::new();
        for m in &self.initial_memory {
            let limit = match m.space {
                AddressSpace::Local(core) if core < profile.cores() => profile.local_bytes(),
                AddressSpace::Shared => profile.shared_bytes(),
                AddressSpace::Dram => profile.dram_bytes(),
                _ => {
                    return Err(
                        "initial memory cannot seed instruction staging or absent core".into(),
                    );
                }
            };
            let end = m
                .base
                .checked_add(m.bytes.len() as u64)
                .filter(|&end| end <= limit && end > m.base)
                .ok_or("empty or out-of-range initial memory")?;
            if let AddressSpace::Local(core) = m.space
                && installed.image(core).is_some_and(|i| {
                    i.regions().iter().any(|r| {
                        !r.executable && r.base < end && m.base < r.base + r.bytes.len() as u64
                    })
                })
            {
                return Err("scenario memory overlaps installed data".into());
            }
            ranges.push((m.space, m.base, end));
        }
        ranges.sort_unstable();
        if ranges
            .windows(2)
            .any(|w| w[0].0 == w[1].0 && w[1].1 < w[0].2)
        {
            return Err("initial memory ranges overlap".into());
        }
        let mut last = None;
        let mut requests = BTreeSet::new();
        let mut generations = BTreeSet::new();
        for e in &self.events {
            let order = key(e);
            if last.is_some_and(|old| old >= order) || !valid_context(installed, order.2) {
                return Err(
                    "external events out of order, duplicated or addressed to a disabled context"
                        .into(),
                );
            }
            last = Some(order);
            match &e.kind {
                EventKind::Progress { request, confirmed } => {
                    if !valid_tag(request.tag, profile)
                        || request.tag.bank != TagKind::Dma
                        || *confirmed == 0
                        || requests.contains(&(request.context, request.sequence))
                        || generations.contains(&(
                            request.context,
                            request.tag.bank as u8,
                            request.tag.index,
                            request.tag.generation,
                        ))
                    {
                        return Err(
                            "invalid progress identity or progress after terminal response".into(),
                        );
                    }
                }
                EventKind::Response { request, .. } => {
                    if !valid_tag(request.tag, profile)
                        || !requests.insert((request.context, request.sequence))
                        || !generations.insert((
                            request.context,
                            request.tag.bank as u8,
                            request.tag.index,
                            request.tag.generation,
                        ))
                    {
                        return Err("invalid or repeated response request identity".into());
                    }
                }
                EventKind::InterruptLevel { line, .. } if *line >= profile.interrupt_lines => {
                    return Err("interrupt line outside 0..15".into());
                }
                EventKind::InterruptLevel { .. } => {}
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingResult {
    pub destination: Register,
    pub ready_cycle: u128,
    pub value: [u64; 4],
    pub poisoned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparationState {
    pub slot: u8,
    pub pc: usize,
    pub generation: u128,
    pub ready_cycle: u128,
    pub words: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActState {
    pub scalar: u8,
    pub generation: u128,
    pub base: u64,
    pub width: u8,
    pub valid: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheLineState {
    pub set: u32,
    pub way: u8,
    pub backing: u64,
    pub pinned: bool,
    pub dirty: bool,
    pub replacement_order: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitKind {
    Async,
    Dma,
    Mailbox,
    Fence,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaitState {
    pub sequence: u128,
    pub kind: WaitKind,
    pub pc: usize,
    pub start: u128,
    pub deadline: Option<u128>,
    pub destination: Option<Register>,
    pub requests: Vec<RequestKey>,
    pub latched: Option<RequestOutcome>,
    pub publication_cycle: Option<u128>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub space: AddressSpace,
    pub base: u64,
    pub bytes: u64,
    pub write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestState {
    pub key: RequestKey,
    pub opcode: Opcode,
    pub issue_pc: usize,
    pub issued: u128,
    pub ready: u128,
    /// Exact scalar operands and descriptor/list data captured at issue.
    pub captured: Vec<u64>,
    pub leases: Vec<Lease>,
    pub outcome: Option<RequestOutcome>,
    pub progress: ExternalProgress,
}

/// Runtime admission for one response, reported before the external boundary.
/// The backend derives this from the captured request and machine service state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResponseSlot {
    pub key: RequestKey,
    pub earliest: u128,
    pub success_bytes: usize,
    pub minimum_confirmed: u64,
    pub maximum_confirmed: u64,
    pub unit: ProgressUnit,
    pub error_allowed: bool,
    /// For atomic publication, an error can preserve none or the whole effect.
    pub atomic_progress: bool,
    /// Largest additional progress for the next chunk, in the slot's units.
    /// Zero means a separate progress event is unavailable.
    pub chunk_limit: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BankSnapshot {
    pub registers: ResumeRegisters,
    pub pending: Vec<PendingResult>,
    /// Oldest ACT entry first. SSB records are in issue order.
    pub act: Vec<ActState>,
    pub store_epoch: Option<Vec<MemoryBytes>>,
    pub commit: Option<(u128, Vec<MemoryBytes>)>,
    pub requests: Vec<RequestState>,
    pub preparations: Vec<PreparationState>,
    pub loop_buffer_enabled: bool,
    pub loop_interval: Option<(usize, usize)>,
    /// Physical loop-buffer indices and full-PC tags, including collisions.
    pub loop_words: Vec<(u16, usize, u32)>,
    pub preparation_generation: [u128; 8],
    pub cache_config: Option<(u64, u64, u8)>,
    pub cache_lines: Vec<CacheLineState>,
    pub supervisor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextPhase {
    Ready,
    Waiting,
    Delayed,
    Draining,
    Handler,
    Halted,
    Faulted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuspendedSnapshot {
    pub bank: BankSnapshot,
    pub pc: usize,
    pub wait: Option<WaitState>,
    pub remaining_delay: u64,
    pub fault: FaultRecord,
    pub discarded: Vec<ExternalProgress>,
    /// Physical FIFO entry selected when a suspended receive became ready.
    pub latched_message: Option<MailboxEntry>,
    pub wait_expired: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextSnapshot {
    pub context: ContextId,
    pub pc: usize,
    pub issue_count: u64,
    pub phase: ContextPhase,
    pub bank: BankSnapshot,
    pub wait: Option<WaitState>,
    pub remaining_delay: u64,
    pub suspended: Option<SuspendedSnapshot>,
    /// Architecturally defined CSR encodings, including original fault records.
    pub csr: BTreeMap<u8, u64>,
    pub tag_generations: [u128; 24],
    pub next_request_sequence: u128,
    pub next_wait_sequence: u128,
    /// Levels are physical inputs. Pending CSR bits may survive a falling edge.
    pub interrupt_levels: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreSnapshot {
    pub core: u8,
    pub cycle: u128,
    pub owner: Option<u8>,
    pub cursor: u8,
    pub mode: u8,
    pub fetch_counts: [u64; 3],
    /// Selected but unissued instruction, if a fetch/handoff is in flight.
    pub fetch: Option<(usize, u128, Vec<u32>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailboxEntry {
    pub sender: ContextId,
    pub recipient: ContextId,
    pub sequence: u128,
    pub value: u64,
    pub ownership_release: Option<RequestKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnershipSnapshot {
    pub location: Lease,
    pub holder: Option<ContextId>,
    pub pending: Option<(ContextId, ContextId, RequestKey)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub binding: ExecutionBinding,
    pub contexts: Vec<ContextSnapshot>,
    pub cores: Vec<CoreSnapshot>,
    /// Captured memory ranges, including tracked instruction staging.
    pub memory: Vec<MemoryBytes>,
    pub mailboxes: Vec<MailboxEntry>,
    pub ownership: Vec<OwnershipSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TraceKind {
    Issue { pc: usize },
    Writeback(PendingResult),
    Publication(MemoryBytes),
    WaitPublication { sequence: u128 },
    External(ExternalEvent),
    Fault(FaultRecord),
    Halt,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceRecord {
    pub binding: ExecutionBinding,
    pub cycle: u128,
    pub context: ContextId,
    pub event: TraceKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecutionStop {
    Halted,
    Architectural(FaultRecord),
    Host(HostStop),
    Debugger,
}

/// Checkpoints are trusted in-process backend data. Payload is lossless
/// backend-native state, including clocks, service calendars, counters, queues,
/// memory initialization state and outstanding work. Snapshot is its portable
/// architectural projection. No decoder or verifier facts can restore a machine.
pub struct Checkpoint<'a, T> {
    binding: ExecutionBinding,
    scenario: &'a Scenario,
    event_cursor: usize,
    cycle: Option<u128>,
    snapshot: Snapshot,
    payload: T,
}
impl<T> Checkpoint<'_, T> {
    pub fn binding(&self) -> ExecutionBinding {
        self.binding
    }
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    pub fn event_cursor(&self) -> usize {
        self.event_cursor
    }
}

/// Every operation compares the observed boundary under the same exclusion
/// as effects. A failed operation changes nothing. Checkpoint restoration is
/// only to a fresh isolated replay world, never a rewind of a live fabric.
pub trait ExecutionBackend: InstallationBackend {
    type Checkpoint;
    /// Seed validated scenario memory once, at the installed reset boundary.
    /// Compare identity/revision and reject an already-started backend.
    fn initialize_scenario(
        &mut self,
        expected: ExecutionBinding,
        revision: u128,
        initial_memory: &[MemoryBytes],
    ) -> Result<()>;
    fn capture_checkpoint(
        &self,
        expected: ExecutionBinding,
    ) -> Result<(Snapshot, Self::Checkpoint)>;
    fn restore_isolated(
        &mut self,
        expected: ExecutionBinding,
        state: &Self::Checkpoint,
    ) -> Result<()>;
    fn response_slots(&self, expected: ExecutionBinding, cycle: u128) -> Result<Vec<ResponseSlot>>;
    /// Apply the batch at E-002 step 2, after fixed effects and before wait latching.
    fn apply_external(
        &mut self,
        expected: ExecutionBinding,
        revision: u128,
        cycle: u128,
        events: &[ExternalEvent],
    ) -> Result<()>;
    fn capture_resume(&self, expected: ExecutionBinding) -> Result<ResumeCapture>;
    /// Atomically apply exactly the checked bank repair and resume. The backend
    /// compares revision, epoch and original capture under exclusive access.
    fn commit_resume(
        &mut self,
        revision: u128,
        resume: &ValidatedResume,
        repair: Option<&ResumeRegisters>,
    ) -> Result<()>;
}

/// Capture and match fresh concrete state before committing an authorized repair.
pub fn resume<B: ExecutionBackend>(
    backend: &mut B,
    installed: &InstalledDeployment,
    inputs: &AnalysisInputs<'_>,
    context: ContextId,
    repair: Option<&ResumeRegisters>,
    options: &VerificationOptions,
) -> Result<()> {
    let boundary = backend.installation_boundary();
    installed.check_current(boundary.current)?;
    if installed.approval().identity() != inputs.identity() {
        return Err("resume inputs do not match installed approval".into());
    }
    let capture = backend.capture_resume(ExecutionBinding::installed(installed))?;
    if capture.image_epoch() != installed.identity().epoch {
        return Err("resume capture belongs to another installed epoch".into());
    }
    let view = ResumeStateView::new(&capture, context, repair).map_err(|e| e.to_string())?;
    let contracts = &installed.approval().evidence().resume_contracts;
    let authorization =
        validate_resume(inputs, contracts, &view, options).map_err(|e| e.to_string())?;
    backend.commit_resume(boundary.revision, &authorization, repair)
}

pub struct Replay<'a> {
    scenario: &'a Scenario,
    cursor: usize,
    previous_cycle: Option<u128>,
    started: bool,
}
impl<'a> Replay<'a> {
    pub fn new(scenario: &'a Scenario, installed: &InstalledDeployment) -> Result<Self> {
        scenario.validate(installed)?;
        Ok(Self {
            scenario,
            cursor: 0,
            previous_cycle: None,
            started: false,
        })
    }

    pub fn start<B: ExecutionBackend>(&mut self, backend: &mut B) -> Result<()> {
        let binding = self.scenario.binding;
        let observed = backend.installation_boundary();
        if self.started || observed.current != Some(binding.installation) {
            return Err("replay is already started or installation is stale".into());
        }
        backend.initialize_scenario(binding, observed.revision, &self.scenario.initial_memory)?;
        self.started = true;
        Ok(())
    }

    /// Call at the external phase of each architectural boundary. Complete
    /// eligible prefixes only; local zero-work completions need no event.
    pub fn external_boundary<B: ExecutionBackend>(
        &mut self,
        backend: &mut B,
        cycle: u128,
    ) -> Result<()> {
        let binding = self.scenario.binding;
        let observed = backend.installation_boundary();
        if !self.started || observed.current != Some(binding.installation) {
            return Err("replay has not started or installation is stale".into());
        }
        if self.previous_cycle.is_some_and(|last| cycle <= last) {
            return Err("duplicate or decreasing replay cycle".into());
        }
        let remaining = &self.scenario.events[self.cursor..];
        if remaining.first().is_some_and(|e| e.cycle < cycle) {
            return Err("replay skipped a scheduled external event".into());
        }
        let count = remaining.partition_point(|e| e.cycle == cycle);
        let events = &remaining[..count];
        if count != 0 {
            let slots = backend.response_slots(binding, cycle)?;
            validate_batch(cycle, events, &slots)?;
            backend.apply_external(binding, observed.revision, cycle, events)?;
        }
        self.cursor += count;
        self.previous_cycle = Some(cycle);
        Ok(())
    }

    pub fn finish(&self) -> Result<()> {
        if !self.started || self.cursor != self.scenario.events.len() {
            return Err("replay ended before all external events were applied".into());
        }
        Ok(())
    }

    pub fn checkpoint<B: ExecutionBackend>(
        &self,
        backend: &B,
    ) -> Result<Checkpoint<'a, B::Checkpoint>> {
        let binding = self.scenario.binding;
        if !self.started || backend.installation_boundary().current != Some(binding.installation) {
            return Err("cannot checkpoint a stale installation".into());
        }
        let (snapshot, payload) = backend.capture_checkpoint(binding)?;
        if snapshot.binding != binding {
            return Err("checkpoint snapshot belongs to another installation".into());
        }
        Ok(Checkpoint {
            binding,
            scenario: self.scenario,
            event_cursor: self.cursor,
            cycle: self.previous_cycle,
            snapshot,
            payload,
        })
    }

    pub fn restore_isolated<B: ExecutionBackend>(
        &mut self,
        backend: &mut B,
        checkpoint: &Checkpoint<'_, B::Checkpoint>,
    ) -> Result<()> {
        let binding = self.scenario.binding;
        if binding != checkpoint.binding
            || checkpoint.scenario != self.scenario
            || self.started
            || checkpoint.event_cursor > self.scenario.events.len()
            || checkpoint.cycle.is_none() && checkpoint.event_cursor != 0
            || backend.installation_boundary().current != Some(binding.installation)
        {
            return Err("checkpoint is stale or replay is already in progress".into());
        }
        backend.restore_isolated(binding, &checkpoint.payload)?;
        self.cursor = checkpoint.event_cursor;
        self.previous_cycle = checkpoint.cycle;
        self.started = true;
        Ok(())
    }
}

fn validate_batch(cycle: u128, events: &[ExternalEvent], slots: &[ResponseSlot]) -> Result<()> {
    let mut pending = BTreeMap::<ContextId, BTreeMap<u128, (&ResponseSlot, u64)>>::new();
    for slot in slots {
        if pending
            .entry(slot.key.context)
            .or_default()
            .insert(slot.key.sequence, (slot, slot.minimum_confirmed))
            .is_some()
        {
            return Err("backend supplied duplicate pending request sequence".into());
        }
    }
    for event in events {
        let request = match &event.kind {
            EventKind::Response { request, .. } | EventKind::Progress { request, .. } => request,
            EventKind::InterruptLevel { .. } => continue,
        };
        let queue = pending
            .get_mut(&request.context)
            .ok_or("response has no pending context")?;
        let mut entry = queue.first_entry().ok_or("event has no pending request")?;
        let (expected, confirmed_so_far) = *entry.get();
        if expected.key != *request || cycle < expected.earliest {
            return Err("response is stale, out of request order or too early".into());
        }
        let outcome = match &event.kind {
            EventKind::Progress { confirmed, .. } => {
                if expected.atomic_progress
                    || *confirmed > expected.maximum_confirmed
                    || confirmed
                        .checked_sub(confirmed_so_far)
                        .is_none_or(|delta| delta == 0 || delta > expected.chunk_limit)
                {
                    return Err("impossible external chunk progress".into());
                }
                entry.get_mut().1 = *confirmed;
                continue;
            }
            EventKind::Response { outcome, .. } => outcome,
            EventKind::InterruptLevel { .. } => unreachable!(),
        };
        match outcome {
            RequestOutcome::Success(bytes) if bytes.len() == expected.success_bytes => {}
            RequestOutcome::Error { confirmed }
                if expected.error_allowed
                    && (confirmed_so_far..=expected.maximum_confirmed).contains(confirmed)
                    && (!expected.atomic_progress
                        || *confirmed == 0
                        || *confirmed == expected.maximum_confirmed) => {}
            _ => {
                return Err(
                    "response data or confirmed progress disagrees with captured request".into(),
                );
            }
        }
        entry.remove();
    }
    Ok(())
}
