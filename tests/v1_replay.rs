#[path = "support/v1_image.rs"]
mod fixture;

use strata64::{
    Result,
    v1::{
        deployment::ContextId,
        diagnostic::{ProgressUnit, TagIdentity, TagKind},
        execution::{
            EventKind, ExecutionBackend, ExecutionBinding, ExternalEvent, Replay, RequestKey,
            RequestOutcome, ResponseSlot, Scenario, Snapshot,
        },
        install::{
            InstallUpdate, InstallationBackend, InstallationBoundary, Installer, StageId,
            StagedCode,
        },
        profile::MachineProfile,
        verify::{
            inputs::AnalysisInputs,
            resume::{ResumeCapture, ResumeRegisters, ValidatedResume},
            verify_v1,
        },
    },
};

const CONTEXT: ContextId = ContextId { core: 0, thread: 0 };
fn request(index: u8, generation: u128, sequence: u128) -> RequestKey {
    RequestKey {
        context: CONTEXT,
        tag: TagIdentity {
            bank: TagKind::Dma,
            index,
            generation,
        },
        sequence,
    }
}
fn slot(key: RequestKey) -> ResponseSlot {
    ResponseSlot {
        key,
        earliest: 3,
        success_bytes: 8,
        minimum_confirmed: 0,
        maximum_confirmed: 8,
        unit: ProgressUnit::Bytes,
        error_allowed: true,
        atomic_progress: true,
        chunk_limit: 0,
    }
}
fn response(cycle: u128, request: RequestKey, outcome: RequestOutcome) -> ExternalEvent {
    ExternalEvent {
        cycle,
        kind: EventKind::Response { request, outcome },
    }
}
fn success(cycle: u128, request: RequestKey) -> ExternalEvent {
    response(cycle, request, RequestOutcome::Success(vec![7; 8]))
}

#[derive(Clone, Default)]
struct DeviceState {
    slots: Vec<ResponseSlot>,
    memory: Vec<strata64::v1::execution::MemoryBytes>,
    applied: Vec<ExternalEvent>,
}
struct Backend {
    boundary: InstallationBoundary,
    state: DeviceState,
    fail: bool,
}
impl InstallationBackend for Backend {
    fn installation_boundary(&self) -> InstallationBoundary {
        self.boundary.clone()
    }
    fn staged_code(&self, _: StageId) -> Result<StagedCode> {
        Err("fixture has no staging".into())
    }
    fn commit_installation(
        &mut self,
        observed: &InstallationBoundary,
        update: InstallUpdate<'_>,
    ) -> Result<()> {
        assert_eq!(&self.boundary, observed);
        let InstallUpdate::Activate { deployment, .. } = update else {
            panic!()
        };
        self.boundary.current = Some(deployment.identity());
        self.boundary.last_epoch = deployment.identity().epoch;
        self.boundary.revision += 1;
        Ok(())
    }
}
impl ExecutionBackend for Backend {
    type Checkpoint = DeviceState;
    fn initialize_scenario(
        &mut self,
        expected: ExecutionBinding,
        revision: u128,
        initial_memory: &[strata64::v1::execution::MemoryBytes],
    ) -> Result<()> {
        assert_eq!(self.boundary.current, Some(expected.installation));
        assert_eq!(self.boundary.revision, revision);
        self.state.memory = initial_memory.to_vec();
        self.boundary.revision += 1;
        Ok(())
    }
    fn capture_checkpoint(
        &self,
        expected: ExecutionBinding,
    ) -> Result<(Snapshot, Self::Checkpoint)> {
        assert_eq!(self.boundary.current, Some(expected.installation));
        Ok((
            Snapshot {
                binding: expected,
                contexts: vec![],
                cores: vec![],
                memory: self.state.memory.clone(),
                mailboxes: vec![],
                ownership: vec![],
            },
            self.state.clone(),
        ))
    }
    fn restore_isolated(&mut self, expected: ExecutionBinding, state: &DeviceState) -> Result<()> {
        assert_eq!(self.boundary.current, Some(expected.installation));
        assert!(self.state.applied.is_empty());
        self.state = state.clone();
        self.boundary.revision += 1;
        Ok(())
    }
    fn response_slots(&self, expected: ExecutionBinding, _: u128) -> Result<Vec<ResponseSlot>> {
        assert_eq!(self.boundary.current, Some(expected.installation));
        Ok(self.state.slots.clone())
    }
    fn apply_external(
        &mut self,
        expected: ExecutionBinding,
        revision: u128,
        cycle: u128,
        events: &[ExternalEvent],
    ) -> Result<()> {
        assert_eq!(self.boundary.current, Some(expected.installation));
        assert_eq!(self.boundary.revision, revision);
        if self.fail {
            return Err("fixture external boundary changed".into());
        }
        for event in events {
            assert_eq!(event.cycle, cycle);
            match event.kind {
                EventKind::Response { request, .. } => {
                    self.state.slots.retain(|slot| slot.key != request)
                }
                EventKind::Progress { request, confirmed } => {
                    self.state
                        .slots
                        .iter_mut()
                        .find(|s| s.key == request)
                        .unwrap()
                        .minimum_confirmed = confirmed;
                }
                EventKind::InterruptLevel { .. } => {}
            }
        }
        self.state.applied.extend_from_slice(events);
        self.boundary.revision += 1;
        Ok(())
    }
    fn capture_resume(&self, _: ExecutionBinding) -> Result<ResumeCapture> {
        Err("fixture has no suspension".into())
    }
    fn commit_resume(
        &mut self,
        _: u128,
        _: &ValidatedResume,
        _: Option<&ResumeRegisters>,
    ) -> Result<()> {
        panic!("uncaptured resume reached commit")
    }
}

