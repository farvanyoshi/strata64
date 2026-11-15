//! Independent V1 reference pipelines. Issue consumes installed syllables and
//! binds results before they enter the core's publication calendar.
mod backend;
mod cache;
mod control;
mod crypto;
mod dma;
mod fabric;
mod floating;
mod integer;
mod memory;
mod ownership;
mod provenance;
mod resume;
mod trap;
mod vector;

use crate::{
    Result,
    v1::{
        Bank, Bundle, Descriptor, Instruction, Opcode, Register,
        decode::decode_with_limits,
        deployment::{ContextId, RangeKind},
        diagnostic::{Cause, ExternalProgress, FaultRecord, HostStop},
        execution::{
            AddressSpace, BankSnapshot, ContextPhase, ContextSnapshot, CoreSnapshot,
            ExecutionBinding, ExecutionStop, Lease, MemoryBytes, OwnershipSnapshot, PendingResult,
            PreparationState, Snapshot, SuspendedSnapshot, TraceKind, TraceRecord,
        },
        install::{CorePermissions, InstalledDeployment},
        profile::MachineProfile,
        verify::resume::ResumeRegisters,
    },
};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

#[derive(Default)]
pub struct CycleSimulator {
    machine: Option<Machine>,
    revision: u128,
    epoch: u128,
}

pub struct Boundary {
    pub trace: Vec<TraceRecord>,
    pub stop: Option<ExecutionStop>,
}

#[derive(Clone, Copy, Default)]
struct Word {
    bits: u64,
    poison: bool,
}

struct Fault {
    cause: Cause,
    address: Option<u64>,
    detail: &'static str,
}

impl Fault {
    fn new(cause: Cause, detail: &'static str) -> Self {
        Self {
            cause,
            address: None,
            detail,
        }
    }

    fn at(cause: Cause, address: u64, detail: &'static str) -> Self {
        Self {
            cause,
            address: Some(address),
            detail,
        }
    }
}

enum IssueError {
    Fault(Fault),
    Unsupported(&'static str),
    NumericPrecision,
}

impl From<Fault> for IssueError {
    fn from(value: Fault) -> Self {
        Self::Fault(value)
    }
}

type IssueResult<T> = std::result::Result<T, IssueError>;

fn reset_bank() -> ResumeRegisters {
    ResumeRegisters {
        scalar: [0; 64],
        vector: [[0; 4]; 32],
        predicate: std::array::from_fn(|p| p == 0),
        branch: [0; 8],
        lc: 0,
        ec: 0,
        rrb: 0,
        scalar_poison: [false; 64],
        vector_poison: [false; 32],
    }
}

#[derive(Clone)]
struct Fetched {
    pc: usize,
    words: Arc<[u32]>,
}

#[derive(Clone)]
struct FetchLatch {
    ready: u128,
    bundle: Option<Fetched>,
}

#[derive(Clone)]
struct Token {
    pc: usize,
    generation: u128,
    ready: u128,
    data: Option<Arc<[u32]>>,
}

#[derive(Clone)]
struct Context {
    regs: ResumeRegisters,
    conditions: [Option<crate::v1::verify::model::Condition>; 16],
    requirements: [[Vec<crate::v1::verify::model::Condition>; 2]; 16],
    pc: usize,
    issues: u64,
    supervisor: bool,
    fetch: FetchLatch,
    halted: bool,
    preparations: [Option<Token>; 8],
    generations: [u128; 8],
    loop_words: Vec<Option<(usize, u32)>>,
    loop_enabled: bool,
    loop_interval: Option<Range<usize>>,
    continuations: bool,
    waits: [u64; 4],
    memory: memory::LocalState,
    port: fabric::Port,
    cache: Option<cache::Cache>,
    fault: Option<FaultRecord>,
    saved: Option<Box<trap::Interrupted>>,
    trap: trap::Control,
    entry: crate::v1::verify::entry::EntryKind,
    resume_to: Option<(u128, usize, crate::v1::verify::resume::ResumeKind)>,
    tvec: usize,
    irq_mask: u16,
    irq_pending: u16,
    irq_levels: u16,
}

impl Context {
    fn new(pc: usize, ready: u128, loop_words: usize, waits: [u64; 4]) -> Self {
        Self {
            regs: reset_bank(),
            conditions: [None; 16],
            requirements: Default::default(),
            pc,
            issues: 0,
            supervisor: true,
            fetch: FetchLatch {
                ready,
                bundle: None,
            },
            halted: false,
            preparations: std::array::from_fn(|_| None),
            generations: [0; 8],
            loop_words: vec![None; loop_words],
            loop_enabled: false,
            loop_interval: None,
            continuations: false,
            waits,
            memory: memory::LocalState::default(),
            port: fabric::Port::default(),
            cache: None,
            fault: None,
            saved: None,
            trap: trap::Control::default(),
            entry: crate::v1::verify::entry::EntryKind::Bootstrap,
            resume_to: None,
            tvec: 0,
            irq_mask: 0,
            irq_pending: 0,
            irq_levels: 0,
        }
    }

    fn user(&self) -> &Context {
        self.saved.as_ref().map_or(self, |saved| &saved.user)
    }

    fn user_mut(&mut self) -> &mut Context {
        if self.saved.is_none() {
            return self;
        }
        &mut self.saved.as_mut().unwrap().user
    }

    fn mapped(&self, bank: Bank, n: u8) -> Register {
        let rrb = self.regs.rrb;
        let index = match bank {
            Bank::Scalar if n >= 32 => 32 + ((n - 32).wrapping_add(rrb) & 31),
            Bank::Vector if n >= 16 => 16 + ((n - 16).wrapping_add(rrb) & 15),
            Bank::Predicate if n >= 8 => 8 + ((n - 8).wrapping_add(rrb) & 7),
            _ => n,
        };
        Register::new(bank, index)
    }

    fn forget_scalar(&mut self, written: u8) {
        for condition in &mut self.conditions {
            if condition.is_some_and(|c| c.left == written || c.right == written) {
                *condition = None;
            }
        }
        for predicates in &mut self.requirements {
            for facts in predicates {
                facts.retain(|c| c.left != written && c.right != written);
            }
        }
    }

