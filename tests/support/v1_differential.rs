//! Compare the portable boundary of independently installed engines.
use strata64::v1::{
    cycle::CycleSimulator,
    execution::{
        ExecutionBackend, ExecutionBinding, ExecutionStop, ExternalEvent, MemoryBytes, Replay,
        Scenario, Snapshot, TraceKind, TraceRecord,
    },
    functional::Functional,
    install::{InstalledDeployment, Installer},
    verify::VerifiedDeployment,
};

pub struct Outcome {
    pub stop: ExecutionStop,
    pub trace: Vec<TraceRecord>,
    pub snapshot: Snapshot,
}

fn normalize_stop(stop: &mut Option<ExecutionStop>) {
    if let Some(ExecutionStop::Architectural(fault)) = stop {
        fault.message.clear();
    }
}

pub fn assert_trace(cycle: &mut [TraceRecord], functional: &mut [TraceRecord], label: &str) {
    for trace in [&mut *cycle, &mut *functional] {
        for record in trace {
            if let TraceKind::Fault(fault) = &mut record.event {
                fault.message.clear();
            }
        }
    }
    assert_eq!(cycle, functional, "{label} ordered trace");
}

pub fn assert_snapshot(cycle: &mut Snapshot, functional: &mut Snapshot, label: &str) {
    for state in [&mut *cycle, &mut *functional] {
        for context in &mut state.contexts {
            // Pending writebacks are a set indexed by physical destination and
            // delivery cycle. The issue-ordered ACT, SSB and FIFO stay ordered.
            let order = |w: &strata64::v1::execution::PendingResult| (w.ready_cycle, w.destination);
            context.bank.pending.sort_by_key(order);
            if let Some(saved) = &mut context.suspended {
                saved.fault.message.clear();
                saved.bank.pending.sort_by_key(order);
            }
        }
    }
    assert_eq!(cycle.binding, functional.binding, "{label} installation");
    assert_eq!(cycle.cores, functional.cores, "{label} core state");
    assert_eq!(
        cycle.contexts.len(),
        functional.contexts.len(),
        "{label} context count"
    );
    for (a, b) in cycle.contexts.iter().zip(&functional.contexts) {
        assert_eq!(a, b, "{label} context {:?}", a.context);
    }
    assert_eq!(cycle.ownership, functional.ownership, "{label} ownership");
    assert_eq!(
        cycle.mailboxes, functional.mailboxes,
        "{label} mailbox order and contents"
    );
    assert_eq!(
        cycle.memory.len(),
        functional.memory.len(),
        "{label} memory range count"
    );
    for (a, b) in cycle.memory.iter().zip(&functional.memory) {
        assert_eq!(
            (a.space, a.base, a.bytes.len()),
            (b.space, b.base, b.bytes.len()),
            "{label} memory range"
        );
        if a.bytes != b.bytes
            && let Some(offset) = a.bytes.iter().zip(&b.bytes).position(|(a, b)| a != b)
        {
            panic!(
                "{label} {:?} byte {:#x}: cycle={:#04x}, functional={:#04x}",
                a.space,
                a.base + offset as u64,
                a.bytes[offset],
                b.bytes[offset]
            );
        }
    }
}

struct Replica<'a, B> {
    installer: Installer<B>,
    image: InstalledDeployment,
    replay: Replay<'a>,
    fork: u64,
}

impl<'a, B: Default + ExecutionBackend> Replica<'a, B> {
    fn from_checkpoint(
        original: &B,
        replay: &Replay<'a>,
        approval: &VerifiedDeployment,
        scenario: &'a Scenario,
        fork: u64,
    ) -> Self {
        let checkpoint = replay.checkpoint(original).unwrap();
        let mut installer = Installer::new(B::default()).unwrap();
        let image = installer.activate(approval.clone()).unwrap();
        let mut replay = Replay::new(scenario, &image).unwrap();
        replay
            .restore_isolated(installer.backend_mut(), &checkpoint)
            .unwrap();
        let restored = replay.checkpoint(installer.backend()).unwrap();
        assert!(
            restored.snapshot() == checkpoint.snapshot(),
            "restore at {fork}"
        );
        assert_eq!(restored.event_cursor(), checkpoint.event_cursor());
        Self {
            installer,
            image,
            replay,
            fork,
        }
    }

    fn check_next(
        &mut self,
        step: impl FnOnce(
            &mut B,
            &InstalledDeployment,
            &mut Replay<'a>,
        ) -> (Vec<TraceRecord>, Option<ExecutionStop>, Snapshot),
        trace: &[TraceRecord],
        stop: &Option<ExecutionStop>,
        state: &Snapshot,
        label: &str,
    ) {
        let (actual_trace, actual_stop, restored) =
            step(self.installer.backend_mut(), &self.image, &mut self.replay);
        assert_eq!(actual_trace, trace, "{label} trace from fork {}", self.fork);
        assert_eq!(&actual_stop, stop, "{label} stop from fork {}", self.fork);
        assert!(
            &restored == state,
            "{label} snapshot from fork {}",
            self.fork
        );
        if actual_stop.is_some() {
            self.replay.finish().unwrap();
        }
    }
}