fn setup() -> (
    Installer<Backend>,
    strata64::v1::install::InstalledDeployment,
) {
    let device = Backend {
        boundary: InstallationBoundary {
            revision: 0,
            last_epoch: 0,
            current: None,
            contexts: vec![],
            shared_work_pending: false,
        },
        state: DeviceState::default(),
        fail: false,
    };
    let mut installer = Installer::new(device).unwrap();
    let p = MachineProfile::reference();
    let image = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &p).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let active = installer.activate(approval).unwrap();
    (installer, active)
}

#[test]
fn replay_rejects_impossible_batches_without_consuming_the_input() {
    let (mut installer, active) = setup();
    let binding = ExecutionBinding::installed(&active);
    let first = request(1, 10, 1);
    let second = request(2, 11, 2);
    installer.backend_mut().state.slots = vec![slot(first), slot(second)];
    for events in [
        vec![success(2, first)],
        vec![success(3, second)],
        vec![success(3, request(1, 9, 1))],
        vec![response(3, first, RequestOutcome::Success(vec![0; 7]))],
        vec![
            success(3, first),
            response(3, second, RequestOutcome::Error { confirmed: 4 }),
        ],
    ] {
        let cycle = events[0].cycle;
        let scenario = Scenario {
            binding,
            initial_memory: vec![],
            events,
        };
        let mut replay = Replay::new(&scenario, &active).unwrap();
        replay.start(installer.backend_mut()).unwrap();
        assert!(
            replay
                .external_boundary(installer.backend_mut(), cycle)
                .is_err()
        );
        assert!(replay.finish().is_err());
        assert!(installer.backend().state.applied.is_empty());
    }
    let scenario = Scenario {
        binding,
        initial_memory: vec![],
        events: vec![
            success(3, first),
            success(3, second),
            ExternalEvent {
                cycle: 3,
                kind: EventKind::InterruptLevel {
                    context: CONTEXT,
                    line: 1,
                    high: true,
                },
            },
        ],
    };
    let mut replay = Replay::new(&scenario, &active).unwrap();
    replay.start(installer.backend_mut()).unwrap();
    assert!(
        replay
            .external_boundary(installer.backend_mut(), 4)
            .is_err()
    );
    installer.backend_mut().fail = true;
    assert!(
        replay
            .external_boundary(installer.backend_mut(), 3)
            .is_err()
    );
    installer.backend_mut().fail = false;
    replay
        .external_boundary(installer.backend_mut(), 3)
        .unwrap();
    assert_eq!(installer.backend().state.applied, scenario.events);
    assert!(
        replay
            .external_boundary(installer.backend_mut(), 3)
            .is_err()
    );
    replay.finish().unwrap();
}