    fn forget_predicate(&mut self, register: u8) {
        self.conditions[register as usize] = None;
        self.requirements[register as usize] = Default::default();
    }

    fn retire_origins(&mut self) {
        self.memory.retire(&self.port);
    }

    fn writeback(&mut self, result: &PendingResult) {
        let n = usize::from(result.destination.index);
        let low = result.value[0];
        match result.destination.bank {
            Bank::Scalar => {
                self.regs.scalar[n] = low;
                self.regs.scalar_poison[n] = result.poisoned;
            }
            Bank::Vector => {
                self.regs.vector[n] = result.value;
                self.regs.vector_poison[n] = result.poisoned;
            }
            Bank::Predicate => self.regs.predicate[n] = low != 0,
            Bank::Branch => self.regs.branch[n] = low,
            Bank::Lc => self.regs.lc = low,
            Bank::Ec => self.regs.ec = low,
            Bank::Rrb => self.regs.rrb = low as u8,
            Bank::Special => unreachable!("special effects are serialized at issue"),
        }
    }
}

#[derive(Clone)]
enum Fixed {
    Register(PendingResult),
    Miss(Register),
    CacheHit(cache::Hit),
    Store(memory::LocalStore),
    Commit,
    Prepare {
        slot: u8,
        generation: u128,
        fetched: Fetched,
    },
}

impl Fixed {
    fn destination(&self) -> Option<Register> {
        match self {
            Self::Register(p) => Some(p.destination),
            Self::Miss(r) => Some(*r),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct Scheduled {
    context: ContextId,
    effect: Fixed,
    handler: bool,
}

#[derive(Clone)]
struct CodeStore {
    banks: Vec<Vec<Option<u32>>>,
}

impl CodeStore {
    fn from_profile(p: &MachineProfile) -> Result<Self> {
        let words =
            usize::try_from(p.code_bytes() / 4).map_err(|_| "instruction capacity exceeds host")?;
        let count = usize::from(p.instruction_banks);
        Ok(Self {
            banks: vec![vec![None; words.div_ceil(count)]; count],
        })
    }

    fn put(&mut self, pc: usize, word: u32) {
        let count = self.banks.len();
        self.banks[pc % count][pc / count] = Some(word);
    }

    fn bundle(&self, pc: usize, permits: &CorePermissions, max_syllables: u8) -> Option<Fetched> {
        if !permits.bundle_starts.contains(&pc) {
            return None;
        }
        let banks = self.banks.len();
        let mut words = Vec::new();
        for at in pc..pc + usize::from(max_syllables) {
            let word = self.banks[at % banks].get(at / banks).copied().flatten()?;
            words.push(word);
            if word >> 31 == 1 {
                return Some(Fetched {
                    pc,
                    words: words.into(),
                });
            }
        }
        None
    }
}

#[derive(Clone)]
struct Core {
    code: Arc<CodeStore>,
    local: Arc<Vec<u8>>,
    readonly: Vec<Range<usize>>,
    known_words: BTreeMap<u64, u64>,
    calendar: BTreeMap<u128, Vec<Scheduled>>,
    mode: u8,
    owner: Option<u8>,
    cursor: u8,
    dma_available: u64,
    dma_cursor: usize,
    commit_used: [bool; 4],
    fetch_counts: [u64; 3],
}

impl Core {
    fn pending(&self, id: ContextId, reg: Register) -> bool {
        self.calendar
            .values()
            .flatten()
            .any(|w| w.context == id && w.effect.destination() == Some(reg))
    }

    fn drain(&self, id: ContextId, now: u128) -> u128 {
        self.calendar
            .iter()
            .rev()
            .find(|(_, events)| {
                events
                    .iter()
                    .any(|w| w.context == id && !matches!(w.effect, Fixed::Prepare { .. }))
            })
            .map_or(now, |(&at, _)| at)
    }

    fn reserve(&mut self, at: u128, context: ContextId, handler: bool, effect: Fixed) {
        self.calendar.entry(at).or_default().push(Scheduled {
            context,
            handler,
            effect,
        });
    }

    fn observe_write(&mut self, span: Range<usize>, bytes: &[u8]) {
        self.known_words.retain(|&addr, _| {
            let addr = addr as usize;
            addr + 8 <= span.start || span.end <= addr
        });
        if span.start.is_multiple_of(8) && bytes.len() == 8 && self.known_words.len() < 4096 {
            self.known_words.insert(
                span.start as u64,
                u64::from_le_bytes(bytes.try_into().unwrap()),
            );
        }
    }

    fn count_fetch(&mut self, port: usize) {
        self.fetch_counts[port] = self.fetch_counts[port].wrapping_add(1);
    }
}

#[derive(Clone)]
struct Machine {
    installed: InstalledDeployment,
    cycle: u128,
    cores: Vec<Core>,
    contexts: BTreeMap<ContextId, Context>,
    started: bool,
    initialized: bool,
    fixed_trace: Option<Vec<TraceRecord>>,
    fabric: fabric::Fabric,
    stages: BTreeMap<crate::v1::install::StageId, crate::v1::install::StagedCode>,
    stopped: Option<ExecutionStop>,
    objects: Vec<ownership::Object>,
    ownership_sites: std::collections::BTreeSet<usize>,
    frozen_stage: Option<u8>,
}

#[derive(Default)]
struct IssuePacket {
    writes: Vec<PendingResult>,
    stores: Vec<memory::LocalStore>,
    accesses: Vec<(Range<usize>, bool)>,
    append: Vec<memory::LocalStore>,
    store_control: Option<bool>,
    retained_act: std::collections::BTreeSet<u8>,
    record_act: Vec<(u8, u64)>,
    next: usize,
    cost: u64,
    prepared: Option<Fetched>,
    prepare: Option<(u8, Fetched)>,
    count_loop: bool,
    loop_interval: Option<Range<usize>>,
    call: bool,
    halt: bool,
    special: Option<(u8, u64)>,
    discard: Option<u8>,
    returning: bool,
    loads: Vec<provenance::Load>,
    sources: BTreeMap<Register, provenance::Sources>,
    checks: Vec<(u128, usize)>,
    bounds: Vec<(u128, usize)>,
    requirements: BTreeMap<u8, [Vec<crate::v1::verify::model::Condition>; 2]>,
    comparisons: Vec<(u8, crate::v1::verify::model::Condition)>,
    reductions: BTreeMap<u8, integer::Reduction>,
    fabric: Vec<fabric::Command>,
    cache_effects: Vec<cache::IssueEffect>,
    cache_hits: Vec<cache::Hit>,
    cache_sets: std::collections::BTreeSet<usize>,
    misses: Vec<(Register, u128)>,
}

struct Issue<'a> {
    id: ContextId,
    state: &'a Machine,
    core: &'a Core,
    context: &'a Context,
    bundle: &'a Bundle,
    permits: &'a CorePermissions,
}

impl Issue<'_> {
    fn ready(&self, reg: Register) -> IssueResult<()> {
        if self.core.pending(self.id, reg) {
            return Err(Fault::new(Cause::Resource, "read of pending physical destination").into());
        }
        Ok(())
    }

    fn scalar(&self, n: u8) -> IssueResult<Word> {
        let src = self.context.mapped(Bank::Scalar, n);
        self.ready(src)?;
        let index = src.index as usize;
        Ok(Word {
            bits: self.context.regs.scalar[index],
            poison: self.context.regs.scalar_poison[index],
        })
    }

    fn predicate(&self, n: u8) -> IssueResult<bool> {
        let src = self.context.mapped(Bank::Predicate, n);
        self.ready(src)?;
        Ok(self.context.regs.predicate[src.index as usize])
    }

    fn counter(&self, bank: Bank, n: u8) -> IssueResult<u64> {
        self.ready(Register::new(bank, n))?;
        Ok(match bank {
            Bank::Branch => self.context.regs.branch[n as usize],
            Bank::Lc => self.context.regs.lc,
            Bank::Ec => self.context.regs.ec,
            Bank::Rrb => self.context.regs.rrb.into(),
            _ => unreachable!("control bank"),
        })
    }

    fn quiet(&self) -> IssueResult<()> {
        if self.core.drain(self.id, self.state.cycle) != self.state.cycle
            || !self.context.memory.quiet()
            || !self.context.port.requests.is_empty()
        {
            return Err(
                Fault::new(Cause::Resource, "quiet boundary has pending fixed effects").into(),
            );
        }
        Ok(())
    }

    fn no_epoch(&self) -> IssueResult<()> {
        if !self.context.memory.quiet() {
            return Err(Fault::new(
                Cause::Resource,
                "fabric command conflicts with an open store epoch",
            )
            .into());
        }
        Ok(())
    }

    fn executable(&self, pc: usize) -> Option<Fetched> {
        self.core
            .code
            .bundle(pc, self.permits, self.state.profile().max_syllables)
    }
}

impl IssuePacket {
    fn write(
        &mut self,
        issue: &Issue<'_>,
        reg: Register,
        value: [u64; 4],
        poison: bool,
        latency: u8,
    ) -> IssueResult<()> {
        if reg.constant() {
            return Ok(());
        }
        issue.ready(reg)?;
        if self.claimed(reg) {
            return Err(
                Fault::new(Cause::Resource, "multiple active writes to one destination").into(),
            );
        }
        self.writes.push(PendingResult {
            destination: reg,
            ready_cycle: issue.state.cycle + u128::from(latency),
            value,
            poisoned: poison,
        });
        Ok(())
    }

