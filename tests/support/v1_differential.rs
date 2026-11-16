//! Compare the portable boundary of independently installed engines.
use strata64::v1::{
    cycle::CycleSimulator,
    execution::{
        ExecutionBinding, ExecutionStop, ExternalEvent, MemoryBytes, Replay, Scenario, Snapshot,
        TraceKind, TraceRecord,
    },
    functional::Functional,
    install::Installer,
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
        if let Some(offset) = a.bytes.iter().zip(&b.bytes).position(|(a, b)| a != b) {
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

pub fn run(
    approval: VerifiedDeployment,
    initial_memory: Vec<MemoryBytes>,
    events: Vec<ExternalEvent>,
    max_boundaries: u64,
    mut observe: impl FnMut(u64, &[TraceRecord], &Snapshot),
) -> Outcome {
    let mut cycle = Installer::new(CycleSimulator::default()).unwrap();
    let mut functional = Installer::new(Functional::default()).unwrap();
    let a = cycle.activate(approval.clone()).unwrap();
    let b = functional.activate(approval).unwrap();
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
        assert_trace(&mut actual.trace, &mut expected.trace, &label);
        normalize_stop(&mut actual.stop);
        normalize_stop(&mut expected.stop);
        assert_eq!(actual.stop, expected.stop, "{label} stop");
        let mut snapshot = cycle.backend().snapshot(&a).unwrap();
        assert_snapshot(
            &mut snapshot,
            &mut functional.backend().snapshot(&b).unwrap(),
            &label,
        );
        observe(boundary, &actual.trace, &snapshot);
        trace.extend(actual.trace);
        if let Some(stop) = actual.stop {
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
