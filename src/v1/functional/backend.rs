use super::*;
use crate::v1::{
    execution::{ExecutionBackend, ExternalEvent, Replay, ResponseSlot, Scenario},
    verify::resume::{ResumeCapture, ValidatedResume},
};

/// An opaque, lossless capture for replay in another isolated interpreter.
#[derive(Clone)]
pub struct FunctionalCheckpoint(Machine);

impl Functional {
    pub fn replay_step(
        &mut self,
        installed: &InstalledDeployment,
        replay: &mut Replay<'_>,
    ) -> Result<Boundary> {
        let cycle = self.current(installed)?.cycle;
        if self.current(installed)?.stopped_boundary.is_none() {
            replay.external_boundary(self, cycle)?;
        }
        self.step(installed)
    }

    fn matching(&self, binding: ExecutionBinding) -> Result<&Machine> {
        let m = self
            .machine
            .as_ref()
            .ok_or("functional machine is vacant")?;
        if ExecutionBinding::installed(&m.installed) != binding {
            return Err("functional execution binding is stale".into());
        }
        Ok(m)
    }
}

impl ExecutionBackend for Functional {
    type Checkpoint = FunctionalCheckpoint;

    fn initialize_scenario(
        &mut self,
        expected: ExecutionBinding,
        revision: u128,
        initial_memory: &[MemoryBytes],
    ) -> Result<()> {
        let m = self.matching(expected)?;
        if revision != self.revision
            || m.initialized
            || m.cycle != 0
            || m.pending_boundary.is_some()
        {
            return Err("scenario requires an untouched functional reset boundary".into());
        }
        Scenario {
            binding: expected,
            initial_memory: initial_memory.to_vec(),
            events: vec![],
        }
        .validate(&m.installed)?;
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("backend revision exhausted")?;
        let mut fabric = fabric::Fabric::default();
        for data in initial_memory
            .iter()
            .filter(|m| matches!(m.space, AddressSpace::Dram | AddressSpace::Shared))
        {
            fabric.seed(data)?;
        }
        let m = self.machine.as_mut().unwrap();
        for data in initial_memory {
            if let AddressSpace::Local(core) = data.space {
                let start = data.base as usize;
                Arc::make_mut(&mut m.cores[usize::from(core)].local)
                    [start..start + data.bytes.len()]
                    .copy_from_slice(&data.bytes);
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
    ) -> Result<(Snapshot, FunctionalCheckpoint)> {
        let m = self.matching(expected)?;
        if m.pending_boundary.is_some() {
            return Err("checkpoint requires a completed functional boundary".into());
        }
        Ok((m.snapshot(), FunctionalCheckpoint(m.clone())))
    }

    fn restore_isolated(
        &mut self,
        expected: ExecutionBinding,
        state: &FunctionalCheckpoint,
    ) -> Result<()> {
        let current = self.matching(expected)?;
        if current.initialized
            || current.cycle != 0
            || ExecutionBinding::installed(&state.0.installed) != expected
        {
            return Err(
                "restore requires a fresh isolated functional backend with the same installation"
                    .into(),
            );
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("backend revision exhausted")?;
        self.machine = Some(state.0.clone());
        self.revision = revision;
        Ok(())
    }

    fn response_slots(&self, expected: ExecutionBinding, cycle: u128) -> Result<Vec<ResponseSlot>> {
        let m = self.matching(expected)?;
        if m.cycle != cycle
            || !m.initialized
            || m.pending_boundary.is_some()
            || m.stopped_boundary.is_some()
        {
            return Err("functional fabric is not at the requested external boundary".into());
        }
        Ok(fabric::slots(m))
    }

    fn apply_external(
        &mut self,
        expected: ExecutionBinding,
        revision: u128,
        cycle: u128,
        events: &[ExternalEvent],
    ) -> Result<()> {
        self.response_slots(expected, cycle)?;
        if self.revision != revision {
            return Err("functional external boundary revision changed".into());
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("backend revision exhausted")?;
        // Test the complete boundary in private state. A rejected batch
        // changes neither fixed publication nor earlier external effects.
        let mut m = self.machine.as_ref().unwrap().clone();
        let mut trace = Vec::new();
        m.publish_fixed(&mut trace);
        fabric::apply(&mut m, events, &mut trace)?;
        m.pending_boundary = Some(trace);
        self.machine = Some(m);
        self.revision = revision;
        Ok(())
    }

    fn capture_resume(&self, expected: ExecutionBinding) -> Result<ResumeCapture> {
        let m = self.matching(expected)?;
        let id = host_context(m)?;
        resume::with_inputs(&m.installed, |inputs| {
            resume::capture(
                m,
                inputs,
                id,
                m.stopped_boundary.unwrap().min(m.cores.len() as u8 - 1),
                None,
            )
        })
    }

    fn commit_resume(
        &mut self,
        revision: u128,
        validated: &ValidatedResume,
        repair: Option<&ResumeRegisters>,
    ) -> Result<()> {
        if self.revision != revision {
            return Err("functional resume revision changed".into());
        }
        let m = self
            .machine
            .as_mut()
            .ok_or("functional machine is vacant")?;
        let id = host_context(m)?;
        if id != validated.context()
            || m.installed.identity().epoch != validated.image_epoch()
            || m.installed.approval().identity() != validated.identity()
        {
            return Err(
                "functional resume approval names a different context or installation".into(),
            );
        }
        let checked = resume::with_inputs(&m.installed, |inputs| {
            let capture = resume::capture(
                m,
                inputs,
                id,
                m.stopped_boundary.unwrap().min(m.cores.len() as u8 - 1),
                None,
            )?;
            if capture.digest() != validated.capture_digest() {
                return Err("functional resume capture changed".into());
            }
            resume::validate(m, inputs, capture, id, repair)
        })?;
        if checked.state_digest() != validated.state_digest()
            || checked.contract_digest() != validated.contract_digest()
            || checked.kind() != validated.kind()
            || checked.pc() != validated.pc()
        {
            return Err("functional resume repair differs from the checked repair".into());
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or("backend revision exhausted")?;
        if let Some(repair) = repair {
            resume::repair_registers(
                &mut m
                    .contexts
                    .get_mut(&id)
                    .unwrap()
                    .suspended
                    .as_mut()
                    .unwrap()
                    .user,
                repair,
            );
        }
        trap::prepare_return(m, id, checked.pc(), checked.kind());
        self.revision = revision;
        Ok(())
    }
}

fn host_context(m: &Machine) -> Result<ContextId> {
    if m.stopped_boundary.is_none() || m.pending_boundary.is_some() {
        return Err("functional host capture requires a stopped issue boundary".into());
    }
    m.contexts
        .iter()
        .find_map(|(id, c)| {
            c.fault
                .as_ref()
                .filter(|f| f.ready_cycle <= m.cycle)
                .map(|_| *id)
        })
        .ok_or_else(|| "no drained host stop is available".into())
}
