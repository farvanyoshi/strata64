#[path = "support/v1_differential.rs"]
mod differential;
#[path = "support/v1_image.rs"]
mod fixture;

use strata64::v1::{
    cycle::CycleSimulator,
    diagnostic::{Cause, HostStop},
    execution::{
        AddressSpace, ExecutionBinding, ExecutionStop, MemoryBytes, Replay, Scenario, TraceKind,
        TraceRecord,
    },
    install::{InstalledDeployment, Installer},
    profile::MachineProfile,
    verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
};

fn approved(source: &str, mode: u64) -> VerifiedDeployment {
    let image = fixture::state_model_image(source, mode, false, 5);
    let profile = MachineProfile::reference();
    verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap()
}

fn install(source: &str, mode: u64) -> (Installer<CycleSimulator>, InstalledDeployment) {
    let mut simulator = Installer::new(CycleSimulator::default()).unwrap();
    let image = simulator.activate(approved(source, mode)).unwrap();
    (simulator, image)
}

fn issue_cycles(trace: &[TraceRecord]) -> Vec<u128> {
    trace
        .iter()
        .filter_map(|r| matches!(r.event, TraceKind::Issue { .. }).then_some(r.cycle))
        .collect()
}

fn agree(source: &str, mode: u64, expected_issue_cycles: &[u128]) -> Vec<TraceRecord> {
    let run = differential::run(approved(source, mode), vec![], vec![], 500, |_, _, _| {});
    assert_eq!(run.stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&run.trace), expected_issue_cycles);
    run.trace
}

#[test]
fn v1_cycle_scalar_bundles_and_fixed_interleave_follow_leq() {
    let source = "{movi 8,0,7; movi 9,0,13}\n{mov 8,9,0; mov 9,8,0}\n{mul 10,8,9}\n{nop.n 0,0,2}\n{add 11,10,8}\n{halt 0,0,0}";
    for (mode, issues, multiply) in [(0, [1, 2, 3, 4, 6, 7], 6), (2, [4, 8, 12, 16, 20, 24], 15)] {
        let trace = agree(source, mode, &issues);
        assert!(trace.iter().any(|r| r.cycle == multiply
            && matches!(&r.event, TraceKind::Writeback(w) if w.destination.index == 10 && w.value[0] == 91)));
    }
}

#[test]
fn v1_cycle_preparations_hold_data_and_age_across_control() {
    for (delay, issues) in [
        (2, [1, 2, 4, 7, 8]),
        (3, [1, 2, 5, 6, 7]),
        (4, [1, 2, 6, 7, 8]),
    ] {
        let source = format!(
            "{{bprep 3,@taken}}\n{{nop.n 0,0,{delay}}}\n{{bset 3,0,0; br.reg 3,0,0}}\n{{halt 0,0,0}}\ntaken:\n{{movi 8,0,9}}\n{{halt 0,0,0}}"
        );
        agree(&source, 0, &issues);
    }
    let overwritten = "{bprep 1,@wrong}\n{bprep 1,@right}\n{nop.n 0,0,3}\n{br.reg 1,0,0}\nwrong:\n{halt 0,0,0}\nright:\n{movi 8,0,5}\n{halt 0,0,0}";
    agree(overwritten, 0, &[1, 2, 3, 6, 7, 8]);
}