    fn word(
        &mut self,
        issue: &Issue<'_>,
        destination: u8,
        value: Word,
        latency: u8,
    ) -> IssueResult<()> {
        self.write(
            issue,
            issue.context.mapped(Bank::Scalar, destination),
            [value.bits, 0, 0, 0],
            value.poison,
            latency,
        )
    }

    fn narrow(&mut self, issue: &Issue<'_>, destination: Register, value: u64) -> IssueResult<()> {
        self.write(issue, destination, [value, 0, 0, 0], false, 1)
    }

    fn claims(&self, id: ContextId) -> Vec<Lease> {
        let mut leases: Vec<_> = self
            .accesses
            .iter()
            .map(|(span, write)| Lease {
                space: AddressSpace::Local(id.core),
                base: span.start as u64,
                bytes: span.len() as u64,
                write: *write,
            })
            .collect();
        for command in &self.fabric {
            if let fabric::Command::Submit(request) = command {
                leases.extend(request.state.leases.iter().cloned());
            }
        }
        leases
    }

    fn reserve_miss(&mut self, e: &Issue<'_>, destination: Register, at: u128) -> IssueResult<()> {
        if destination.constant() {
            return Ok(());
        }
        e.ready(destination)?;
        if self.claimed(destination) {
            return Err(Fault::new(
                Cause::Resource,
                "cache miss reserves an already used destination",
            )
            .into());
        }
        self.misses.push((destination, at));
        Ok(())
    }

    fn claimed(&self, reg: Register) -> bool {
        self.writes.iter().any(|w| w.destination == reg)
            || self.misses.iter().any(|(r, _)| *r == reg)
    }

    fn reserve_ports(&self, issue: &Issue<'_>) -> IssueResult<()> {
        let p = issue.state.profile().writeback();
        let writes = self
            .writes
            .iter()
            .map(|w| (w.destination, w.ready_cycle))
            .chain(self.misses.iter().copied());
        for (n, (destination, at)) in writes.clone().enumerate() {
            let bank = destination.bank;
            let cap = match bank {
                Bank::Scalar => p.scalar,
                Bank::Vector => p.vector,
                Bank::Predicate => p.predicate_bits,
                Bank::Branch => p.branch,
                Bank::Lc => p.lc,
                Bank::Ec => p.ec,
                Bank::Rrb => p.rrb,
                Bank::Special => unreachable!(),
            };
            let reserved = issue
                .core
                .calendar
                .get(&at)
                .into_iter()
                .flatten()
                .filter(|r| r.effect.destination().is_some_and(|dest| dest.bank == bank))
                .count();
            let staged = writes
                .clone()
                .take(n)
                .filter(|(dest, when)| *when == at && dest.bank == bank)
                .count();
            if reserved + staged >= usize::from(cap) {
                return Err(
                    Fault::new(Cause::Resource, "future writeback port capacity exceeded").into(),
                );
            }
        }
        Ok(())
    }
}

impl CycleSimulator {
    fn current(&self, installed: &InstalledDeployment) -> Result<&Machine> {
        installed.check_current(self.machine.as_ref().map(|m| m.installed.identity()))?;
        self.machine
            .as_ref()
            .ok_or_else(|| "cycle simulator is vacant".into())
    }

