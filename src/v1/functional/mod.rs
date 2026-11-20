//! Independent functional evaluator for installed V1 images.
mod backend;
mod cache;
pub use backend::FunctionalCheckpoint;
mod control;
mod dma;
mod exp2;
mod fabric;
mod float;
mod integer;
mod memory;
mod ownership;
mod provenance;
mod resume;
mod trap;
mod vector;

use super::{
    Bank, Bundle, Instruction, Opcode, Register,
    deployment::ContextId,
    diagnostic::{Cause, FaultRecord, HostStop},
    execution::{
        AddressSpace, BankSnapshot, ContextPhase, ContextSnapshot, CoreSnapshot, ExecutionBinding,
        ExecutionStop, Lease, MemoryBytes, OwnershipSnapshot, PendingResult, PreparationState,
        Snapshot, TraceKind, TraceRecord,
    },
    install::{
        ContextStop, Continuations, InstallUpdate, InstallationBackend, InstallationBoundary,
        InstalledDeployment, StageId, StagedCode,
    },
    verify::resume::ResumeRegisters,
};
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const MAX_LOCAL_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Default)]
struct Word {
    bits: u64,
    poison: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Problem {
    cause: Cause,
    address: Option<u64>,
    message: &'static str,
}

impl Problem {
    fn new(cause: Cause, message: &'static str) -> Self {
        Self {
            cause,
            address: None,
            message,
        }
    }

    fn at(cause: Cause, address: u64, message: &'static str) -> Self {
        Self {
            cause,
            address: Some(address),
            message,
        }
    }
}

type Issued<T> = std::result::Result<T, Problem>;

#[derive(Clone)]
struct Fetch {
    pc: usize,
    words: Vec<u32>,
}

#[derive(Clone)]
struct Context {
    pc: usize,
    issue: u64,
    issue_at: u128,
    halted: bool,
    fault: Option<FaultRecord>,
    entry: crate::v1::verify::entry::EntryKind,
    trap: trap::Control,
    suspended: Option<Box<trap::Suspension>>,
    registers: ResumeRegisters,
    supervisor: bool,
    pending: Vec<PendingResult>,
    preparations: [Option<PreparationState>; 8],
    prep_generations: [u128; 8],
    loop_buffer: Vec<Option<(usize, u32)>>,
    loop_enabled: bool,
    loop_interval: Option<(usize, usize)>,
    fetch: Option<Fetch>,
    retained_continuations: bool,
    provenance: provenance::Provenance,
    predicates: [provenance::Predicate; 16],
    memory: memory::ContextMemory,
    waits: [u64; 4],
    cache: cache::State,
    cache_hits: Vec<(u128, usize, usize, bool)>,
    cache_miss_results: Vec<(Register, u128)>,
    asynchronous: fabric::Async,
}

impl Context {
    fn new(pc: usize, startup: u8, loop_words: u16, waits: [u64; 4]) -> Self {
        Self {
            pc,
            issue: 0,
            issue_at: u128::from(startup),
            halted: false,
            fault: None,
            entry: crate::v1::verify::entry::EntryKind::Bootstrap,
            trap: trap::Control::default(),
            suspended: None,
            registers: ResumeRegisters {
                scalar: [0; 64],
                scalar_poison: [false; 64],
                vector: [[0; 4]; 32],
                vector_poison: [false; 32],
                predicate: std::array::from_fn(|i| i == 0),
                branch: [0; 8],
                lc: 0,
                ec: 0,
                rrb: 0,
            },
            supervisor: true,
            pending: Vec::new(),
            preparations: std::array::from_fn(|_| None),
            prep_generations: [0; 8],
            loop_buffer: vec![None; usize::from(loop_words)],
            loop_enabled: false,
            loop_interval: None,
            fetch: None,
            retained_continuations: false,
            provenance: provenance::Provenance::default(),
            predicates: std::array::from_fn(|_| provenance::Predicate::default()),
            memory: memory::ContextMemory::default(),
            waits,
            cache: cache::State::default(),
            cache_hits: vec![],
            cache_miss_results: vec![],
            asynchronous: fabric::Async::default(),
        }
    }

    fn physical(&self, bank: Bank, logical: u8) -> Register {
        let index = match bank {
            Bank::Scalar if logical >= 32 => 32 + ((logical - 32 + self.registers.rrb) & 31),
            Bank::Vector if logical >= 16 => 16 + ((logical - 16 + self.registers.rrb) & 15),
            Bank::Predicate if logical >= 8 => 8 + ((logical - 8 + self.registers.rrb) & 7),
            _ => logical,
        };
        Register::new(bank, index)
    }

    fn ready(&self, reg: Register) -> Issued<()> {
        if self.pending.iter().any(|w| w.destination == reg)
            || self.cache_miss_results.iter().any(|(r, _)| *r == reg)
        {
            return Err(Problem::new(
                Cause::Resource,
                "physical register has a pending result",
            ));
        }
        Ok(())
    }

    fn word(&self, r: u8) -> Issued<Word> {
        let reg = self.physical(Bank::Scalar, r);
        self.ready(reg)?;
        let n = usize::from(reg.index);
        Ok(Word {
            bits: self.registers.scalar[n],
            poison: self.registers.scalar_poison[n],
        })
    }

    fn pred(&self, p: u8) -> Issued<bool> {
        let reg = self.physical(Bank::Predicate, p);
        self.ready(reg)?;
        Ok(self.registers.predicate[usize::from(reg.index)])
    }

    fn vector(&self, v: u8) -> Issued<([u64; 4], bool)> {
        let reg = self.physical(Bank::Vector, v);
        self.ready(reg)?;
        let n = usize::from(reg.index);
        Ok((self.registers.vector[n], self.registers.vector_poison[n]))
    }

    fn control(&self, bank: Bank, index: u8) -> Issued<u64> {
        self.ready(Register::new(bank, index))?;
        Ok(match bank {
            Bank::Branch => self.registers.branch[usize::from(index)],
            Bank::Lc => self.registers.lc,
            Bank::Ec => self.registers.ec,
            Bank::Rrb => u64::from(self.registers.rrb),
            _ => unreachable!(),
        })
    }

