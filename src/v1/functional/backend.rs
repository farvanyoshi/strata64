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
        replay.external_boundary(self, cycle)?;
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
                m.cores[usize::from(core)].local[start..start + data.bytes.len()]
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
        if m.cycle != cycle || !m.initialized || m.pending_boundary.is_some() {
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
        let m = self.machine.as_mut().unwrap();
        // The initial fabric subset only observes DRAM/shared words, so a
        // successful batch cannot race fixed local publication at this phase.
        // Validation and any fallible fabric allocation precede all effects.
        fabric::apply(m, events)?;
        let mut trace = Vec::new();
        m.publish_fixed(&mut trace);
        for event in events {
            let crate::v1::execution::EventKind::Response { request, .. } = event.kind else {
                unreachable!()
            };
            trace.push(m.trace(request.context, TraceKind::External(event.clone())));
        }
        m.pending_boundary = Some(trace);
        self.revision = revision;
        Ok(())
    }

    fn capture_resume(&self, _: ExecutionBinding) -> Result<ResumeCapture> {
        Err("functional checked resume capture is not implemented yet".into())
    }

    fn commit_resume(
        &mut self,
        _: u128,
        _: &ValidatedResume,
        _: Option<&ResumeRegisters>,
    ) -> Result<()> {
        Err("functional checked resume is not implemented yet".into())
    }
}
