use super::*;
use crate::v1::{
    execution::{ExecutionBackend, ExternalEvent, Replay, ResponseSlot, Scenario},
    install::{
        ContextStop, Continuations, InstallUpdate, InstallationBackend, InstallationBoundary,
        StageId, StagedCode,
    },
    verify::resume::{ResumeCapture, ValidatedResume},
};

/// Lossless in-process capture for isolated replay in the cycle simulator.
#[derive(Clone)]
pub struct CycleCheckpoint(Machine);

impl CycleSimulator {
    fn matching(&self, binding: ExecutionBinding) -> Result<&Machine> {
        self.machine
            .as_ref()
            .filter(|m| ExecutionBinding::installed(&m.installed) == binding)
            .ok_or_else(|| "stale or absent cycle simulator binding".into())
    }

    pub fn replay_step(
        &mut self,
        installed: &InstalledDeployment,
        replay: &mut Replay<'_>,
    ) -> Result<Boundary> {
        let m = self.current(installed)?;
        if m.stopped.is_none() && m.frozen_stage.is_none() {
            replay.external_boundary(self, m.cycle)?;
        }
        self.step(installed)
    }
}

impl InstallationBackend for CycleSimulator {
    fn installation_boundary(&self) -> InstallationBoundary {
        let contexts = self
            .machine
            .iter()
            .flat_map(|m| {
                m.contexts.iter().map(|(&id, c)| {
                    let core = &m.cores[id.core as usize];
                    let user = c.user();
                    ContextStop {
                        context: id,
                        stopped: c.halted
                            || c.fault.as_ref().is_some_and(|f| f.ready_cycle <= m.cycle),
                        pending_writes: core.drain(id, m.cycle) > m.cycle,
                        live_requests: !user.port.requests.is_empty(),
                        live_leases: user
                            .port
                            .requests
                            .values()
                            .any(|r| !r.state.leases.is_empty()),
                        open_store_epoch: user.memory.buffered.is_some(),
                        committing: user.memory.commit.is_some(),
                        active_cache_work: core.calendar.values().flatten().any(|r| {
                            r.context == id
                                && matches!(r.effect, Fixed::CacheHit(_) | Fixed::Miss(_))
                        }),
                        dirty_cache: user.cache.as_ref().is_some_and(cache::Cache::dirty),
                        suspended_pc: c.saved.as_ref().map(|s| s.user.pc),
                        waiting: user.port.wait.is_some(),
                        remaining_delay: if c.halted || c.fault.is_some() {
                            0
                        } else {
                            c.fetch.ready.saturating_sub(m.cycle) as u64
                        },
                        continuations: if c.continuations || user.continuations {
                            Continuations::Unknown
                        } else {
                            Continuations::Empty
                        },
                    }
                })
            })
            .collect();
        InstallationBoundary {
            revision: self.revision,
            last_epoch: self.epoch,
            current: self.machine.as_ref().map(|m| m.installed.identity()),
            contexts,
            shared_work_pending: self.machine.as_ref().is_some_and(|m| {
                m.fabric.mailbox.values().any(|q| !q.is_empty())
                    || m.objects.iter().any(ownership::Object::busy)
            }),
        }
    }

    fn staged_code(&self, id: StageId) -> Result<StagedCode> {
        self.machine
            .as_ref()
            .and_then(|m| m.stages.get(&id))
            .cloned()
            .ok_or_else(|| "no consumed staging ticket for this cycle simulator epoch".into())
    }