    fn next_revision(&self) -> Result<u128> {
        self.revision
            .checked_add(1)
            .ok_or_else(|| "backend revision exhausted".into())
    }

    pub fn snapshot(&self, installed: &InstalledDeployment) -> Result<Snapshot> {
        Ok(self.current(installed)?.snapshot())
    }

    pub fn step(&mut self, installed: &InstalledDeployment) -> Result<Boundary> {
        self.current(installed)?;
        let revision = self.next_revision()?;
        let boundary = self.machine.as_mut().unwrap().step()?;
        self.revision = revision;
        Ok(boundary)
    }

    pub fn run(
        &mut self,
        installed: &InstalledDeployment,
        max_cycles: u128,
        mut trace: impl FnMut(&TraceRecord),
    ) -> Result<ExecutionStop> {
        self.current(installed)?;
        for _ in 0..max_cycles {
            let boundary = self.step(installed)?;
            for record in &boundary.trace {
                trace(record);
            }
            if let Some(stop) = boundary.stop {
                return Ok(stop);
            }
        }
        Ok(ExecutionStop::Host(HostStop::CycleBudget))
    }
}

impl Machine {
    fn new(installed: InstalledDeployment) -> Result<Self> {
        let profile = installed.approval().profile();
        let local_size =
            usize::try_from(profile.local_bytes()).map_err(|_| "local capacity exceeds host")?;
        if local_size.saturating_mul(usize::from(profile.cores())) > 64 * 1024 * 1024 {
            return Err("cycle simulator local-store allocation exceeds host budget".into());
        }
        let d = installed.approval().images()[0].image().deployment();
        let mut contexts = BTreeMap::new();
        let mut cores = Vec::new();
        for id in 0..profile.cores() {
            let mut code = CodeStore::from_profile(profile)?;
            let mut local = vec![0; local_size];
            let mut readonly = Vec::new();
            if let Some(image) = installed.image(id) {
                for region in image.regions() {
                    let start = region.base as usize;
                    if region.executable {
                        for (i, word) in region.bytes.as_chunks::<4>().0.iter().enumerate() {
                            code.put(start + i, u32::from_le_bytes(*word));
                        }
                    } else {
                        let range = start..start + region.bytes.len();
                        local[range.clone()].copy_from_slice(&region.bytes);
                        if !region.writable {
                            readonly.push(range);
                        }
                    }
                }
            }
            let mut owner = None;
            let mut fetch_count = 0;
            for entry in d.entries().iter().filter(|e| e.context.core == id) {
                owner.get_or_insert(entry.context.thread);
                let mut c = Context::new(
                    entry.pc,
                    u128::from(profile.fetch_startup),
                    usize::from(profile.loop_words),
                    d.waits(),
                );
                c.fetch.bundle = code.bundle(
                    entry.pc,
                    &installed.permissions()[id as usize],
                    profile.max_syllables,
                );
                fetch_count += 1;
                contexts.insert(entry.context, c);
            }
            cores.push(Core {
                code: Arc::new(code),
                local: Arc::new(local),
                readonly,
                known_words: BTreeMap::new(),
                calendar: BTreeMap::new(),
                mode: d.mode(),
                owner,
                cursor: 0,
                dma_available: 0,
                dma_cursor: 0,
                commit_used: [false; 4],
                fetch_counts: [fetch_count, 0, 0],
            });
        }
        let objects = d
            .ranges()
            .iter()
            .cloned()
            .map(ownership::Object::new)
            .collect();
        let mut fabric = fabric::Fabric::default();
        for &id in contexts.keys() {
            fabric.mailbox.insert(id, Default::default());
        }
        Ok(Self {
            installed,
            cycle: 0,
            cores,
            contexts,
            started: false,
            initialized: false,
            fixed_trace: None,
            fabric,
            stages: BTreeMap::new(),
            stopped: None,
            objects,
            ownership_sites: Default::default(),
            frozen_stage: None,
        })
    }

    fn profile(&self) -> &MachineProfile {
        self.installed.approval().profile()
    }

    fn trace(&self, context: ContextId, event: TraceKind) -> TraceRecord {
        TraceRecord {
            binding: ExecutionBinding::installed(&self.installed),
            cycle: self.cycle,
            context,
            event,
        }
    }