    fn quiet(&self) -> bool {
        self.pending.is_empty()
            && self.cache_miss_results.is_empty()
            && self.memory.quiet()
            && self.asynchronous.requests.is_empty()
            && self.asynchronous.wait.is_none()
    }

    fn user(&self) -> &Self {
        self.suspended.as_ref().map_or(self, |s| &s.user)
    }

    fn user_async_mut(&mut self) -> &mut fabric::Async {
        match &mut self.suspended {
            Some(saved) => &mut saved.user.asynchronous,
            None => &mut self.asynchronous,
        }
    }

    fn forget_predicates_for(&mut self, scalar: u8) {
        let depends = |cmp: &provenance::Comparison| [cmp.left, cmp.right].contains(&scalar);
        for p in &mut self.predicates {
            if p.condition.as_ref().is_some_and(depends) {
                p.condition = None;
            }
            for facts in &mut p.requirements {
                facts.retain(|cmp| !depends(cmp));
            }
        }
    }

    fn forget_predicate(&mut self, pred: u8) {
        self.predicates[pred as usize] = provenance::Predicate::default();
        for p in &mut self.predicates {
            if p.complement == Some(pred) {
                p.complement = None;
            }
        }
    }

    fn invalidate(&mut self, store: &memory::Store) {
        self.memory.invalidate_range(store);
        self.provenance.invalidate(store.range());
    }

    fn forget_scalar(&mut self, index: u8) {
        self.memory.act.retain(|a| a.scalar != index);
        self.forget_predicates_for(index);
        self.provenance.clear(Register::new(Bank::Scalar, index));
    }

    fn publish(&mut self, result: &PendingResult) {
        let n = usize::from(result.destination.index);
        let value = result.value[0];
        match result.destination.bank {
            Bank::Scalar => {
                self.registers.scalar[n] = value;
                self.registers.scalar_poison[n] = result.poisoned;
            }
            Bank::Vector => {
                self.registers.vector[n] = result.value;
                self.registers.vector_poison[n] = result.poisoned;
            }
            Bank::Predicate => self.registers.predicate[n] = value != 0,
            Bank::Branch => self.registers.branch[n] = value,
            Bank::Lc => self.registers.lc = value,
            Bank::Ec => self.registers.ec = value,
            Bank::Rrb => self.registers.rrb = value as u8,
            Bank::Special => unreachable!(),
        }
    }

    fn snapshot(
        &self,
        id: ContextId,
        cycle: u128,
        core: &Core,
        binding: ExecutionBinding,
    ) -> ContextSnapshot {
        let remaining = self.issue_at.saturating_sub(cycle) as u64;
        let fault = self.fault.as_ref();
        let mut csr = BTreeMap::from([
            (0, cycle as u64),
            (1, u64::from(core.mode)),
            (5, self.issue),
            (6, u64::from(id.core)),
            (7, u64::from(id.thread)),
            (23, u64::from(self.supervisor)),
            (24, self.waits[0]),
            (25, self.waits[1]),
            (26, self.waits[2]),
            (27, self.waits[3]),
            (40, core.fetch_counts[0]),
            (41, core.fetch_counts[1]),
            (42, core.fetch_counts[2]),
        ]);
        let r = &self.registers;
        csr.extend([
            (2, r.lc),
            (3, r.ec),
            (4, u64::from(r.rrb)),
            (
                30,
                u64::from_le_bytes(binding.installation.profile[..8].try_into().unwrap()),
            ),
            (31, binding.installation.epoch as u64),
        ]);
        csr.extend(r.branch.iter().enumerate().map(|(n, &v)| (8 + n as u8, v)));
        csr.extend(
            (16..=39).filter_map(|reg| trap::read(self, reg).ok().flatten().map(|v| (reg, v))),
        );
        let user = self.user();
        ContextSnapshot {
            context: id,
            pc: self.pc,
            issue_count: self.issue,
            phase: if self.halted {
                ContextPhase::Halted
            } else if fault.is_some_and(|f| cycle < f.ready_cycle)
                || self
                    .suspended
                    .as_ref()
                    .is_some_and(|s| cycle < s.fault.ready_cycle)
            {
                ContextPhase::Draining
            } else if fault.is_some() {
                ContextPhase::Faulted
            } else if self.suspended.is_some() {
                ContextPhase::Handler
            } else if self.asynchronous.wait.is_some() {
                ContextPhase::Waiting
            } else if remaining != 0 {
                ContextPhase::Delayed
            } else {
                ContextPhase::Ready
            },
            bank: self.bank_snapshot(id),
            wait: self.asynchronous.wait.as_ref().map(|w| w.state.clone()),
            remaining_delay: remaining,
            suspended: self
                .suspended
                .as_ref()
                .map(|s| super::execution::SuspendedSnapshot {
                    bank: s.user.bank_snapshot(id),
                    pc: s.user.pc,
                    wait: s.user.asynchronous.wait.as_ref().map(|w| w.state.clone()),
                    remaining_delay: s.delay,
                    fault: s.fault.clone(),
                    discarded: s.discarded.iter().map(|(_, r)| r.state.progress).collect(),
                    latched_message: s
                        .user
                        .asynchronous
                        .wait
                        .as_ref()
                        .and_then(|w| w.message.clone()),
                    wait_expired: s.user.asynchronous.wait.as_ref().is_some_and(|w| w.expired),
                }),
            csr,
            tag_generations: user.asynchronous.generations,
            next_request_sequence: user.asynchronous.next,
            next_wait_sequence: user.asynchronous.next_wait,
            interrupt_levels: self.trap.levels,
        }
    }