    fn commit_installation(
        &mut self,
        observed: &InstallationBoundary,
        update: InstallUpdate<'_>,
    ) -> Result<()> {
        let current = self.installation_boundary();
        if current != *observed
            || !current.contexts.iter().all(ContextStop::can_reboot)
            || current.shared_work_pending
        {
            return Err("cycle simulator installation boundary is stale or not quiescent".into());
        }
        let revision = self.next_revision()?;
        let epoch = self
            .epoch
            .checked_add(1)
            .ok_or("installation epoch exhausted")?;
        let replacement = match update {
            InstallUpdate::Activate {
                deployment,
                consumed,
            } if deployment.identity().epoch == epoch => {
                for id in consumed {
                    self.staged_code(*id)?;
                }
                Some(Machine::new(deployment.clone())?)
            }
            InstallUpdate::Remove { epoch: required } if required == epoch => None,
            _ => return Err("invalid cycle simulator activation epoch or staging tickets".into()),
        };
        self.machine = replacement;
        self.revision = revision;
        self.epoch = epoch;
        Ok(())
    }
}

impl ExecutionBackend for CycleSimulator {
    type Checkpoint = CycleCheckpoint;

    fn initialize_scenario(
        &mut self,
        expected: ExecutionBinding,
        revision: u128,
        initial_memory: &[MemoryBytes],
    ) -> Result<()> {
        let m = self.matching(expected)?;
        if revision != self.revision || m.started || m.initialized {
            return Err("scenario requires the unstarted cycle simulator reset boundary".into());
        }
        Scenario {
            binding: expected,
            initial_memory: initial_memory.to_vec(),
            events: vec![],
        }
        .validate(&m.installed)?;
        let mut fabric = m.fabric.clone();
        for range in initial_memory {
            if matches!(range.space, AddressSpace::Dram | AddressSpace::Shared) {
                fabric.write(range)?;
            }
        }
        let revision = self.next_revision()?;
        let m = self.machine.as_mut().unwrap();
        for range in initial_memory {
            if let AddressSpace::Local(core) = range.space {
                let start = range.base as usize;
                Arc::make_mut(&mut m.cores[core as usize].local)[start..start + range.bytes.len()]
                    .copy_from_slice(&range.bytes);
            }
        }
        m.fabric = fabric;
        m.initialized = true;
        self.revision = revision;
        Ok(())
    }

    fn capture_checkpoint(
        &self,
        expected: ExecutionBinding,
    ) -> Result<(Snapshot, Self::Checkpoint)> {
        let m = self.matching(expected)?;
        if m.fixed_trace.is_some() {
            return Err("checkpoint requires a completed cycle boundary".into());
        }
        Ok((m.snapshot(), CycleCheckpoint(m.clone())))
    }

    fn restore_isolated(
        &mut self,
        expected: ExecutionBinding,
        state: &CycleCheckpoint,
    ) -> Result<()> {
        let m = self.matching(expected)?;
        if m.started || m.initialized || ExecutionBinding::installed(&state.0.installed) != expected
        {
            return Err(
                "checkpoint requires a fresh isolated backend with matching installed identity"
                    .into(),
            );
        }
        let revision = self.next_revision()?;
        self.machine = Some(state.0.clone());
        self.revision = revision;
        Ok(())
    }

    fn response_slots(&self, expected: ExecutionBinding, cycle: u128) -> Result<Vec<ResponseSlot>> {
        let m = self.event_boundary(expected, cycle)?;
        Ok(fabric::slots(m))
    }

    fn apply_external(
        &mut self,
        expected: ExecutionBinding,
        revision: u128,
        cycle: u128,
        events: &[ExternalEvent],
    ) -> Result<()> {
        let m = self.event_boundary(expected, cycle)?;
        if self.revision != revision {
            return Err("external batch names a stale boundary revision".into());
        }
        Scenario {
            binding: expected,
            initial_memory: vec![],
            events: events.to_vec(),
        }
        .validate(&m.installed)?;
        if events.iter().any(|e| e.cycle != cycle) {
            return Err("external batch spans multiple boundaries".into());
        }
        let revision = self.next_revision()?;
        let mut candidate = m.clone();
        let mut trace = vec![];
        candidate.fixed_boundary(&mut trace);
        fabric::events(&mut candidate, events, &mut trace)?;
        candidate.fixed_trace = Some(trace);
        self.machine = Some(candidate);
        self.revision = revision;
        Ok(())
    }