    fn step(&mut self) -> Result<Boundary> {
        if let Some(stop) = &self.stopped {
            return Ok(Boundary {
                trace: Vec::new(),
                stop: Some(stop.clone()),
            });
        }
        let next = self.cycle.checked_add(1).ok_or("cycle exhausted")?;
        self.started = true;
        let frozen = self.frozen_stage.take();
        let mut trace = match self.fixed_trace.take() {
            Some(fixed) => fixed,
            None => {
                let mut trace = Vec::new();
                if frozen.is_none() {
                    self.fixed_boundary(&mut trace);
                }
                trace
            }
        };
        if frozen.is_none() {
            fabric::latch(self);
            self.interrupt(&mut trace);
            fabric::publish(self, &mut trace);
            self.anchor_drained();
        }
        if let Some(fault) = self
            .contexts
            .values()
            .filter_map(|c| c.fault.as_ref())
            .find(|f| f.ready_cycle <= self.cycle)
        {
            let stop = ExecutionStop::Architectural(fault.clone());
            self.stopped = Some(stop.clone());
            self.frozen_stage = Some(frozen.unwrap_or(0));
            return Ok(Boundary {
                trace,
                stop: Some(stop),
            });
        }
        let owners: Vec<_> = self.cores.iter().map(|c| c.owner).collect();
        let selected: Vec<_> = (frozen.unwrap_or(0)..self.profile().cores())
            .filter_map(|core| self.select(core))
            .collect();
        if let Err(detail) = ownership::apply_sites(self, &selected) {
            let stop = ExecutionStop::Host(HostStop::InvalidInstallation(detail));
            self.stopped = Some(stop.clone());
            return Ok(Boundary {
                trace,
                stop: Some(stop),
            });
        }
        let packets: Vec<_> = selected
            .into_iter()
            .map(|id| (id, self.issue(id)))
            .collect();
        let mut rejected = None;
        let mut last_issue_core = None;
        let mut claims = Vec::new();
        for (id, outcome) in packets {
            last_issue_core = Some(id.core);
            let outcome = outcome.and_then(|packet| {
                let new = packet.claims(id);
                if let Some(conflict) = new
                    .iter()
                    .find(|l| claims.iter().any(|p| memory::lease_conflict(l, p)))
                {
                    return Err(Fault::at(
                        Cause::Resource,
                        conflict.base,
                        "simultaneous core issue overlaps a physical lease",
                    )
                    .into());
                }
                claims.extend(new);
                Ok(packet)
            });
            match outcome {
                Ok(packet) if packet.returning => {
                    let old_owner = owners[id.core as usize];
                    match resume::authorize(self, id, id.core, Some(old_owner), None) {
                        Ok(authorization) => {
                            let c = self.contexts.get_mut(&id).unwrap();
                            let pc = c.pc;
                            c.issues = c.issues.wrapping_add(1);
                            trace.push(self.trace(id, TraceKind::Issue { pc }));
                            resume::start_fetch(self, id, &authorization);
                        }
                        Err(error) => {
                            rejected =
                                Some(ExecutionStop::Host(HostStop::UnsupportedInstruction(error)));
                            break;
                        }
                    }
                }
                Ok(packet) => self.accept(id, packet, &mut trace),
                Err(IssueError::Fault(fault)) => self.fault(id, fault, &mut trace),
                Err(IssueError::NumericPrecision) => {
                    rejected = Some(ExecutionStop::Host(HostStop::NumericBudget));
                    break;
                }
                Err(IssueError::Unsupported(op)) => {
                    let message = format!(
                        "cycle simulator cannot yet execute {op} at {id:?} PC {}",
                        self.contexts[&id].pc
                    );
                    rejected = Some(ExecutionStop::Host(HostStop::UnsupportedInstruction(
                        message,
                    )));
                    break;
                }
            }
            if self.contexts[&id]
                .fault
                .as_ref()
                .is_some_and(|f| f.ready_cycle == self.cycle)
                && id.core + 1 < self.profile().cores()
            {
                rejected = self.contexts[&id]
                    .fault
                    .clone()
                    .map(ExecutionStop::Architectural);
                self.frozen_stage = Some(id.core + 1);
                break;
            }
        }
        if rejected.is_none() {
            self.cycle = next;
            if self.contexts.values().all(|c| c.halted) {
                rejected = Some(ExecutionStop::Halted);
            }
        }
        if let Some(core) = last_issue_core
            && rejected
                .as_ref()
                .is_some_and(|s| *s != ExecutionStop::Halted)
        {
            for (core, &owner) in self.cores.iter_mut().zip(&owners).skip(core as usize + 1) {
                core.owner = owner;
            }
        }
        if self.frozen_stage.is_some() {
            self.anchor_drained();
        }
        self.stopped = rejected.clone();
        Ok(Boundary {
            trace,
            stop: rejected,
        })
    }

    fn select(&mut self, core_id: u8) -> Option<ContextId> {
        let period = self.profile().interleave_period;
        let threads = self.profile().contexts();
        let c = &mut self.cores[core_id as usize];
        let id = |thread| ContextId {
            core: core_id,
            thread,
        };
        let live = |thread| {
            self.contexts
                .get(&id(thread))
                .filter(|s| !s.halted && s.fault.is_none() && s.port.wait.is_none())
        };
        let ready = |thread| live(thread).is_some_and(|s| s.fetch.ready <= self.cycle);
        let thread = if c.mode & 2 != 0 {
            (self.cycle % u128::from(period)) as u8
        } else {
            let next = c.owner.filter(|t| live(*t).is_some()).or_else(|| {
                (0..threads)
                    .map(|n| (n + c.cursor) % threads)
                    .find(|&t| ready(t))
            });
            c.owner = next;
            next?
        };
        ready(thread).then(|| id(thread))
    }

    fn release(&mut self, id: ContextId) {
        let threads = self.profile().contexts();
        let core = &mut self.cores[id.core as usize];
        if core.owner == Some(id.thread) {
            core.owner = None;
            core.cursor = (id.thread + 1) % threads;
        }
    }

    fn anchor_drained(&mut self) {
        let ready: Vec<_> = self
            .contexts
            .iter()
            .filter_map(|(&id, c)| {
                c.saved
                    .as_ref()
                    .filter(|s| s.anchor.is_none() && s.fault.ready_cycle <= self.cycle)
                    .map(|_| id)
            })
            .collect();
        for id in ready {
            let anchor = resume::anchor(self, id);
            self.contexts
                .get_mut(&id)
                .unwrap()
                .saved
                .as_mut()
                .unwrap()
                .anchor = Some(anchor);
        }
    }

    fn fixed_boundary(&mut self, trace: &mut Vec<TraceRecord>) {
        self.publish(trace);
        resume::advance(self);
        fabric::complete_empty(self);
        dma::service(self);
    }