#[test]
fn v1_cycle_rotating_writebacks_keep_physical_destinations() {
    let source = "{movi 8,0,2}\n{loop.set 0,8,2}\nbody:\n{mul 32,8,8; br.ctop @body}\n{nop.n 0,0,2}\n{mov 9,35,0}\n{halt 0,0,0}";
    let trace = agree(source, 0, &[1, 2, 3, 4, 5, 6, 7, 9, 10]);
    let destinations: Vec<_> = trace
        .iter()
        .filter_map(|r| match &r.event {
            TraceKind::Writeback(w)
                if w.destination.bank == strata64::v1::Bank::Scalar
                    && w.destination.index >= 32 =>
            {
                Some((r.cycle, w.destination.index, w.value[0]))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        destinations,
        [(6, 32, 4), (7, 63, 4), (8, 62, 4), (9, 61, 4)]
    );
}

#[test]
fn v1_cycle_five_vector_results_publish_before_issue_and_six_are_rejected() {
    use strata64::v1::Bank;
    let source = "{vrcp 1,0,0 [1]; vrsq 2,0,0 [1]}\n{nop.n 0,0,1}\n{vadd 3,0,0 [1]; vsub 4,0,0 [1]}\n{vld 5,0,0}\n{nop.n 0,0,2}\n{vext 8,5,0 [1]}\n{halt 0,0,0}";
    let trace = agree(source, 0, &[1, 2, 3, 4, 5, 7, 8]);
    let at_boundary: Vec<_> = trace.iter().filter(|item| item.cycle == 7).collect();
    let (issue, writes) = at_boundary.split_last().unwrap();
    assert!(matches!(issue.event, TraceKind::Issue { .. }));
    assert_eq!(
        writes
            .iter()
            .map(|record| match &record.event {
                TraceKind::Writeback(w) if w.destination.bank == Bank::Vector =>
                    w.destination.index,
                event => panic!("expected a vector writeback, got {event:?}"),
            })
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );

    for (source, diagnostic) in [
        (
            source.replace("{vld 5,0,0}", "{vld 5,0,0; vld 6,0,0}"),
            "writeback",
        ),
        (
            source.replace("{nop.n 0,0,2}", "{nop.n 0,0,1}"),
            "readiness",
        ),
    ] {
        let profile = MachineProfile::reference();
        let image = fixture::state_model_image(&source, 0, false, 5);
        let error = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap_err();
        assert!(error.obligation.contains(diagnostic), "{error}");
    }
}

#[test]
fn v1_cycle_prepared_fetch_copies_every_syllable_across_the_bank_boundary() {
    let prefix = "{bprep 1,@entry}\n{nop.n 0,0,3}\n{br.reg 1,0,0}\n";
    let prefix_words = strata64::v1::assembly::assemble(
        &format!("{prefix}entry:\n{{halt 0,0,0}}"),
        Default::default(),
    )
    .unwrap()
    .len()
        - 1;
    let source = format!(
        "{prefix}{}entry:\n{{movi 8,0,7 [1,0]}}\n{{halt 0,0,0}}",
        "{halt 0,0,0}\n".repeat(15 - prefix_words)
    );
    let trace = agree(&source, 0, &[1, 2, 5, 6, 7]);
    assert!(
        trace
            .iter()
            .any(|r| r.cycle == 6 && r.event == (TraceKind::Issue { pc: 15 }))
    );
    assert!(trace.iter().any(|r| r.cycle == 7 &&
        matches!(&r.event, TraceKind::Writeback(w) if w.destination.index == 8 && w.value[0] == 71)));
}

#[test]
fn v1_cycle_fault_cancels_postincrement_and_drains_earlier_write() {
    let source = "{movi 1,0,1}\n{movi 8,0,7}\n{mul 32,8,8}\n{ld.lsd 9,1,1; bprep 3,@done}\n{nop.n 0,0,4}\ndone:\n{halt 0,0,0}";
    let (mut cycle, image) = install(source, 0);
    let mut trace = Vec::new();
    let stop = cycle
        .backend_mut()
        .run(&image, 32, |r| trace.push(r.clone()))
        .unwrap();
    let ExecutionStop::Architectural(fault) = stop else {
        panic!("{stop:?}")
    };
    assert_eq!(
        (
            fault.cause,
            fault.pc,
            fault.detected_cycle,
            fault.ready_cycle,
            fault.bad_address
        ),
        (Cause::Data, 3, 4, 6, Some(1))
    );
    assert_eq!(issue_cycles(&trace), [1, 2, 3]);
    let state = cycle.backend().snapshot(&image).unwrap();
    let saved = &state.contexts[0].suspended.as_ref().unwrap().bank;
    assert_eq!(saved.registers.scalar[1], 1);
    assert_eq!(saved.registers.scalar[32], 49);
    assert!(saved.pending.is_empty());
    assert_eq!(state.cores[0].fetch_counts[1], 0);
}

#[test]
fn v1_cycle_restores_pending_loads_in_a_fresh_replay_world() {
    let source = "{movi 1,0,0}\n{ld.lsd 8,1,1}\n{nop.n 0,0,2}\n{mov 9,8,0}\n{halt 0,0,0}";
    let (mut cycle, image) = install(source, 0);
    let scenario = Scenario {
        binding: ExecutionBinding::installed(&image),
        initial_memory: vec![MemoryBytes {
            space: AddressSpace::Local(0),
            base: 0,
            bytes: 77u64.to_le_bytes().to_vec(),
        }],
        events: vec![],
    };
    let mut replay = Replay::new(&scenario, &image).unwrap();
    replay.start(cycle.backend_mut()).unwrap();
    for _ in 0..3 {
        assert!(
            cycle
                .backend_mut()
                .replay_step(&image, &mut replay)
                .unwrap()
                .stop
                .is_none()
        );
    }
    let checkpoint = replay.checkpoint(cycle.backend()).unwrap();
    assert_eq!(checkpoint.snapshot().contexts[0].bank.pending.len(), 2);
    let (mut resumed, fresh_image) = install(source, 0);
    let mut rerun = Replay::new(&scenario, &fresh_image).unwrap();
    rerun
        .restore_isolated(resumed.backend_mut(), &checkpoint)
        .unwrap();
    let mut issue = Vec::new();
    loop {
        let a = cycle
            .backend_mut()
            .replay_step(&image, &mut replay)
            .unwrap();
        let b = resumed
            .backend_mut()
            .replay_step(&fresh_image, &mut rerun)
            .unwrap();
        assert_eq!(a.trace, b.trace);
        issue.extend(a.trace);
        assert_eq!(a.stop, b.stop);
        if a.stop.is_some() {
            break;
        }
    }
    let final_state = resumed.backend().snapshot(&fresh_image).unwrap();
    assert_eq!(final_state.contexts[0].bank.registers.scalar[9], 77);
    assert_eq!(final_state.contexts[0].bank.registers.scalar[1], 8);
    assert_eq!(issue_cycles(&issue), [3, 5, 6]);
    assert!(final_state == cycle.backend().snapshot(&image).unwrap());
}

#[test]
fn v1_cycle_replacement_cannot_reuse_a_handle() {
    let source = "{halt 0,0,0}";
    let (mut cycle, image) = install(source, 0);
    assert!(cycle.activate(approved(source, 0)).is_err());
    assert_eq!(
        cycle.backend_mut().run(&image, 0, |_| {}).unwrap(),
        ExecutionStop::Host(HostStop::CycleBudget)
    );
    assert_eq!(
        cycle.backend_mut().run(&image, 3, |_| {}).unwrap(),
        ExecutionStop::Halted
    );
    let next = cycle.activate(approved(source, 0)).unwrap();
    assert!(next.identity().epoch > image.identity().epoch);
    assert!(cycle.backend_mut().step(&image).is_err());
    assert_eq!(cycle.backend().snapshot(&next).unwrap().cores[0].cycle, 0);
}

fn compare_replay(
    source: &str,
    mode: u64,
    initial_memory: Vec<MemoryBytes>,
    events: Vec<strata64::v1::execution::ExternalEvent>,
) -> (Vec<TraceRecord>, strata64::v1::execution::Snapshot) {
    let run = differential::run(
        approved(source, mode),
        initial_memory,
        events,
        100,
        |_, _, _| {},
    );
    assert_eq!(run.stop, ExecutionStop::Halted);
    (run.trace, run.snapshot)
}

#[test]
fn v1_cycle_vector_numeric_pipelines_match_known_result_bits() {
    let data: Vec<_> = [0x3f80_0000u64, 0x3380_0000, 0x3f00_0000]
        .into_iter()
        .flat_map(u64::to_le_bytes)
        .collect();
    let source = "{movi 1,0,8; movi 2,0,16}\n{ld.lsd 8,0,0; ld.lsd 9,1,0}\n{ld.lsd 10,2,0}\n{nop.n 0,0,2}\n{fadd 11,8,9 [1]; vbcast 1,10,0 [1]}\n{vexp2 2,1,0 [1]; vrcp 3,1,0 [1]}\n{vrsq 4,1,0 [1]}\n{nop.n 0,0,5}\n{vext 12,2,0 [1]; vext 13,3,0 [1]}\n{vext 14,4,0 [1]; aesenclast 5,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    let (_, state) = compare_replay(
        source,
        0,
        vec![MemoryBytes {
            space: AddressSpace::Local(0),
            base: 0,
            bytes: data,
        }],
        vec![],
    );
    let bank = &state.contexts[0].bank;
    assert_eq!(
        &bank.registers.scalar[11..15],
        &[0x3f80_0000, 0x3fb5_0800, 0x4000_0000, 0x3fb5_0800]
    );
    assert_eq!(bank.registers.vector[5], [0x6363_6363_6363_6363; 4]);
}

#[test]
fn v1_cycle_waits_use_explicit_responses_and_original_timed_boundary() {
    use strata64::v1::{
        deployment::ContextId,
        diagnostic::{TagIdentity, TagKind},
        execution::{EventKind, ExternalEvent, RequestKey, RequestOutcome},
    };
    let source = "{movi 8,0,3}\n{amo.add 0,0,8}\n{ldg.wait 9,0,0}\n{halt 0,0,0}";
    for (mode, response, completion) in [(0, 3, 4), (1, 3, 8), (1, 8, 8)] {
        let event = ExternalEvent {
            cycle: response,
            kind: EventKind::Response {
                request: RequestKey {
                    context: ContextId { core: 0, thread: 0 },
                    tag: TagIdentity {
                        bank: TagKind::Async,
                        index: 0,
                        generation: 1,
                    },
                    sequence: 1,
                },
                outcome: RequestOutcome::Success(vec![]),
            },
        };
        let data = MemoryBytes {
            space: AddressSpace::Dram,
            base: 0,
            bytes: 17u64.to_le_bytes().to_vec(),
        };
        let (trace, state) = compare_replay(source, mode, vec![data], vec![event]);
        assert_eq!(state.contexts[0].bank.registers.scalar[9], 17);
        assert_eq!(state.contexts[0].issue_count, 4);
        assert_eq!(
            trace
                .iter()
                .find(|r| matches!(r.event, TraceKind::WaitPublication { .. }))
                .unwrap()
                .cycle,
            completion
        );
        assert_eq!(
            trace
                .iter()
                .find(|r| matches!(r.event, TraceKind::Publication(_)))
                .unwrap()
                .cycle,
            response
        );
    }
}

fn dma_event(
    cycle: u128,
    kind: impl FnOnce(strata64::v1::execution::RequestKey) -> strata64::v1::execution::EventKind,
) -> strata64::v1::execution::ExternalEvent {
    use strata64::v1::{
        deployment::ContextId,
        diagnostic::{TagIdentity, TagKind},
        execution::{ExternalEvent, RequestKey},
    };
    ExternalEvent {
        cycle,
        kind: kind(RequestKey {
            context: ContextId { core: 0, thread: 0 },
            tag: TagIdentity {
                bank: TagKind::Dma,
                index: 0,
                generation: 1,
            },
            sequence: 1,
        }),
    }
}

#[test]
fn v1_cycle_dma_publishes_the_inbound_bytes_after_service() {
    use strata64::v1::execution::{EventKind, RequestOutcome};
    let source = "{movi 2,0,0 [1]}\n{dma.get 0,0,2 [0]}\n{dma.wait 0,0,0}\n{ld.lsd 9,0,0}\n{nop.n 0,0,3}\n{halt 0,0,0}";
    let bytes: Vec<_> = (1..65).collect();
    for (mode, publication) in [(0, 5), (1, 8)] {
        let (trace, state) = compare_replay(
            source,
            mode,
            vec![MemoryBytes {
                space: AddressSpace::Dram,
                base: 0,
                bytes: bytes.clone(),
            }],
            vec![dma_event(4, |request| EventKind::Response {
                request,
                outcome: RequestOutcome::Success(vec![]),
            })],
        );
        assert_eq!(
            state.contexts[0].bank.registers.scalar[9],
            0x0807_0605_0403_0201
        );
        let local = trace.iter().find(|r| matches!(&r.event, TraceKind::Publication(p) if p.space == AddressSpace::Local(0))).unwrap();
        assert_eq!(local.cycle, publication);
        assert_eq!(&state.memory[0].bytes[..64], &bytes);
    }
    compare_replay(
        "{dma.get 0,0,0 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
        0,
        vec![],
        vec![],
    );
}

#[test]
fn v1_cycle_dma_overlap_reads_one_source_image() {
    use strata64::v1::execution::{EventKind, RequestOutcome};
    let source =
        "{movi 1,0,8; movi 2,0,0 [1]}\n{dma.copy 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let bytes: Vec<_> = (0..72).collect();
    let events = vec![
        dma_event(4, |request| EventKind::Progress {
            request,
            confirmed: 32,
        }),
        dma_event(5, |request| EventKind::Response {
            request,
            outcome: RequestOutcome::Success(vec![]),
        }),
    ];
    let (_, state) = compare_replay(
        source,
        0,
        vec![MemoryBytes {
            space: AddressSpace::Dram,
            base: 0,
            bytes: bytes.clone(),
        }],
        events,
    );
    let dram = state
        .memory
        .iter()
        .find(|p| p.space == AddressSpace::Dram)
        .unwrap();
    assert_eq!(&dram.bytes[8..72], &bytes[..64]);
}

#[test]
fn v1_cycle_dma_rejected_batch_keeps_the_fixed_boundary_available() {
    use strata64::v1::{
        execution::{EventKind, ExecutionBackend, RequestOutcome},
        install::InstallationBackend,
    };
    let source = "{movi 2,0,0 [1]}\n{dma.put 0,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let (mut cycle, image) = install(source, 0);
    let binding = ExecutionBinding::installed(&image);
    let revision = cycle.backend().installation_boundary().revision;
    cycle
        .backend_mut()
        .initialize_scenario(
            binding,
            revision,
            &[MemoryBytes {
                space: AddressSpace::Local(0),
                base: 0,
                bytes: vec![13; 64],
            }],
        )
        .unwrap();
    for _ in 0..4 {
        cycle.backend_mut().step(&image).unwrap();
    }
    let before = cycle.backend().snapshot(&image).unwrap();
    let rev = cycle.backend().installation_boundary().revision;
    let prefix = dma_event(4, |request| EventKind::Progress {
        request,
        confirmed: 32,
    });
    let invalid = dma_event(4, |request| EventKind::Response {
        request,
        outcome: RequestOutcome::Error { confirmed: 16 },
    });
    assert!(
        cycle
            .backend_mut()
            .apply_external(binding, rev, 4, &[prefix.clone(), invalid])
            .is_err()
    );
    assert!(before == cycle.backend().snapshot(&image).unwrap());
    assert_eq!(rev, cycle.backend().installation_boundary().revision);
    cycle
        .backend_mut()
        .apply_external(binding, rev, 4, &[prefix])
        .unwrap();
    cycle.backend_mut().step(&image).unwrap();
    let rev = cycle.backend().installation_boundary().revision;
    let failure = dma_event(5, |request| EventKind::Response {
        request,
        outcome: RequestOutcome::Error { confirmed: 32 },
    });
    cycle
        .backend_mut()
        .apply_external(binding, rev, 5, &[failure])
        .unwrap();
    let result = cycle.backend_mut().step(&image).unwrap();
    let Some(ExecutionStop::Architectural(fault)) = result.stop else {
        panic!("expected an external fault");
    };
    assert_eq!(fault.cause, Cause::External);
    assert!(
        fault
            .external
            .is_some_and(|p| p.completed == 32 && p.irreversible)
    );
    let state = cycle.backend().snapshot(&image).unwrap();
    let dram = state
        .memory
        .iter()
        .find(|p| p.space == AddressSpace::Dram)
        .unwrap();
    assert_eq!(&dram.bytes[..64], &[vec![13; 32], vec![0; 32]].concat());
}

#[test]
fn v1_cycle_host_retry_checks_the_original_register_capture() {
    use strata64::v1::{
        deployment::ContextId,
        execution::{ExecutionBackend, resume},
        verify::resume::ResumeBankId,
    };
    let (mut cycle, image) = install("{movi 8,0,7}\n{trap 0,0,0}", 0);
    let first = cycle.backend_mut().run(&image, 10, |_| {}).unwrap();
    assert!(
        matches!(first, ExecutionStop::Architectural(f) if f.cause == Cause::Trap && f.detected_cycle == 2)
    );
    let id = ContextId { core: 0, thread: 0 };
    let approval = image.approval();
    let inputs = AnalysisInputs::new(approval.images()[0].image(), approval.profile()).unwrap();
    let capture = cycle
        .backend()
        .capture_resume(ExecutionBinding::installed(&image))
        .unwrap();
    let mut forged = capture
        .bank(ResumeBankId {
            context: id,
            suspended: true,
        })
        .unwrap()
        .clone();
    forged.scalar[8] = 99;
    let frozen = cycle.backend().snapshot(&image).unwrap();
    assert!(
        resume(
            cycle.backend_mut(),
            &image,
            &inputs,
            id,
            Some(&forged),
            &Default::default()
        )
        .is_err()
    );
    assert!(cycle.backend().snapshot(&image).unwrap() == frozen);
    resume(
        cycle.backend_mut(),
        &image,
        &inputs,
        id,
        None,
        &Default::default(),
    )
    .unwrap();
    let next = cycle.backend_mut().run(&image, 10, |_| {}).unwrap();
    assert!(
        matches!(next, ExecutionStop::Architectural(f) if f.cause == Cause::Trap && f.detected_cycle == 3)
    );
}

#[test]
fn v1_cycle_checked_retry_keeps_live_speculative_origins() {
    use strata64::v1::{
        deployment::ContextId,
        execution::{ExecutionBackend, resume},
        verify::resume::ResumeBankId,
    };
    let cases = [
        "{ld.s 8,0,0}\n{nop.n 0,0,2}\n{trap 0,0,0}",
        "{ld.s 8,0,0}\n{nop.n 0,0,2}\n{mov 9,8,0}\n{movi 8,0,1}\n{movi 9,0,2}\n{trap 0,0,0}",
        "{ld.a 8,0,0}\n{nop.n 0,0,2}\n{ld.c 8,0,0}\n{nop.n 0,0,2}\n{trap 0,0,0}",
        "{movi 1,0,1}\n{ld.sa 8,1,0}\n{nop.n 0,0,2}\n{cmp.eq 2,8,0}\n{trap 0,0,0}",
        "{ld.s 8,0,0}\n{nop.n 0,0,2}\n{vbcast 1,8,0 [0]}\n{nop.n 0,0,3}\n{vext 9,1,0 [0]}\n{nop.n 0,0,3}\n{trap 0,0,0}",
        "{movi 2,0,16}\n{ld.a 8,0,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,0,2}\n{chk.a 8,@stop}\n{st.lsb 0,0,1}\n{trap 0,0,0}\nstop:\n{movi 8,0,0}\n{halt 0,0,0}",
        "{movi 2,0,16}\n{ld.s 8,0,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,0,2}\n{chk.s 8,@stop}\n{st.s 8,0,0}\n{vld 1,0,0}\n{nop.n 0,0,3}\n{trap 0,0,0}\nstop:\n{movi 8,0,0}\n{halt 0,0,0}",
    ];
    let id = ContextId { core: 0, thread: 0 };
    for source in cases {
        let (mut cycle, image) = install(source, 0);
        let initial = cycle.backend_mut().run(&image, 50, |_| {}).unwrap();
        assert!(
            matches!(initial, ExecutionStop::Architectural(f) if f.cause == Cause::Trap),
            "{source}"
        );
        let approval = image.approval();
        let input = AnalysisInputs::new(approval.images()[0].image(), approval.profile()).unwrap();
        let capture = cycle
            .backend()
            .capture_resume(ExecutionBinding::installed(&image))
            .unwrap_or_else(|e| panic!("{source}\n{e}"));
        let registers = capture
            .bank(ResumeBankId {
                context: id,
                suspended: true,
            })
            .unwrap();
        let mut forged = registers.clone();
        forged.scalar[0] = 1;
        let before = cycle.backend().snapshot(&image).unwrap();
        assert!(
            resume(
                cycle.backend_mut(),
                &image,
                &input,
                id,
                Some(&forged),
                &Default::default()
            )
            .is_err(),
            "{source}"
        );
        assert!(cycle.backend().snapshot(&image).unwrap() == before);
        resume(
            cycle.backend_mut(),
            &image,
            &input,
            id,
            Some(registers),
            &Default::default(),
        )
        .unwrap_or_else(|e| panic!("{source}\n{e}"));
        assert!(
            matches!(cycle.backend_mut().run(&image, 50, |_| {}).unwrap(),
            ExecutionStop::Architectural(f) if f.cause == Cause::Trap),
            "{source}"
        );
    }
}

#[test]
fn v1_cycle_cancelled_bundle_does_not_allocate_an_act_origin() {
    use strata64::v1::{deployment::ContextId, execution::resume};
    let (mut cycle, image) = install(
        "{movi 1,0,1}\n{ld.a 8,0,0; ld.lsd 9,1,0}\n{nop.n 0,0,3}\n{halt 0,0,0}",
        0,
    );
    let stop = cycle.backend_mut().run(&image, 20, |_| {}).unwrap();
    assert!(matches!(stop, ExecutionStop::Architectural(f) if f.cause == Cause::Data));
    let snapshot = cycle.backend().snapshot(&image).unwrap();
    let saved = snapshot.contexts[0].suspended.as_ref().unwrap();
    assert!(saved.bank.act.is_empty() && saved.bank.pending.is_empty());
    assert_eq!(saved.bank.registers.scalar[8], 0);
    let approval = image.approval();
    resume(
        cycle.backend_mut(),
        &image,
        &AnalysisInputs::new(approval.images()[0].image(), approval.profile()).unwrap(),
        ContextId { core: 0, thread: 0 },
        None,
        &Default::default(),
    )
    .unwrap();
    assert!(
        matches!(cycle.backend_mut().run(&image, 20, |_| {}).unwrap(),
        ExecutionStop::Architectural(f) if f.cause == Cause::Data)
    );
}

#[test]
fn v1_cycle_retry_preserves_act_eviction_order_without_retiring_live_results() {
    use strata64::v1::{deployment::ContextId, execution::resume};
    let mut source = String::new();
    for dest in 1..=33 {
        use std::fmt::Write;
        writeln!(source, "{{ld.a {dest},0,0}}").unwrap();
    }
    source.push_str("{nop.n 0,0,2}\n{trap 0,0,0}");
    let (mut cycle, image) = install(&source, 0);
    let stop = cycle.backend_mut().run(&image, 80, |_| {}).unwrap();
    assert!(matches!(stop, ExecutionStop::Architectural(f) if f.cause == Cause::Trap));
    let act = |snapshot: &strata64::v1::execution::Snapshot| {
        snapshot.contexts[0]
            .suspended
            .as_ref()
            .unwrap()
            .bank
            .act
            .iter()
            .map(|a| (a.scalar, a.generation, a.valid))
            .collect::<Vec<_>>()
    };
    let first = act(&cycle.backend().snapshot(&image).unwrap());
    assert_eq!(
        first,
        (2..=33)
            .map(|n| (n, u128::from(n), true))
            .collect::<Vec<_>>()
    );
    let approval = image.approval();
    let inputs = AnalysisInputs::new(approval.images()[0].image(), approval.profile()).unwrap();
    resume(
        cycle.backend_mut(),
        &image,
        &inputs,
        ContextId { core: 0, thread: 0 },
        None,
        &Default::default(),
    )
    .unwrap();
    let stop = cycle.backend_mut().run(&image, 10, |_| {}).unwrap();
    assert!(matches!(stop, ExecutionStop::Architectural(f) if f.cause == Cause::Trap));
    assert_eq!(act(&cycle.backend().snapshot(&image).unwrap()), first);
}

#[test]
fn v1_cycle_publishes_split_post_increment_and_wrapped_predicate_pair() {
    use strata64::v1::Bank;
    let program =
        "{movi 1,0,8}\n{ld.lsd 8,1,1}\n{mov 9,1,0}\n{nop.n 0,0,1}\n{mov 10,8,0}\n{halt 0,0,0}";
    let trace = agree(program, 0, &[1, 2, 3, 4, 5, 6]);
    assert!(trace.iter().any(|r| r.cycle == 3
        && matches!(&r.event, TraceKind::Writeback(w) if w.destination.index == 1 && w.value[0] == 16)));
    assert!(
        trace.iter().any(|r| r.cycle == 5
            && matches!(&r.event, TraceKind::Writeback(w) if w.destination.index == 8))
    );
    let early = fixture::state_model_image(&program.replace("{nop.n 0,0,1}\n", ""), 0, false, 5);
    let profile = MachineProfile::reference();
    assert!(
        verify_v1(
            &AnalysisInputs::new(&early, &profile).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation
        .contains("readiness")
    );

    let wrapped =
        "{movi 8,0,1}\n{mov.rs 4,8,0}\n{cmp.eq 14,0,0 [3]; cmp.ne 14,0,0 [3]}\n{halt 0,0,0}";
    let trace = agree(wrapped, 0, &[1, 2, 3, 4]);
    let writes: Vec<_> = trace
        .iter()
        .filter_map(|r| match &r.event {
            TraceKind::Writeback(w) if w.destination.bank == Bank::Predicate => {
                Some((r.cycle, w.destination.index, w.value[0]))
            }
            _ => None,
        })
        .collect();
    assert_eq!(writes, [(4, 15, 1), (4, 8, 1)]);
}

#[test]
fn duplicate_ready_preparations_support_native_handoff_and_false_guard() {
    let code = "{bprep 1,@callee}\n{bprep 2,@callee}\n{bprep 3,@done}\n{bprep 7,@callee}\n{nop.n 0,0,1}\n{br.call @callee}\ndone:\n{(p1) br.reg 7,0,0}\n{halt 0,0,0}\ncallee:\n{br.ret 0,0,0}";
    let trace = agree(code, 0, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert!(!trace.iter().any(|r| matches!(r.event, TraceKind::Fault(_))));
}

#[test]
fn complementary_writers_keep_their_predicate_proof_at_a_join() {
    let code = "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{cmp.eq 2,8,0}\n{(p2) br @left}\n{movi 9,0,22}\n{br @join}\nleft:\n{movi 9,0,11}\njoin:\n{(p2) addi 10,9,1; (p3) addi 10,9,2}\n{halt 0,0,0}";
    let approval = approved(code, 0);
    for (bits, value) in [(0u64, 12), (1, 24)] {
        let run = differential::run(
            approval.clone(),
            vec![MemoryBytes {
                space: AddressSpace::Local(0),
                base: 0,
                bytes: bits.to_le_bytes().to_vec(),
            }],
            vec![],
            20,
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let writes: Vec<_> = run
            .trace
            .iter()
            .filter_map(|r| match &r.event {
                TraceKind::Writeback(w)
                    if w.destination.bank == strata64::v1::Bank::Scalar
                        && w.destination.index == 10 =>
                {
                    Some(w.value[0])
                }
                _ => None,
            })
            .collect();
        assert_eq!(writes, [value]);
    }
    let bad = code.replace("join:\n", "{pnot 3,1,0}\njoin:\n");
    let image = fixture::state_model_image(&bad, 0, false, 5);
    let p = MachineProfile::reference();
    let error = verify_v1(
        &AnalysisInputs::new(&image, &p).unwrap(),
        &Default::default(),
    )
    .unwrap_err();
    assert!(error.detail.contains("write"), "{error}");
}

#[test]
fn replacement_rebinds_prepared_targets_and_scheduler_to_the_new_epoch() {
    use strata64::v1::functional::Functional;
    let old = approved(
        "{bprep 1,@target}\n{nop.n 0,0,3}\n{br.reg 1,0,0}\ntarget:\n{halt 0,0,0}",
        0,
    );
    let new = approved(
        "{br @target}\n{halt 0,0,0}\n{halt 0,0,0}\n{halt 0,0,0}\n\
         target:\n{movi 8,0,29}\n{halt 0,0,0}",
        2,
    );
    replace_prepared::<CycleSimulator>(&old, &new, |backend, image| {
        let step = backend.step(image)?;
        Ok((step.stop, step.trace))
    });
    replace_prepared::<Functional>(&old, &new, |backend, image| {
        let step = backend.step(image)?;
        Ok((step.stop, step.trace))
    });
}

fn replace_prepared<B: Default + strata64::v1::execution::ExecutionBackend>(
    first: &VerifiedDeployment,
    second: &VerifiedDeployment,
    step: impl Fn(
        &mut B,
        &InstalledDeployment,
    ) -> strata64::Result<(Option<ExecutionStop>, Vec<TraceRecord>)>,
) {
    let mut loader = Installer::new(B::default()).unwrap();
    let old = loader.activate(first.clone()).unwrap();
    let (stop, _) = (0..8)
        .find_map(|_| {
            let result = step(loader.backend_mut(), &old).unwrap();
            result.0.is_some().then_some(result)
        })
        .unwrap();
    assert_eq!(stop, Some(ExecutionStop::Halted));
    let binding = ExecutionBinding::installed(&old);
    let (state, _) = loader.backend().capture_checkpoint(binding).unwrap();
    let prep = &state.contexts[0].bank.preparations[0];
    assert_eq!((prep.slot, prep.pc, prep.generation), (1, 4, 1));

    let new = loader.activate(second.clone()).unwrap();
    assert_eq!(new.identity().epoch, old.identity().epoch + 1);
    assert!(step(loader.backend_mut(), &old).is_err());
    let binding = ExecutionBinding::installed(&new);
    let (state, _) = loader.backend().capture_checkpoint(binding).unwrap();
    assert!(state.contexts[0].bank.preparations.is_empty());
    assert_eq!(state.contexts[0].bank.preparation_generation, [0; 8]);
    assert_eq!(state.cores[0].mode, 2);
    let mut trace = vec![];
    let stop = (0..15)
        .find_map(|_| {
            let (stop, issued) = step(loader.backend_mut(), &new).unwrap();
            trace.extend(issued);
            stop
        })
        .unwrap();
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&trace), [4, 8, 12]);
    let (state, _) = loader.backend().capture_checkpoint(binding).unwrap();
    assert_eq!(state.contexts[0].bank.registers.scalar[8], 29);
    assert_eq!(state.cores[0].fetch_counts, [3, 0, 0]);
}

#[test]
fn memory_results_are_readable_at_due_cycle_and_reject_early_consumers() {
    let profile = MachineProfile::reference();
    let bytes = (0..128)
        .map(|index| 0x80 | (index & 0x3f))
        .collect::<Vec<u8>>();
    for (producer, consumer, due, expected) in [
        ("ld.lsb 8,1,0", "mov 9,8,0", 5, 0xffff_ffff_ffff_ffa0),
        ("ld.lsb.u 8,1,0", "mov 9,8,0", 5, 0xa0),
        ("ld.lsh 8,1,0", "mov 9,8,0", 5, 0xffff_ffff_ffff_a1a0),
        ("ld.lsh.u 8,1,0", "mov 9,8,0", 5, 0xa1a0),
        ("ld.lsw 8,1,0", "mov 9,8,0", 5, 0xffff_ffff_a3a2_a1a0),
        ("ld.lsw.u 8,1,0", "mov 9,8,0", 5, 0xa3a2_a1a0),
        ("ld.lsd 8,1,0", "mov 9,8,0", 5, 0xa7a6_a5a4_a3a2_a1a0),
        ("ld.s 8,1,0", "mov 9,8,0", 5, 0xa7a6_a5a4_a3a2_a1a0),
        ("ld.a 8,1,0", "mov 9,8,0", 5, 0xa7a6_a5a4_a3a2_a1a0),
        ("ld.sa 8,1,0", "mov 9,8,0", 5, 0xa7a6_a5a4_a3a2_a1a0),
        ("ld.c 8,1,0", "mov 9,8,0", 5, 0xa7a6_a5a4_a3a2_a1a0),
        ("vld 3,1,0", "vext 9,3,0 [1]", 5, 0xa3a2_a1a0),
        ("vgather 3,1,0", "vext 9,3,0 [17]", 7, 0xa3a2_a1a0),
    ] {
        let program = |delay| {
            format!(
                "{{movi 1,0,32 [0]}}\n{{{producer}}}\n{{nop.n 0,0,{delay}}}\n{{{consumer}}}\n{{halt 0,0,0}}"
            )
        };
        let early = fixture::state_model_image(&program(due - 4), 0, false, 5);
        let error = verify_v1(
            &AnalysisInputs::new(&early, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap_err();
        assert!(
            error.obligation.contains("readiness"),
            "{producer}: {error}"
        );
        let run = differential::run(
            approved(&program(due - 3), 0),
            vec![MemoryBytes {
                space: AddressSpace::Local(0),
                base: 0,
                bytes: bytes.clone(),
            }],
            vec![],
            12,
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        assert_eq!(issue_cycles(&run.trace), [1, 2, 3, due, due + 1]);
        assert_eq!(
            run.snapshot.contexts[0].bank.registers.scalar[9], expected,
            "{producer}"
        );
    }
}

#[test]
fn branch_predicate_and_loop_ports_publish_before_issue_at_capacity() {
    use strata64::v1::Bank;
    use strata64::v1::{
        assembly::assemble,
        deployment::{Deployment, ProofInputs},
        image::InspectedImage,
        image_writer::{ImageSegment, ImageSpec, SegmentContents},
        metadata::{Json, parse_json},
    };
    let source = "{movi 1,0,1; movi 2,0,2}\n{bset 1,1,0; bset 2,2,0; bprep 3,@target}\n{bget 8,1,0; bget 9,2,0}\n{loop.set 0,1,2}\ntarget:\n{lc.get 10,0,0; mov.sr 11,3,0; br.cloop @target}\n{halt 0,0,0}";
    let trace = agree(source, 0, &[1, 2, 3, 4, 5, 6, 7]);
    let writes_at = |cycle| {
        trace
            .iter()
            .filter_map(move |record| {
                if record.cycle != cycle {
                    return None;
                }
                match &record.event {
                    TraceKind::Writeback(w) => {
                        Some((w.destination.bank, w.destination.index, w.value[0]))
                    }
                    _ => None,
                }
            })
            .collect::<Vec<_>>()
    };
    let branches = writes_at(3);
    assert_eq!(branches.len(), 3);
    // Two movi, two bset, the two-syllable bprep, two bget and loop.set.
    let pc = 9;
    assert_eq!(
        branches,
        [
            (Bank::Branch, 1, 1),
            (Bank::Branch, 2, 2),
            (Bank::Branch, 3, pc)
        ]
    );
    assert_eq!(writes_at(4), [(Bank::Scalar, 8, 1), (Bank::Scalar, 9, 2)]);
    let mut loop_writes = vec![(Bank::Lc, 0, 1), (Bank::Ec, 0, 2), (Bank::Rrb, 0, 0)];
    loop_writes.extend((8..16).map(|p| (Bank::Predicate, p, u64::from(p == 8))));
    let mut observed = writes_at(5);
    loop_writes.sort_unstable();
    observed.sort_unstable();
    assert_eq!(observed, loop_writes);
    assert_eq!(
        writes_at(6),
        [
            (Bank::Scalar, 10, 1),
            (Bank::Scalar, 11, 2),
            (Bank::Lc, 0, 0)
        ]
    );
    assert_eq!(writes_at(7), [(Bank::Scalar, 10, 0), (Bank::Scalar, 11, 2)]);

    // These two fields can be reduced in otherwise valid reference-shaped
    // profiles. The first excess reservation must fail during public verification.
    for (field, ports) in [("branch", 2), ("predicate_bits", 7)] {
        let Json::Object(mut config) =
            parse_json(include_bytes!("../isa/v1/reference-profile.json")).unwrap()
        else {
            unreachable!()
        };
        let Json::Object(limits) = config.get_mut("writeback_ports").unwrap() else {
            unreachable!()
        };
        limits.insert(field.into(), Json::Number(ports));
        let profile = MachineProfile::parse(&Json::Object(config).canonical()).unwrap();
        let deployment = Deployment::parse(
            br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[5,5,5,5]}"#,
            &profile,
        ).unwrap();
        let file = ImageSpec {
            entry: 0,
            core: None,
            segments: &[ImageSegment {
                id: 0,
                base: 0,
                supervisor: false,
                contents: SegmentContents::Code(assemble(source, profile.bundle_limits()).unwrap()),
            }],
            handlers: &[],
            overlays: &[],
            deployment: &deployment,
            proofs: &ProofInputs::parse(b"[]", &profile).unwrap(),
        }
        .emit(&profile)
        .unwrap();
        let image = InspectedImage::parse(&file, &profile).unwrap();
        let error = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap_err();
        assert!(error.obligation.contains("writeback"), "{field}: {error}");
    }
}