    fn bank_snapshot(&self, id: ContextId) -> BankSnapshot {
        let (cache_config, cache_lines) = self.cache.snapshot();
        BankSnapshot {
            registers: self.registers.clone(),
            pending: self.pending.clone(),
            act: self.memory.act.iter().cloned().collect(),
            store_epoch: self
                .memory
                .stores
                .as_ref()
                .map(|s| s.iter().map(|w| w.snapshot(id.core)).collect()),
            commit: self
                .memory
                .commit
                .as_ref()
                .map(|(at, s)| (*at, s.iter().map(|w| w.snapshot(id.core)).collect())),
            requests: self
                .asynchronous
                .requests
                .values()
                .map(|r| r.state.clone())
                .collect(),
            preparations: self.preparations.iter().flatten().cloned().collect(),
            loop_buffer_enabled: self.loop_enabled,
            loop_interval: self.loop_interval,
            loop_words: self
                .loop_buffer
                .iter()
                .enumerate()
                .filter_map(|(n, word)| word.map(|(pc, w)| (n as u16, pc, w)))
                .collect(),
            preparation_generation: self.prep_generations,
            cache_config,
            cache_lines,
            supervisor: self.supervisor,
        }
    }
}

#[derive(Clone)]
struct Core {
    mode: u8,
    owner: Option<u8>,
    cursor: u8,
    dma_cursor: usize,
    dma_available: u64,
    fetch_counts: [u64; 3],
    local: Arc<Vec<u8>>,
    rom: Arc<BTreeMap<usize, Fetch>>,
    read_only: Vec<(usize, usize)>,
    observed_words: BTreeMap<u64, u64>,
    pending_stores: Vec<(u128, ContextId, memory::Store)>,
}

#[derive(Clone)]
struct Machine {
    installed: InstalledDeployment,
    cycle: u128,
    cores: Vec<Core>,
    contexts: BTreeMap<ContextId, Context>,
    fabric: fabric::Fabric,
    objects: Vec<ownership::Object>,
    applied_sites: BTreeSet<usize>,
    mailboxes: BTreeMap<ContextId, std::collections::VecDeque<super::execution::MailboxEntry>>,
    stages: BTreeMap<(ContextId, u8, u128), StagedCode>,
    initialized: bool,
    pending_boundary: Option<Vec<TraceRecord>>,
    stopped_boundary: Option<u8>,
    commit_used: Vec<[bool; 4]>,
}

#[derive(Default)]
struct Changes {
    writes: Vec<PendingResult>,
    comparisons: BTreeMap<u8, integer::Reduction>,
    predicates: Vec<(u8, provenance::Predicate)>,
    dependencies: BTreeMap<Register, provenance::Dependencies>,
    speculation: Vec<(Register, provenance::Origin)>,
    checks: Vec<(provenance::Dependencies, usize)>,
    bounded: Option<provenance::Provenance>,
    memory: memory::Effects,
    fabric: Vec<fabric::Effect>,
    cache: Vec<cache::Effect>,
    cache_stores: Vec<(u128, memory::Store)>,
    cache_sets: Vec<Lease>,
    cache_miss_results: Vec<(Register, u128)>,
    memory_claims: Vec<Lease>,
    buffered_writes: Vec<memory::Store>,
    prepare: Option<PreparationState>,
    enable_loop: bool,
    interval: Option<(usize, usize)>,
    prepared_fetch: Option<Fetch>,
    next: usize,
    duration: u64,
    halt: bool,
    call: bool,
    mode: Option<u8>,
    supervisor: Option<bool>,
    wait_budget: Option<(usize, u64)>,
    trap: Option<trap::Effect>,
}

impl Changes {
    fn claim_memory(&mut self, l: &Lease) -> Issued<()> {
        if self
            .memory_claims
            .iter()
            .any(|prior| ownership::conflict(prior, l))
        {
            return Err(Problem::at(
                Cause::Data,
                l.base,
                "active local footprints or leases overlap in one bundle",
            ));
        }
        self.memory_claims.push(l.clone());
        Ok(())
    }

    fn reserve_miss_result(&mut self, c: &Context, reg: Register, ready: u128) -> Issued<()> {
        if reg.index == 0 {
            return Ok(());
        }
        c.ready(reg)?;
        if self.writes.iter().any(|w| w.destination == reg)
            || self.cache_miss_results.iter().any(|(r, _)| *r == reg)
        {
            return Err(Problem::new(
                Cause::Resource,
                "cache result conflicts with another physical destination",
            ));
        }
        self.cache_miss_results.push((reg, ready));
        Ok(())
    }
    fn claim_cache_set(&mut self, l: &Lease) -> Issued<()> {
        let exclusive = Lease {
            write: true,
            ..l.clone()
        };
        if self
            .cache_sets
            .iter()
            .any(|prior| ownership::conflict(prior, &exclusive))
        {
            return Err(Problem::new(
                Cause::Resource,
                "same-bundle cache set conflict",
            ));
        }
        self.cache_sets.push(exclusive);
        Ok(())
    }

    fn write(
        &mut self,
        c: &Context,
        dest: Register,
        bits: [u64; 4],
        poison: bool,
        at: u128,
    ) -> Issued<()> {
        if matches!(dest.bank, Bank::Scalar | Bank::Predicate) && dest.index == 0 {
            return Ok(());
        }
        c.ready(dest)?;
        if self.writes.iter().any(|w| w.destination == dest)
            || self.cache_miss_results.iter().any(|(r, _)| *r == dest)
        {
            return Err(Problem::new(
                Cause::Resource,
                "bundle writes the same physical destination twice",
            ));
        }
        self.writes.push(PendingResult {
            destination: dest,
            ready_cycle: at,
            value: bits,
            poisoned: poison,
        });
        Ok(())
    }

    fn scalar(&mut self, c: &Context, rd: u8, word: Word, at: u128) -> Issued<()> {
        self.write(
            c,
            c.physical(Bank::Scalar, rd),
            [word.bits, 0, 0, 0],
            word.poison,
            at,
        )
    }

    fn narrow(&mut self, c: &Context, dest: Register, value: u64, at: u128) -> Issued<()> {
        self.write(c, dest, [value, 0, 0, 0], false, at)
    }
}

/// One accepted, idle, or stopped architectural boundary. Trace storage is
/// streamed to the caller and does not grow with the execution budget.
#[derive(Debug)]
pub struct Boundary {
    pub trace: Vec<TraceRecord>,
    pub stop: Option<ExecutionStop>,
}

/// First production backend for the installed-image interface. Admission checks
/// the explicit implemented instruction subset before any machine state changes.
#[derive(Default)]
pub struct Functional {
    machine: Option<Machine>,
    epoch: u128,
    revision: u128,
}

impl Functional {
    fn current(&self, installed: &InstalledDeployment) -> Result<&Machine> {
        installed.check_current(self.machine.as_ref().map(|m| m.installed.identity()))?;
        Ok(self.machine.as_ref().unwrap())
    }