    fn publish(&mut self, trace: &mut Vec<TraceRecord>) {
        let now = self.cycle;
        let mut stores = Vec::new();
        for core in &mut self.cores {
            core.commit_used = [false; 4];
        }
        for (&id, context) in &self.contexts {
            self.cores[id.core as usize].commit_used[id.thread as usize] =
                context.user().memory.commit.is_some() || context.memory.commit.is_some();
        }
        for core in &mut self.cores {
            let Some(mut ready) = core.calendar.remove(&now) else {
                continue;
            };
            // Architectural ordering is context order with preserved syllable
            // order within an accepted bundle and ordinary memory after WB.
            ready.sort_by_key(|event| event.context);
            for e in ready {
                let active = self.contexts.get_mut(&e.context).unwrap();
                let c = if e.handler { active } else { active.user_mut() };
                match e.effect {
                    Fixed::Register(w) => {
                        c.writeback(&w);
                        trace.push(TraceRecord {
                            binding: ExecutionBinding::installed(&self.installed),
                            cycle: now,
                            context: e.context,
                            event: TraceKind::Writeback(w),
                        });
                    }
                    Fixed::Miss(_) => {}
                    Fixed::CacheHit(hit) => {
                        hit.update(&mut c.cache);
                        if let Some(store) = hit.data {
                            stores.push((e.context, store));
                        }
                    }
                    Fixed::Store(store) => stores.push((e.context, store)),
                    Fixed::Commit => {
                        let (_, batch) = c.memory.commit.take().expect("scheduled commit");
                        stores.extend(batch.into_iter().map(|store| (e.context, store)));
                        c.retire_origins();
                    }
                    Fixed::Prepare {
                        slot,
                        generation,
                        fetched,
                    } => {
                        if let Some(token) = &mut c.preparations[usize::from(slot)]
                            && token.generation == generation
                            && token.pc == fetched.pc
                        {
                            token.data = Some(fetched.words);
                        }
                    }
                }
            }
        }
        for (id, store) in stores {
            let core = &mut self.cores[id.core as usize];
            let span = store.range();
            Arc::make_mut(&mut core.local)[span.clone()].copy_from_slice(&store.bytes);
            core.observe_write(span, &store.bytes);
            for (context, c) in &mut self.contexts {
                if context.core == id.core {
                    c.memory.invalidate(&store.range());
                    if let Some(saved) = &mut c.saved {
                        saved.user.memory.invalidate(&store.range());
                    }
                }
            }
            trace.push(self.trace(id, TraceKind::Publication(store.capture(id.core))));
        }
    }

    fn interrupt(&mut self, trace: &mut Vec<TraceRecord>) {
        let mut eligible = Vec::new();
        for (&id, c) in &mut self.contexts {
            c.irq_pending |= c.irq_levels;
            let pending = c.irq_pending & c.irq_mask;
            if self.cores[id.core as usize].mode & 4 != 0
                && pending != 0
                && !c.halted
                && c.saved.is_none()
                && c.fault.is_none()
                && c.memory.commit.is_none()
            {
                eligible.push((id, pending.trailing_zeros() as u8));
            }
        }
        for (id, line) in eligible {
            self.fault(
                id,
                Fault::new(Cause::interrupt(line).unwrap(), "external interrupt"),
                trace,
            );
        }
    }

    fn fault(&mut self, id: ContextId, f: Fault, trace: &mut Vec<TraceRecord>) {
        self.fault_with_progress(id, f, None, trace);
    }

    fn fault_with_progress(
        &mut self,
        id: ContextId,
        f: Fault,
        external: Option<ExternalProgress>,
        trace: &mut Vec<TraceRecord>,
    ) {
        trap::raise(self, id, f, external, trace);
    }
}

impl Machine {
    fn issue(&self, id: ContextId) -> IssueResult<IssuePacket> {
        let context = &self.contexts[&id];
        let core = &self.cores[id.core as usize];
        let profile = self.profile();
        let permits = &self.installed.permissions()[id.core as usize];
        if !trap::admitted(self, id, context) {
            return Err(Fault::new(Cause::Privilege, "unapproved handler instruction PC").into());
        }
        let pc = context.pc;
        let selected = context
            .fetch
            .bundle
            .as_ref()
            .filter(|b| b.pc == pc)
            .ok_or_else(|| {
                Fault::at(
                    Cause::Fetch,
                    pc as u64,
                    "instruction fetch has no executable bundle",
                )
            })?;
        if !context.supervisor && control::privileged_target(permits, pc) {
            return Err(
                Fault::at(Cause::Privilege, pc as u64, "user fetch of supervisor code").into(),
            );
        }
        let mut bundle = decode_with_limits(&selected.words, profile.bundle_limits())
            .ok()
            .and_then(|mut list| (list.len() == 1).then(|| list.remove(0)))
            .ok_or_else(|| Fault::at(Cause::Illegal, pc as u64, "malformed instruction bundle"))?;
        bundle.pc += pc;
        bundle.end += pc;
        for i in &mut bundle.instructions {
            i.syllable += pc;
        }
        let issue = Issue {
            id,
            state: self,
            core,
            context,
            bundle: &bundle,
            permits,
        };
        let native = permits.control.calls.contains(&pc) || permits.control.returns.contains(&pc);
        if native || permits.control.indirect.contains(&pc) {
            issue.quiet()?;
        }
        if native && context.regs.rrb != 0 {
            return Err(Fault::new(Cause::Resource, "native entry needs RRB zero").into());
        }
        let mut packet = IssuePacket {
            next: bundle.end,
            cost: 1,
            ..IssuePacket::default()
        };
        provenance::observe(&issue, &mut packet);
        for i in &bundle.instructions {
            let first_write = packet.writes.len();
            let active = issue.predicate(i.guard)?;
            if !active {
                if i.descriptor == Descriptor::Compare(1) {
                    integer::compare(i, &issue, &mut packet, false)?;
                }
            } else if integer::supports(i) {
                integer::evaluate(i, &issue, &mut packet)?;
            } else if memory::supports(i) {
                memory::evaluate(i, &issue, &mut packet)?;
            } else if vector::supports(i) {
                vector::evaluate(i, &issue, &mut packet)?;
            } else if cache::supports(i.opcode) {
                cache::evaluate(i, &issue, &mut packet)?;
            } else if dma::supports(i.opcode) {
                issue.no_epoch()?;
                dma::issue(i, &issue, &mut packet)?;
            } else if fabric::supports(i.opcode) {
                fabric::evaluate(i, &issue, &mut packet)?;
            } else {
                control::evaluate(i, &issue, &mut packet)?;
            }
            for target in packet.writes[first_write..].iter().map(|w| w.destination) {
                packet
                    .sources
                    .entry(target)
                    .or_insert_with(|| provenance::inputs(&issue, i, target, active));
            }
        }
        integer::finish_reductions(&issue, &mut packet)?;
        packet.reserve_ports(&issue)?;
        Ok(packet)
    }