#[test]
fn checkpoint_binds_consumed_history_and_replays_identical_tail() {
    let (mut installer, active) = setup();
    let first = request(1, 10, 1);
    let second = request(1, 11, 2);
    let binding = ExecutionBinding::installed(&active);
    let scenario = Scenario {
        binding,
        initial_memory: vec![strata64::v1::execution::MemoryBytes {
            space: strata64::v1::execution::AddressSpace::Dram,
            base: 12,
            bytes: vec![1, 2, 3],
        }],
        events: vec![success(3, first), success(5, second)],
    };
    let mut replay = Replay::new(&scenario, &active).unwrap();
    assert!(
        replay
            .external_boundary(installer.backend_mut(), 3)
            .is_err()
    );
    replay.start(installer.backend_mut()).unwrap();
    assert!(replay.start(installer.backend_mut()).is_err());
    installer.backend_mut().state.slots = vec![slot(first)];
    replay
        .external_boundary(installer.backend_mut(), 3)
        .unwrap();
    installer.backend_mut().state.slots = vec![slot(second)];
    let checkpoint = replay.checkpoint(installer.backend()).unwrap();
    assert_eq!(checkpoint.event_cursor(), 1);
    assert_eq!(checkpoint.snapshot().memory, scenario.initial_memory);
    replay
        .external_boundary(installer.backend_mut(), 5)
        .unwrap();
    replay.finish().unwrap();
    let applied = installer.backend().state.applied.clone();

    let (mut clone, clone_active) = setup();
    let mut other_scenario = scenario.clone();
    other_scenario.events[0] = response(3, first, RequestOutcome::Error { confirmed: 0 });
    let mut incompatible = Replay::new(&other_scenario, &clone_active).unwrap();
    assert!(
        incompatible
            .restore_isolated(clone.backend_mut(), &checkpoint)
            .is_err()
    );
    let mut restored = Replay::new(&scenario, &clone_active).unwrap();
    restored
        .restore_isolated(clone.backend_mut(), &checkpoint)
        .unwrap();
    assert!(restored.external_boundary(clone.backend_mut(), 3).is_err());
    restored.external_boundary(clone.backend_mut(), 5).unwrap();
    assert_eq!(clone.backend().state.applied, applied);
    restored.finish().unwrap();

    other_scenario = scenario.clone();
    other_scenario.events[1] = success(5, request(1, 10, 2));
    assert!(Replay::new(&other_scenario, &active).is_err());
    other_scenario = scenario.clone();
    other_scenario.events.reverse();
    assert!(Replay::new(&other_scenario, &active).is_err());
    other_scenario = scenario.clone();
    other_scenario.binding.installation.epoch += 1;
    assert!(Replay::new(&other_scenario, &active).is_err());
}

#[test]
fn replay_preserves_confirmed_dma_prefix_across_an_error() {
    let (mut installer, active) = setup();
    let key = request(0, 1, 1);
    let make = |confirmed| Scenario {
        binding: ExecutionBinding::installed(&active),
        initial_memory: vec![],
        events: vec![
            ExternalEvent {
                cycle: 3,
                kind: EventKind::Progress {
                    request: key,
                    confirmed: 4,
                },
            },
            response(3, key, RequestOutcome::Error { confirmed }),
        ],
    };
    installer.backend_mut().state.slots = vec![ResponseSlot {
        atomic_progress: false,
        chunk_limit: 4,
        ..slot(key)
    }];
    let bad = make(3);
    let mut replay = Replay::new(&bad, &active).unwrap();
    replay.start(installer.backend_mut()).unwrap();
    assert!(
        replay
            .external_boundary(installer.backend_mut(), 3)
            .is_err()
    );
    assert!(installer.backend().state.applied.is_empty());
    let good = make(4);
    let mut replay = Replay::new(&good, &active).unwrap();
    replay.start(installer.backend_mut()).unwrap();
    replay
        .external_boundary(installer.backend_mut(), 3)
        .unwrap();
    assert_eq!(installer.backend().state.applied, good.events);
    replay.finish().unwrap();
}