    pub fn snapshot(&self, installed: &InstalledDeployment) -> Result<Snapshot> {
        let machine = self.current(installed)?;
        Ok(machine.snapshot())
    }

    pub fn step(&mut self, installed: &InstalledDeployment) -> Result<Boundary> {
        self.current(installed)?;
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("backend revision exhausted")?;
        let boundary = self.machine.as_mut().unwrap().step()?;
        self.revision = revision;
        Ok(boundary)
    }

    pub fn run(
        &mut self,
        installed: &InstalledDeployment,
        cycles: u64,
        mut trace: impl FnMut(&TraceRecord),
    ) -> Result<ExecutionStop> {
        self.current(installed)?;
        for _ in 0..cycles {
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

impl InstallationBackend for Functional {
    fn installation_boundary(&self) -> InstallationBoundary {
        let contexts = self
            .machine
            .iter()
            .flat_map(|m| &m.contexts)
            .map(|(id, c)| ContextStop {
                context: *id,
                stopped: c.halted || c.fault.is_some(),
                pending_writes: !c.pending.is_empty()
                    || self.machine.as_ref().unwrap().cores[usize::from(id.core)]
                        .pending_stores
                        .iter()
                        .any(|(_, owner, _)| owner == id),
                live_requests: !c.user().asynchronous.requests.is_empty(),
                live_leases: c.user().memory.commit.is_some()
                    || c.user()
                        .asynchronous
                        .requests
                        .values()
                        .any(|r| !r.state.leases.is_empty()),
                open_store_epoch: c.user().memory.stores.is_some(),
                committing: c.user().memory.commit.is_some(),
                active_cache_work: !c.cache_hits.is_empty() || !c.cache_miss_results.is_empty(),
                dirty_cache: c.user().cache.dirty(),
                suspended_pc: c
                    .suspended
                    .as_ref()
                    .map(|s| s.user.pc)
                    .or_else(|| c.fault.as_ref().map(|f| f.pc)),
                waiting: c.user().asynchronous.wait.is_some(),
                remaining_delay: if c.halted || c.fault.is_some() {
                    0
                } else {
                    c.issue_at
                        .saturating_sub(self.machine.as_ref().unwrap().cycle)
                        as u64
                },
                continuations: if c.retained_continuations {
                    Continuations::Unknown
                } else {
                    Continuations::Empty
                },
            })
            .collect();
        InstallationBoundary {
            revision: self.revision,
            last_epoch: self.epoch,
            current: self.machine.as_ref().map(|m| m.installed.identity()),
            contexts,
            shared_work_pending: self.machine.as_ref().is_some_and(|m| {
                m.mailboxes.values().any(|q| !q.is_empty())
                    || m.objects.iter().any(|o| {
                        matches!(
                            o.owner,
                            ownership::Owner::Transferring { .. }
                                | ownership::Owner::Released { .. }
                        )
                    })
            }),
        }
    }

    fn staged_code(&self, id: StageId) -> Result<StagedCode> {
        self.machine
            .as_ref()
            .and_then(|m| m.stages.get(&(id.owner, id.tag, id.generation)))
            .cloned()
            .ok_or_else(|| "no consumed staging ticket at the installed epoch".into())
    }

    fn commit_installation(
        &mut self,
        observed: &InstallationBoundary,
        update: InstallUpdate<'_>,
    ) -> Result<()> {
        if self.installation_boundary() != *observed {
            return Err("functional installation boundary changed".into());
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("backend revision exhausted")?;
        let (epoch, machine) = match update {
            InstallUpdate::Activate {
                deployment,
                consumed,
            } => {
                for &stage in consumed {
                    self.staged_code(stage)?;
                }
                (
                    deployment.identity().epoch,
                    Some(Machine::new(deployment.clone())?),
                )
            }
            InstallUpdate::Remove { epoch } => (epoch, None),
        };
        self.epoch = epoch;
        self.revision = revision;
        self.machine = machine;
        Ok(())
    }
}

impl Machine {
    fn new(installed: InstalledDeployment) -> Result<Self> {
        let profile = installed.approval().profile();
        let local_size =
            usize::try_from(profile.local_bytes()).map_err(|_| "local size exceeds host")?;
        if local_size.saturating_mul(usize::from(profile.cores())) > MAX_LOCAL_BYTES {
            return Err("functional local store exceeds host memory budget".into());
        }
        let deployment = installed.approval().images()[0].image().deployment();
        let contexts = deployment
            .entries()
            .iter()
            .map(|entry| {
                (
                    entry.context,
                    Context::new(
                        entry.pc,
                        profile.fetch_startup,
                        profile.loop_words,
                        deployment.waits(),
                    ),
                )
            })
            .collect();
        let mut cores = Vec::new();
        for core in 0..profile.cores() {
            let owner = deployment
                .entries()
                .iter()
                .find(|e| e.context.core == core)
                .map(|e| e.context.thread);
            let mut state = Core {
                mode: deployment.mode(),
                owner,
                cursor: 0,
                dma_cursor: 0,
                dma_available: 0,
                fetch_counts: [0; 3],
                local: Arc::new(vec![0; local_size]),
                rom: Arc::new(BTreeMap::new()),
                read_only: vec![],
                observed_words: BTreeMap::new(),
                pending_stores: vec![],
            };
            if let Some(image) = installed.image(core) {
                for r in image.regions() {
                    if r.executable {
                        let words: Vec<_> = r
                            .bytes
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|b| u32::from_le_bytes(*b))
                            .collect();
                        for b in super::decode::decode_with_limits(&words, profile.bundle_limits())?
                        {
                            for inst in &b.instructions {
                                if !(integer::supports(inst)
                                    || control::supports(inst)
                                    || memory::supports(inst)
                                    || vector::supports(inst)
                                    || fabric::supports(inst)
                                    || cache::supports(inst))
                                {
                                    return Err(format!(
                                        "functional interpreter does not support {} at core {core} PC {}",
                                        inst.opcode.spec().name,
                                        r.base + b.pc as u64
                                    ));
                                }
                            }
                            let pc = r.base as usize + b.pc;
                            Arc::make_mut(&mut state.rom).insert(
                                pc,
                                Fetch {
                                    pc,
                                    words: words[b.pc..b.end].to_vec(),
                                },
                            );
                        }
                    } else {
                        let start = r.base as usize;
                        let end = start + r.bytes.len();
                        Arc::make_mut(&mut state.local)[start..end].copy_from_slice(&r.bytes);
                        if !r.writable {
                            state.read_only.push((start, end));
                        }
                    }
                }
                state.fetch_counts[0] = deployment
                    .entries()
                    .iter()
                    .filter(|entry| entry.context.core == core)
                    .count() as u64;
            }
            cores.push(state);
        }
        let objects = deployment
            .ranges()
            .iter()
            .map(|r| ownership::Object {
                range: *r,
                owner: ownership::Owner::Held(r.context),
            })
            .collect();
        let mailboxes = (0..profile.cores())
            .flat_map(|core| {
                (0..4).map(move |thread| {
                    (
                        ContextId { core, thread },
                        std::collections::VecDeque::new(),
                    )
                })
            })
            .collect();
        Ok(Self {
            installed: installed.clone(),
            cycle: 0,
            cores,
            contexts,
            fabric: fabric::Fabric::default(),
            objects,
            applied_sites: BTreeSet::new(),
            mailboxes,
            stages: BTreeMap::new(),
            initialized: false,
            pending_boundary: None,
            stopped_boundary: None,
            commit_used: vec![[false; 4]; profile.cores() as usize],
        })
    }

    fn trace(&self, context: ContextId, event: TraceKind) -> TraceRecord {
        TraceRecord {
            binding: ExecutionBinding::installed(&self.installed),
            cycle: self.cycle,
            context,
            event,
        }
    }

    fn snapshot(&self) -> Snapshot {
        let binding = ExecutionBinding::installed(&self.installed);
        Snapshot {
            binding,
            contexts: self
                .contexts
                .iter()
                .map(|(id, c)| {
                    c.snapshot(*id, self.cycle, &self.cores[usize::from(id.core)], binding)
                })
                .collect(),
            cores: self
                .cores
                .iter()
                .enumerate()
                .map(|(n, c)| CoreSnapshot {
                    core: n as u8,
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
                .map(|(n, c)| MemoryBytes {
                    space: AddressSpace::Local(n as u8),
                    base: 0,
                    bytes: c.local.as_ref().clone(),
                })
                .chain(self.fabric.snapshot(self.installed.approval().profile()))
                .chain(self.stages.values().map(|s| MemoryBytes {
                    space: AddressSpace::InstructionStaging(s.id.owner.core),
                    base: s.destination,
                    bytes: s.bytes.to_vec(),
                }))
                .collect(),
            mailboxes: self.mailboxes.values().flatten().cloned().collect(),
            ownership: self
                .objects
                .iter()
                .map(ownership::Object::snapshot)
                .collect(),
        }
    }

    fn select(&mut self, core: u8) -> Option<ContextId> {
        let state = &mut self.cores[usize::from(core)];
        let profile = self.installed.approval().profile();
        let id = |thread| ContextId { core, thread };
        let live = |thread| {
            self.contexts
                .get(&id(thread))
                .is_some_and(|c| !c.halted && c.fault.is_none() && c.asynchronous.wait.is_none())
        };
        let thread = if state.mode & 2 != 0 {
            (self.cycle % u128::from(profile.interleave_period)) as u8
        } else if let Some(owner) = state.owner.filter(|n| live(*n)) {
            owner
        } else {
            let next = (0..profile.contexts())
                .map(|offset| (state.cursor + offset) % profile.contexts())
                .find(|n| live(*n) && self.contexts[&id(*n)].issue_at <= self.cycle);
            state.owner = next;
            next?
        };
        self.contexts
            .get(&id(thread))
            .filter(|c| {
                !c.halted
                    && c.fault.is_none()
                    && c.asynchronous.wait.is_none()
                    && c.issue_at <= self.cycle
            })
            .map(|_| id(thread))
    }

    fn step(&mut self) -> Result<Boundary> {
        let mut trace = self.pending_boundary.take().unwrap_or_else(|| {
            let mut trace = Vec::new();
            if self.stopped_boundary.is_none() {
                self.publish_fixed(&mut trace);
            }
            trace
        });
        if self.stopped_boundary.is_none() {
            fabric::latch(self);
            trap::interrupt(self, &mut trace);
            fabric::publish(self, &mut trace);
            resume::anchor_ready(self);
        }
        if let Some(fault) = self
            .contexts
            .values()
            .filter_map(|c| c.fault.as_ref())
            .find(|f| f.ready_cycle <= self.cycle)
        {
            self.stopped_boundary.get_or_insert(0);
            return Ok(Boundary {
                trace,
                stop: Some(ExecutionStop::Architectural(fault.clone())),
            });
        }
        let first_core = self.stopped_boundary.take().unwrap_or(0);
        if self.contexts.values().all(|c| c.halted) {
            return Ok(Boundary {
                trace,
                stop: Some(ExecutionStop::Halted),
            });
        }
        let next = self
            .cycle
            .checked_add(1)
            .ok_or("functional cycle exhausted")?;
        let owners: Vec<_> = self.cores.iter().map(|core| core.owner).collect();
        let selected: Vec<_> = (first_core..self.cores.len() as u8)
            .filter_map(|core| self.select(core))
            .collect();
        if let Err(problem) = ownership::apply_sites(self, &selected) {
            return Ok(Boundary {
                trace,
                stop: Some(ExecutionStop::Host(HostStop::InvalidInstallation(
                    problem.message.into(),
                ))),
            });
        }
        let issue: Vec<_> = selected
            .into_iter()
            .map(|id| (id, self.evaluate(id)))
            .collect();
        let mut accepted_claims = Vec::new();
        for (id, outcome) in issue {
            // Both cores sampled the pre-issue state. Reserve shared physical
            // ranges in core order so conflicting bundles cannot both commit.
            let outcome = outcome.and_then(|(bundle, changes)| {
                if let Some(l) = changes.memory_claims.iter().find(|l| {
                    accepted_claims
                        .iter()
                        .any(|prior| ownership::conflict(prior, l))
                }) {
                    return Err(Problem::at(
                        Cause::Resource,
                        l.base,
                        "same-cycle access conflicts with another core's memory claim",
                    ));
                }
                accepted_claims.extend(changes.memory_claims.iter().cloned());
                Ok((bundle, changes))
            });
            match outcome {
                Ok((bundle, changes)) if matches!(changes.trap, Some(trap::Effect::Return)) => {
                    match resume::return_from_handler(self, id, owners[id.core as usize]) {
                        Ok(approval) => {
                            trace.push(self.trace(id, TraceKind::Issue { pc: bundle.pc }));
                            let c = self.contexts.get_mut(&id).unwrap();
                            c.issue = c.issue.wrapping_add(1);
                            trap::prepare_return(self, id, approval.pc(), approval.kind());
                        }
                        Err(diagnostic) => {
                            let fault =
                                trap::record(self, id, Cause::Resource, None, None, &diagnostic);
                            trap::enter(self, id, fault, &mut trace);
                        }
                    }
                }
                Ok((bundle, changes)) => self.accept(id, &bundle, changes, &mut trace),
                Err(problem) => {
                    let fault = trap::record(
                        self,
                        id,
                        problem.cause,
                        problem.address,
                        None,
                        problem.message,
                    );
                    trap::enter(self, id, fault, &mut trace);
                }
            }
            if let Some(fault) = self.contexts[&id]
                .fault
                .as_ref()
                .filter(|f| f.ready_cycle <= self.cycle)
                .cloned()
            {
                let after = id.core + 1;
                if after < self.cores.len() as u8 {
                    for core in after..self.cores.len() as u8 {
                        self.cores[core as usize].owner = owners[core as usize];
                    }
                    self.stopped_boundary = Some(after);
                    resume::anchor_ready(self);
                    return Ok(Boundary {
                        trace,
                        stop: Some(ExecutionStop::Architectural(fault)),
                    });
                }
            }
        }
        self.cycle = next;
        let stop = self
            .contexts
            .values()
            .all(|c| c.halted)
            .then_some(ExecutionStop::Halted);
        Ok(Boundary { trace, stop })
    }

    fn evaluate(&self, id: ContextId) -> Issued<(Bundle, Changes)> {
        let c = &self.contexts[&id];
        let core = &self.cores[usize::from(id.core)];
        let permits = &self.installed.permissions()[usize::from(id.core)];
        let pc = c.pc;
        let Some(fetch) = c.fetch.as_ref().or_else(|| core.rom.get(&pc)) else {
            return Err(Problem::at(
                Cause::Fetch,
                pc as u64,
                "PC is not an executable bundle",
            ));
        };
        if fetch.pc != pc || !permits.bundle_starts.contains(&pc) {
            return Err(Problem::at(
                Cause::Fetch,
                pc as u64,
                "selected bundle does not match current PC",
            ));
        }
        if !c.supervisor
            && permits
                .code
                .iter()
                .any(|p| p.supervisor && (p.first_pc..p.end_pc).contains(&pc))
        {
            return Err(Problem::at(
                Cause::Privilege,
                pc as u64,
                "user fetch of supervisor code",
            ));
        }
        let profile = self.installed.approval().profile();
        let mut decoded = super::decode::decode_with_limits(&fetch.words, profile.bundle_limits())
            .map_err(|_| Problem::at(Cause::Illegal, pc as u64, "malformed instruction bundle"))?;
        let mut bundle = decoded
            .pop()
            .ok_or_else(|| Problem::new(Cause::Illegal, "empty instruction bundle"))?;
        bundle.pc += pc;
        bundle.end += pc;
        for i in &mut bundle.instructions {
            i.syllable += pc;
        }
        if let Some(saved) = &c.suspended
            && !self
                .installed
                .approval()
                .evidence()
                .handler_policy
                .handlers()
                .iter()
                .any(|handler| {
                    handler.core().is_none_or(|core| core == id.core)
                        && Some(handler.handler_pc()) == saved.handler
                        && handler
                            .sites()
                            .iter()
                            .any(|site| site.context() == id && site.pc() == pc)
                })
        {
            return Err(Problem::new(
                Cause::Privilege,
                "handler PC is outside its checked policy",
            ));
        }
        let mut changes = Changes {
            next: bundle.end,
            duration: 1,
            ..Changes::default()
        };
        let env = Issue {
            machine: self,
            id,
            context: c,
            core,
            bundle: &bundle,
        };
        if (permits.control.calls.contains(&pc)
            || permits.control.returns.contains(&pc)
            || permits.control.indirect.contains(&pc))
            && (!c.quiet()
                || ((permits.control.calls.contains(&pc) || permits.control.returns.contains(&pc))
                    && c.registers.rrb != 0))
        {
            return Err(Problem::new(
                Cause::Resource,
                "indirect or native entry requires quiet state",
            ));
        }
        if !c.provenance.origins.is_empty() {
            let mut provenance = c.provenance.clone();
            provenance.observe_bounds(&env);
            changes.bounded = Some(provenance);
        }
        for inst in &bundle.instructions {
            let active = c.pred(inst.guard)?;
            let first_write = changes.writes.len();
            let first_request = changes.fabric.len();
            if !active {
                if inst.descriptor != super::Descriptor::Compare(1) {
                    continue;
                }
                integer::compare(inst, &env, false, &mut changes)?;
            } else if integer::supports(inst) {
                integer::evaluate(inst, &env, &mut changes)?;
            } else if control::supports(inst) {
                control::evaluate(inst, &env, &mut changes)?;
            } else if memory::supports(inst) {
                memory::evaluate(inst, &env, &mut changes)?;
            } else if fabric::supports(inst) {
                fabric::evaluate(inst, &env, &mut changes)?;
            } else if cache::supports(inst) {
                cache::evaluate(inst, &env, &mut changes)?;
            } else {
                vector::evaluate(inst, &env, &mut changes)?;
            }
            provenance::observe(inst, &env, &mut changes, active, first_write, first_request);
        }
        integer::finish_comparisons(&env, &mut changes)?;
        self.check_writeback(id, &changes)?;
        Ok((bundle, changes))
    }

    fn check_writeback(&self, id: ContextId, changes: &Changes) -> Issued<()> {
        let p = self.installed.approval().profile().writeback();
        let pending = self
            .contexts
            .iter()
            .filter(|(actor, _)| actor.core == id.core)
            .flat_map(|(_, c)| std::iter::once(c).chain(c.suspended.iter().map(|s| &s.user)))
            .flat_map(|c| {
                c.pending
                    .iter()
                    .map(|w| (w.destination, w.ready_cycle))
                    .chain(c.cache_miss_results.iter().copied())
            });
        let new = changes
            .writes
            .iter()
            .map(|w| (w.destination, w.ready_cycle))
            .chain(changes.cache_miss_results.iter().copied());
        for (destination, at) in new.clone() {
            let bank = destination.bank;
            let limit = match bank {
                Bank::Scalar => p.scalar,
                Bank::Vector => p.vector,
                Bank::Predicate => p.predicate_bits,
                Bank::Branch => p.branch,
                Bank::Lc => p.lc,
                Bank::Ec => p.ec,
                Bank::Rrb => p.rrb,
                Bank::Special => unreachable!(),
            };
            let count = pending
                .clone()
                .chain(new.clone())
                .filter(|(r, cycle)| r.bank == bank && *cycle == at)
                .count();
            if count > usize::from(limit) {
                return Err(Problem::new(
                    Cause::Resource,
                    "core writeback capacity exceeded",
                ));
            }
        }
        Ok(())
    }

    fn publish_fixed(&mut self, trace: &mut Vec<TraceRecord>) {
        let binding = ExecutionBinding::installed(&self.installed);
        let cycle = self.cycle;
        let mut stores = Vec::new();
        self.commit_used.fill([false; 4]);
        for (&id, active) in &mut self.contexts {
            self.commit_used[id.core as usize][id.thread as usize] =
                active.user().memory.commit.is_some();
            Self::publish_bank(active, id, cycle, binding, trace, &mut stores);
            if let Some(saved) = &mut active.suspended {
                Self::publish_bank(&mut saved.user, id, cycle, binding, trace, &mut stores);
            }
        }
        for core in &mut self.cores {
            core.pending_stores.retain(|(at, owner, store)| {
                if *at > cycle {
                    true
                } else {
                    stores.push((*owner, store.clone()));
                    false
                }
            });
        }
        for (id, store) in stores {
            self.publish_store(id, id.core, &store, trace);
        }
        trap::advance(self);
        fabric::complete_empty(self);
        dma::service(self);
    }

    fn publish_bank(
        c: &mut Context,
        id: ContextId,
        cycle: u128,
        binding: ExecutionBinding,
        trace: &mut Vec<TraceRecord>,
        stores: &mut Vec<(ContextId, memory::Store)>,
    ) {
        cache::publish(c, cycle);
        c.cache_miss_results.retain(|(_, at)| *at > cycle);
        let pending = std::mem::take(&mut c.pending);
        for write in pending {
            if write.ready_cycle > cycle {
                c.pending.push(write);
            } else {
                c.publish(&write);
                trace.push(TraceRecord {
                    binding,
                    cycle,
                    context: id,
                    event: TraceKind::Writeback(write),
                });
            }
        }
        if c.memory.commit.as_ref().is_some_and(|(at, _)| *at <= cycle) {
            let (_, values) = c.memory.commit.take().unwrap();
            stores.extend(values.into_iter().map(|w| (id, w)));
            c.provenance.retire(&c.memory, &c.asynchronous);
        }
    }

    fn publish_store(
        &mut self,
        id: ContextId,
        core: u8,
        store: &memory::Store,
        trace: &mut Vec<TraceRecord>,
    ) {
        let state = &mut self.cores[core as usize];
        let range = store.range();
        Arc::make_mut(&mut state.local)[range.clone()].copy_from_slice(&store.bytes);
        state.observed_words.retain(|address, _| {
            let base = *address as usize;
            base + 8 <= range.start || base >= range.end
        });
        if range.start.is_multiple_of(8) && range.len() == 8 && state.observed_words.len() < 4096 {
            state.observed_words.insert(
                range.start as u64,
                u64::from_le_bytes(store.bytes.as_slice().try_into().unwrap()),
            );
        }
        for (owner, c) in &mut self.contexts {
            if owner.core == core {
                c.invalidate(store);
                if let Some(saved) = &mut c.suspended {
                    saved.user.invalidate(store);
                }
            }
        }
        trace.push(self.trace(id, TraceKind::Publication(store.snapshot(core))));
    }

    fn accept(
        &mut self,
        id: ContextId,
        bundle: &Bundle,
        mut changes: Changes,
        trace: &mut Vec<TraceRecord>,
    ) {
        if let Some(effect) = changes.trap.take() {
            trap::apply(self, id, bundle.pc, effect);
        }
        let start_wait = changes
            .fabric
            .iter()
            .any(|f| matches!(f, fabric::Effect::Wait(..)));
        trace.push(self.trace(id, TraceKind::Issue { pc: bundle.pc }));
        let core = &mut self.cores[usize::from(id.core)];
        let c = self.contexts.get_mut(&id).unwrap();
        for effect in changes.fabric.drain(..) {
            match effect {
                fabric::Effect::Request(r) => {
                    let key = r.state.key;
                    let index = fabric::slot_index(key.tag.bank, key.tag.index);
                    c.asynchronous.generations[usize::from(index)] = key.tag.generation;
                    c.asynchronous.next = key.sequence;
                    c.asynchronous.requests.insert(index, *r);
                }
                fabric::Effect::Wait(wait, next) => {
                    c.asynchronous.next_wait = wait.sequence;
                    c.asynchronous.wait = Some(fabric::Wait::new(wait, next, c));
                    c.entry = crate::v1::verify::entry::EntryKind::ControlFlow;
                    if core.mode & 2 == 0 {
                        core.cursor =
                            (id.thread + 1) % self.installed.approval().profile().contexts();
                    }
                }
            }
        }
        if let Some(provenance) = changes.bounded.take() {
            c.provenance = provenance;
        }
        if start_wait {
            return;
        }
        provenance::apply(c, &mut changes);
        cache::accept(c, changes.cache);
        c.cache_miss_results.extend(changes.cache_miss_results);
        core.pending_stores
            .extend(changes.cache_stores.into_iter().map(|(at, s)| (at, id, s)));
        if let Some(mode) = changes.mode {
            core.mode = mode;
        }
        if let Some(supervisor) = changes.supervisor {
            c.supervisor = supervisor;
        }
        if let Some((n, budget)) = changes.wait_budget {
            c.waits[n] = budget;
        }
        for w in &changes.writes {
            if w.destination.bank == Bank::Branch {
                c.preparations[usize::from(w.destination.index)] = None;
            }
        }
        if let Some(prep) = changes.prepare {
            let slot = usize::from(prep.slot);
            c.prep_generations[slot] = prep.generation;
            c.preparations[slot] = Some(prep);
            core.fetch_counts[1] = core.fetch_counts[1].wrapping_add(1);
        }
        c.memory.accept(
            self.cycle,
            self.installed.approval().profile(),
            id,
            &changes.writes,
            changes.memory,
            &mut core.pending_stores,
        );
        let removed: Vec<_> = c
            .provenance
            .act
            .keys()
            .copied()
            .filter(|r| !c.memory.act.iter().any(|a| a.scalar == *r))
            .collect();
        for r in removed {
            let origin = c.provenance.act.remove(&r).unwrap();
            c.provenance.origins.get_mut(&origin).unwrap().checked = false;
        }
        let buffered_writes = changes.buffered_writes;
        for w in &changes.writes {
            match w.destination.bank {
                Bank::Scalar => c.forget_predicates_for(w.destination.index),
                Bank::Predicate => c.forget_predicate(w.destination.index),
                _ => {}
            }
        }
        for (index, mut predicate) in changes.predicates {
            if index == 0 {
                continue;
            }
            let changed = |cmp: &provenance::Comparison| {
                changes.writes.iter().any(|w| {
                    w.destination.bank == Bank::Scalar
                        && [cmp.left, cmp.right].contains(&w.destination.index)
                })
            };
            if predicate.condition.as_ref().is_some_and(changed) {
                predicate.condition = None;
            }
            for facts in &mut predicate.requirements {
                facts.retain(|cmp| !changed(cmp));
            }
            c.predicates[index as usize] = predicate;
        }
        c.pending.extend(changes.writes);
        c.retained_continuations |= changes.call;
        c.provenance.retire(&c.memory, &c.asynchronous);
        c.loop_enabled |= changes.enable_loop;
        if changes.interval.is_some() {
            c.loop_interval = changes.interval;
        }
        c.fetch = if changes.halt {
            None
        } else if changes.prepared_fetch.is_some() {
            changes.prepared_fetch
        } else {
            let fetched = core.rom.get(&changes.next);
            let hit = fetched
                .filter(|f| {
                    c.loop_interval
                        .is_some_and(|(a, b)| f.pc >= a && f.pc + f.words.len() <= b)
                })
                .and_then(|f| {
                    let words = (f.pc..f.pc + f.words.len())
                        .map(|pc| {
                            c.loop_buffer
                                .get(pc % c.loop_buffer.len().max(1))
                                .copied()
                                .flatten()
                                .filter(|(tag, _)| *tag == pc)
                                .map(|(_, word)| word)
                        })
                        .collect::<Option<Vec<_>>>()?;
                    Some(Fetch { pc: f.pc, words })
                });
            let counter = if hit.is_some() { 2 } else { 0 };
            core.fetch_counts[counter] = core.fetch_counts[counter].wrapping_add(1);
            hit.or_else(|| fetched.cloned())
        };
        if c.loop_enabled && !c.loop_buffer.is_empty() {
            let word_count = c.loop_buffer.len();
            for (offset, &word) in core.rom[&bundle.pc].words.iter().enumerate() {
                let pc = bundle.pc + offset;
                c.loop_buffer[pc % word_count] = Some((pc, word));
            }
        }
        c.issue = c.issue.wrapping_add(1);
        if !changes.halt {
            c.entry = crate::v1::verify::entry::EntryKind::ControlFlow;
        }
        c.halted = changes.halt;
        if changes.halt {
            if core.owner == Some(id.thread) {
                core.owner = None;
                core.cursor = (id.thread + 1) % self.installed.approval().profile().contexts();
            }
            trace.push(self.trace(id, TraceKind::Halt));
        } else {
            c.pc = changes.next;
            c.issue_at = self.cycle + u128::from(changes.duration);
        }
        for store in &buffered_writes {
            for (owner, c) in &mut self.contexts {
                if owner.core == id.core {
                    c.invalidate(store);
                    if let Some(saved) = &mut c.suspended {
                        saved.user.invalidate(store);
                    }
                }
            }
        }
    }
}

struct Issue<'a> {
    machine: &'a Machine,
    id: ContextId,
    context: &'a Context,
    core: &'a Core,
    bundle: &'a Bundle,
}
impl Issue<'_> {
    fn visible(&self, inst: &Instruction) -> u128 {
        self.machine.cycle + u128::from(inst.latency().expect("fixed operation"))
    }
}

#[cfg(test)]
pub(super) fn audit_approximation(op: Opcode, bits: u64) -> (u64, u64) {
    let rounded = match op {
        Opcode::Vrcp | Opcode::Vrsq => float::round_reciprocal(op, bits),
        Opcode::Vexp2 => exp2::round(bits),
        _ => unreachable!("numerical audit requires an approximation opcode"),
    };
    (rounded, float::approximate(rounded))
}