    fn accept(&mut self, id: ContextId, mut packet: IssuePacket, trace: &mut Vec<TraceRecord>) {
        let pc = self.contexts[&id].pc;
        trace.push(self.trace(id, TraceKind::Issue { pc }));
        let now = self.cycle;
        let max_syllables = self.profile().max_syllables;
        let prep_latency = self.profile().preparation_cycles;
        let act_entries = self.profile().act_entries;
        let commit_cycles = self.profile().commit_cycles;
        let threads = self.profile().contexts();
        let permits = &self.installed.permissions()[id.core as usize];
        let core = &mut self.cores[id.core as usize];
        let c = self.contexts.get_mut(&id).unwrap();
        let handler = c.saved.is_some();
        if let Some(slot) = packet.discard {
            let saved = c.saved.as_mut().unwrap();
            let discarded = saved.user.port.requests.remove(&slot).unwrap();
            saved.discarded.push((pc, discarded));
            saved.user.retire_origins();
        }
        for command in packet.fabric.drain(..) {
            match command {
                fabric::Command::Submit(request) => {
                    let key = request.state.key;
                    let slot = fabric::slot(key);
                    c.port.sequence = key.sequence;
                    c.port.generations[slot as usize] = key.tag.generation;
                    c.port.requests.insert(slot, request);
                }
                fabric::Command::Start(wait) => {
                    c.port.wait_sequence = wait.state.sequence;
                    c.port.wait = Some(wait);
                    c.entry = crate::v1::verify::entry::EntryKind::ControlFlow;
                    if core.mode & 2 == 0 {
                        core.cursor = (id.thread + 1) % threads;
                    }
                    return;
                }
            }
        }
        if let Some((reg, value)) = packet.special {
            match reg {
                1 => core.mode = value as u8,
                16 => c.tvec = value as usize,
                23 => c.supervisor = value != 0,
                24..=27 => c.waits[usize::from(reg - 24)] = value,
                28 => c.irq_mask = value as u16,
                29 => c.irq_pending &= !(value as u16),
                17 | 22 | 32..=34 => trap::write(c, reg, value),
                _ => unreachable!("validated serial write"),
            }
        }
        c.memory.accept(&mut packet, act_entries);
        if let Some(commit) = packet.store_control {
            let stores = c.memory.buffered.take().unwrap_or_default();
            if commit {
                let at = now + u128::from(commit_cycles);
                c.memory.commit = Some((at, stores));
                core.reserve(at, id, handler, Fixed::Commit);
            }
        }
        let appended = std::mem::take(&mut packet.append);
        if !appended.is_empty() {
            c.memory
                .buffered
                .get_or_insert_with(Vec::new)
                .extend(appended.iter().cloned());
        }
        for w in &packet.writes {
            match w.destination.bank {
                Bank::Scalar => c.forget_scalar(w.destination.index),
                Bank::Predicate => c.forget_predicate(w.destination.index),
                _ => {}
            }
        }
        let unchanged = |c: &crate::v1::verify::model::Condition| {
            !packet.writes.iter().any(|w| {
                w.destination.bank == Bank::Scalar
                    && [c.left, c.right].contains(&w.destination.index)
            })
        };
        for (p, mut requirements) in packet.requirements {
            for facts in &mut requirements {
                facts.retain(unchanged);
            }
            c.requirements[p as usize] = requirements;
        }
        for (p, rem) in packet.comparisons {
            if p != 0
                && !packet.writes.iter().any(|w| {
                    w.destination.bank == Bank::Scalar
                        && [rem.left, rem.right].contains(&w.destination.index)
                })
            {
                c.conditions[p as usize] = Some(rem);
            }
        }
        for w in packet.writes {
            if w.destination.bank == Bank::Branch {
                c.preparations[w.destination.index as usize] = None;
            }
            core.reserve(w.ready_cycle, id, handler, Fixed::Register(w));
        }
        for change in packet.cache_effects {
            change.apply(&mut c.cache);
        }
        for (destination, at) in packet.misses {
            core.reserve(at, id, handler, Fixed::Miss(destination));
        }
        for hit in packet.cache_hits {
            core.reserve(hit.ready, id, handler, Fixed::CacheHit(hit));
        }
        for store in packet.stores {
            core.reserve(now + 1, id, handler, Fixed::Store(store));
        }
        if let Some((slot, fetched)) = packet.prepare {
            let index = usize::from(slot);
            c.generations[index] += 1;
            let generation = c.generations[index];
            let ready = now + u128::from(prep_latency);
            c.preparations[index] = Some(Token {
                pc: fetched.pc,
                generation,
                ready,
                data: None,
            });
            core.reserve(
                ready,
                id,
                handler,
                Fixed::Prepare {
                    slot,
                    generation,
                    fetched,
                },
            );
            core.count_fetch(1);
        }
        c.loop_enabled |= packet.count_loop;
        if let Some(interval) = packet.loop_interval {
            c.loop_interval = Some(interval);
        }
        // Sample the next bundle before the current issue updates the
        // direct-mapped buffer. Prepared transfers already own their data.
        let next = if packet.halt {
            None
        } else if packet.prepared.is_some() {
            packet.prepared.take()
        } else {
            let from_loop = c.loop_bundle(packet.next, max_syllables);
            if from_loop.is_some() {
                core.count_fetch(2);
                from_loop
            } else {
                core.count_fetch(0);
                core.code.bundle(packet.next, permits, max_syllables)
            }
        };
        if c.loop_enabled && !c.loop_words.is_empty() {
            let old = c.fetch.bundle.as_ref().unwrap();
            let capacity = c.loop_words.len();
            for (offset, &word) in old.words.iter().enumerate() {
                let pc = old.pc + offset;
                c.loop_words[pc % capacity] = Some((pc, word));
            }
        }
        c.issues = c.issues.wrapping_add(1);
        c.continuations |= packet.call;
        c.fetch = FetchLatch {
            ready: now + u128::from(packet.cost),
            bundle: next,
        };
        c.halted = packet.halt;
        if packet.halt {
            self.release(id);
            trace.push(self.trace(id, TraceKind::Halt));
        } else {
            c.pc = packet.next;
            c.entry = crate::v1::verify::entry::EntryKind::ControlFlow;
        }
        self.contexts.get_mut(&id).unwrap().retire_origins();
        if !appended.is_empty() {
            for (actor, context) in &mut self.contexts {
                if actor.core == id.core {
                    for store in &appended {
                        context.memory.invalidate(&store.range());
                        if let Some(saved) = &mut context.saved {
                            saved.user.memory.invalidate(&store.range());
                        }
                    }
                }
            }
        }
    }
}

impl Context {
    fn loop_bundle(&self, pc: usize, limit: u8) -> Option<Fetched> {
        let interval = self.loop_interval.as_ref()?;
        if self.loop_words.is_empty() || !interval.contains(&pc) {
            return None;
        }
        let mut words = Vec::new();
        for at in pc..(pc + usize::from(limit)).min(interval.end) {
            let (tag, word) = self.loop_words[at % self.loop_words.len()]?;
            if tag != at {
                return None;
            }
            words.push(word);
            if word >> 31 != 0 {
                return Some(Fetched {
                    pc,
                    words: words.into(),
                });
            }
        }
        None
    }
}

impl Machine {
    fn bank_snapshot(&self, id: ContextId, c: &Context, handler: bool) -> BankSnapshot {
        let core = &self.cores[id.core as usize];
        let pending = core
            .calendar
            .values()
            .flatten()
            .filter_map(|e| match &e.effect {
                Fixed::Register(w) if e.context == id && e.handler == handler => Some(w.clone()),
                _ => None,
            })
            .collect();
        let preparations = c
            .preparations
            .iter()
            .enumerate()
            .filter_map(|(slot, token)| {
                let token = token.as_ref()?;
                let words = if let Some(data) = &token.data {
                    data.to_vec()
                } else {
                    core.calendar.get(&token.ready)?.iter().find_map(|event| {
                        match &event.effect {
                            Fixed::Prepare {
                                slot: s,
                                generation,
                                fetched,
                            } if event.context == id
                                && event.handler == handler
                                && *s as usize == slot
                                && *generation == token.generation =>
                            {
                                Some(fetched.words.to_vec())
                            }
                            _ => None,
                        }
                    })?
                };
                Some(PreparationState {
                    slot: slot as u8,
                    pc: token.pc,
                    generation: token.generation,
                    ready_cycle: token.ready,
                    words,
                })
            })
            .collect();
        BankSnapshot {
            registers: c.regs.clone(),
            pending,
            act: c.memory.act.iter().cloned().collect(),
            store_epoch: c
                .memory
                .buffered
                .as_ref()
                .map(|s| s.iter().map(|r| r.capture(id.core)).collect()),
            commit: c
                .memory
                .commit
                .as_ref()
                .map(|(at, s)| (*at, s.iter().map(|r| r.capture(id.core)).collect())),
            requests: c.port.requests.values().map(|r| r.state.clone()).collect(),
            preparations,
            loop_buffer_enabled: c.loop_enabled,
            loop_interval: c.loop_interval.as_ref().map(|r| (r.start, r.end)),
            loop_words: c
                .loop_words
                .iter()
                .enumerate()
                .filter_map(|(i, entry)| entry.map(|(pc, word)| (i as u16, pc, word)))
                .collect(),
            preparation_generation: c.generations,
            cache_config: c.cache.as_ref().map(cache::Cache::geometry),
            cache_lines: c
                .cache
                .as_ref()
                .map_or_else(Vec::new, cache::Cache::snapshot),
            supervisor: c.supervisor,
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            binding: ExecutionBinding::installed(&self.installed),
            contexts: self
                .contexts
                .iter()
                .map(|(&id, c)| self.context_snapshot(id, c))
                .collect(),
            cores: self
                .cores
                .iter()
                .enumerate()
                .map(|(id, c)| CoreSnapshot {
                    core: id as u8,
                    cycle: self.cycle,
                    owner: c.owner,
                    cursor: c.cursor,
                    mode: c.mode,
                    fetch_counts: c.fetch_counts,
                    fetch: None,
                })
                .collect(),
            memory: self
                .cores
                .iter()
                .enumerate()
                .map(|(id, c)| MemoryBytes {
                    space: AddressSpace::Local(id as u8),
                    base: 0,
                    bytes: c.local.as_ref().clone(),
                })
                .chain(self.fabric.snapshot(self.profile()))
                .chain(self.stages.values().map(|s| MemoryBytes {
                    space: AddressSpace::InstructionStaging(s.id.owner.core),
                    base: s.destination,
                    bytes: s.bytes.to_vec(),
                }))
                .collect(),
            mailboxes: self.fabric.mailbox.values().flatten().cloned().collect(),
            ownership: self
                .objects
                .iter()
                .map(ownership::Object::snapshot)
                .collect(),
        }
    }