pub fn run(
    approval: VerifiedDeployment,
    initial_memory: Vec<MemoryBytes>,
    events: Vec<ExternalEvent>,
    max_boundaries: u64,
    observe: impl FnMut(u64, &[TraceRecord], &Snapshot),
) -> Outcome {
    run_with_checkpoints(
        approval,
        initial_memory,
        events,
        max_boundaries,
        &[],
        observe,
    )
}

/// Fork after the selected boundary. Each fork must reproduce every subsequent
/// boundary, including native backend details needed to emit the exact trace.
pub fn run_with_checkpoints(
    approval: VerifiedDeployment,
    initial_memory: Vec<MemoryBytes>,
    events: Vec<ExternalEvent>,
    max_boundaries: u64,
    checkpoints: &[u64],
    mut observe: impl FnMut(u64, &[TraceRecord], &Snapshot),
) -> Outcome {
    assert!(checkpoints.windows(2).all(|pair| pair[0] < pair[1]));
    let mut cycle = Installer::new(CycleSimulator::default()).unwrap();
    let mut functional = Installer::new(Functional::default()).unwrap();
    let a = cycle.activate(approval.clone()).unwrap();
    let b = functional.activate(approval.clone()).unwrap();
    let scenario = Scenario {
        binding: ExecutionBinding::installed(&a),
        initial_memory,
        events,
    };
    let mut first = Replay::new(&scenario, &a).unwrap();
    let mut second = Replay::new(&scenario, &b).unwrap();
    first.start(cycle.backend_mut()).unwrap();
    second.start(functional.backend_mut()).unwrap();
    assert_snapshot(
        &mut cycle.backend().snapshot(&a).unwrap(),
        &mut functional.backend().snapshot(&b).unwrap(),
        "reset",
    );
    let mut trace = Vec::new();
    let mut cycle_replicas = Vec::<Replica<'_, CycleSimulator>>::new();
    let mut functional_replicas = Vec::<Replica<'_, Functional>>::new();
    for boundary in 0..max_boundaries {
        let label = format!("boundary {boundary}");
        let mut actual = cycle
            .backend_mut()
            .replay_step(&a, &mut first)
            .unwrap_or_else(|e| panic!("{label} cycle replay: {e}"));
        let mut expected = functional
            .backend_mut()
            .replay_step(&b, &mut second)
            .unwrap_or_else(|e| panic!("{label} functional replay: {e}"));
        let mut snapshot = cycle.backend().snapshot(&a).unwrap();
        let mut functional_state = functional.backend().snapshot(&b).unwrap();
        for replica in &mut cycle_replicas {
            replica.check_next(
                |backend, image, replay| {
                    let result = backend.replay_step(image, replay).unwrap();
                    (result.trace, result.stop, backend.snapshot(image).unwrap())
                },
                &actual.trace,
                &actual.stop,
                &snapshot,
                &label,
            );
        }
        for replica in &mut functional_replicas {
            replica.check_next(
                |backend, image, replay| {
                    let result = backend.replay_step(image, replay).unwrap();
                    (result.trace, result.stop, backend.snapshot(image).unwrap())
                },
                &expected.trace,
                &expected.stop,
                &functional_state,
                &label,
            );
        }
        if checkpoints.contains(&boundary) {
            assert!(
                actual.stop.is_none(),
                "{label} must still have a trace to replay"
            );
            cycle_replicas.push(Replica::from_checkpoint(
                cycle.backend(),
                &first,
                &approval,
                &scenario,
                boundary,
            ));
            functional_replicas.push(Replica::from_checkpoint(
                functional.backend(),
                &second,
                &approval,
                &scenario,
                boundary,
            ));
        }
        assert_trace(&mut actual.trace, &mut expected.trace, &label);
        normalize_stop(&mut actual.stop);
        normalize_stop(&mut expected.stop);
        assert_eq!(actual.stop, expected.stop, "{label} stop");
        assert_snapshot(&mut snapshot, &mut functional_state, &label);
        observe(boundary, &actual.trace, &snapshot);
        trace.extend(actual.trace);
        if let Some(stop) = actual.stop {
            assert_eq!(
                cycle_replicas.len(),
                checkpoints.len(),
                "missed a requested fork"
            );
            first.finish().unwrap();
            second.finish().unwrap();
            return Outcome {
                stop,
                trace,
                snapshot,
            };
        }
    }
    panic!("fixture exceeded its {max_boundaries}-boundary test budget");
}