    fn capture_resume(&self, expected: ExecutionBinding) -> Result<ResumeCapture> {
        let m = self.matching(expected)?;
        let (id, stage) = host_stop(m)?;
        resume::capture(m, id, stage)
    }

    fn commit_resume(
        &mut self,
        revision: u128,
        approval: &ValidatedResume,
        repair: Option<&ResumeRegisters>,
    ) -> Result<()> {
        if self.revision != revision {
            return Err("cycle resume boundary revision changed".into());
        }
        let m = self.machine.as_ref().ok_or("cycle simulator is vacant")?;
        let (id, stage) = host_stop(m)?;
        if id != approval.context()
            || m.installed.identity().epoch != approval.image_epoch()
            || m.installed.approval().identity() != approval.identity()
        {
            return Err("cycle resume approval belongs to another installation or context".into());
        }
        let checked = resume::authorize(m, id, stage, None, repair)?;
        if checked.capture_digest() != approval.capture_digest()
            || checked.state_digest() != approval.state_digest()
            || checked.contract_digest() != approval.contract_digest()
            || checked.kind() != approval.kind()
            || checked.pc() != approval.pc()
        {
            return Err("cycle resume repair or original capture changed".into());
        }
        let revision = self.next_revision()?;
        let m = self.machine.as_mut().unwrap();
        if let Some(repair) = repair {
            let user = &mut m
                .contexts
                .get_mut(&id)
                .unwrap()
                .saved
                .as_mut()
                .unwrap()
                .user;
            for n in 0..8 {
                if user.regs.branch[n] != repair.branch[n] {
                    user.preparations[n] = None;
                    user.memory
                        .ledger
                        .assign(Register::new(Bank::Branch, n as u8), Default::default());
                }
            }
            for n in 1..64 {
                if user.regs.scalar[n] != repair.scalar[n]
                    || user.regs.scalar_poison[n] != repair.scalar_poison[n]
                {
                    user.forget_scalar(n as u8);
                    user.memory.forget_act(n as u8);
                    user.memory
                        .ledger
                        .assign(Register::new(Bank::Scalar, n as u8), Default::default());
                }
            }
            for n in 1..16 {
                if user.regs.predicate[n] != repair.predicate[n] {
                    user.forget_predicate(n as u8);
                    user.memory
                        .ledger
                        .assign(Register::new(Bank::Predicate, n as u8), Default::default());
                }
            }
            for n in 0..32 {
                if user.regs.vector[n] != repair.vector[n]
                    || user.regs.vector_poison[n] != repair.vector_poison[n]
                {
                    user.memory.clear_act();
                    user.memory
                        .ledger
                        .assign(Register::new(Bank::Vector, n as u8), Default::default());
                }
            }
            for (bank, changed) in [
                (Bank::Lc, user.regs.lc != repair.lc),
                (Bank::Ec, user.regs.ec != repair.ec),
            ] {
                if changed {
                    user.memory
                        .ledger
                        .assign(Register::new(bank, 0), Default::default());
                }
            }
            user.regs = repair.clone();
            user.retire_origins();
        }
        resume::start_fetch(m, id, &checked);
        m.stopped = None;
        self.revision = revision;
        Ok(())
    }
}

fn host_stop(m: &Machine) -> Result<(ContextId, u8)> {
    let Some(ExecutionStop::Architectural(fault)) = &m.stopped else {
        return Err("no drained architectural host stop".into());
    };
    let stage = m
        .frozen_stage
        .ok_or("cycle resume has no frozen issue stage")?;
    Ok((fault.context, stage.min(m.profile().cores() - 1)))
}

impl CycleSimulator {
    fn event_boundary(&self, binding: ExecutionBinding, cycle: u128) -> Result<&Machine> {
        let m = self.matching(binding)?;
        if m.cycle != cycle
            || !m.initialized
            || m.stopped.is_some()
            || m.frozen_stage.is_some()
            || m.fixed_trace.is_some()
        {
            return Err("external input requires the current unapplied cycle boundary".into());
        }
        Ok(m)
    }
}