    fn context_snapshot(&self, id: ContextId, c: &Context) -> ContextSnapshot {
        let core = &self.cores[id.core as usize];
        let delay = c.fetch.ready.saturating_sub(self.cycle) as u64;
        let phase = if c.halted {
            ContextPhase::Halted
        } else if c
            .fault
            .as_ref()
            .or_else(|| c.saved.as_ref().map(|u| &u.fault))
            .is_some_and(|f| f.ready_cycle > self.cycle)
        {
            ContextPhase::Draining
        } else if c.fault.is_some() {
            ContextPhase::Faulted
        } else if c.saved.is_some() {
            ContextPhase::Handler
        } else if c.port.wait.is_some() {
            ContextPhase::Waiting
        } else if delay != 0 {
            ContextPhase::Delayed
        } else {
            ContextPhase::Ready
        };
        let user = c.user();
        let csr = (0..=42)
            .filter_map(|reg| control::csr(reg, self, id, c, core).map(|value| (reg, value)))
            .collect();
        ContextSnapshot {
            context: id,
            pc: c.pc,
            issue_count: c.issues,
            phase,
            bank: self.bank_snapshot(id, c, c.saved.is_some()),
            wait: c.port.wait.as_ref().map(|w| w.state.clone()),
            remaining_delay: delay,
            suspended: c.saved.as_ref().map(|saved| SuspendedSnapshot {
                bank: self.bank_snapshot(id, user, false),
                pc: user.pc,
                wait: user.port.wait.as_ref().map(|w| w.state.clone()),
                remaining_delay: saved.delay,
                fault: saved.fault.clone(),
                discarded: saved
                    .discarded
                    .iter()
                    .map(|(_, request)| request.state.progress)
                    .collect(),
                latched_message: user.port.wait.as_ref().and_then(|w| w.message.clone()),
                wait_expired: user.port.wait.as_ref().is_some_and(|w| w.expired),
            }),
            csr,
            tag_generations: user.port.generations,
            next_request_sequence: user.port.sequence,
            next_wait_sequence: user.port.wait_sequence,
            interrupt_levels: c.irq_levels,
        }
    }
}
