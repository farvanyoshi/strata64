#[path = "support/v1_image.rs"]
mod fixture;

use strata64::v1::{
    assembly::assemble,
    deployment::Deployment,
    diagnostic::{Cause, HostStop},
    execution::{ExecutionStop, Snapshot, TraceKind, TraceRecord},
    functional::Functional,
    image::InspectedImage,
    image_writer::{ImageSegment, ImageSpec, SegmentContents},
    install::{InstalledDeployment, Installer},
    metadata::{Json, parse_json},
    profile::MachineProfile,
    verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
};

fn approved(source: &str, mode: u64, data: &[u8]) -> VerifiedDeployment {
    let p = MachineProfile::reference();
    let template = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let Json::Object(mut fields) = parse_json(template.deployment().bytes()).unwrap() else {
        panic!()
    };
    fields.insert("mode".into(), Json::Number(mode));
    let d = Deployment::parse(&Json::Object(fields).canonical(), &p).unwrap();
    let mut segments = vec![ImageSegment {
        id: 0,
        base: 0,
        supervisor: false,
        contents: SegmentContents::Code(assemble(source, p.bundle_limits()).unwrap()),
    }];
    if !data.is_empty() {
        segments.push(ImageSegment {
            id: 1,
            base: 0,
            supervisor: false,
            contents: SegmentContents::Data {
                initialized: data.to_vec(),
                memory_size: data.len(),
                writable: true,
            },
        });
    }
    let bytes = ImageSpec {
        entry: 0,
        core: None,
        segments: &segments,
        handlers: &[],
        overlays: &[],
        deployment: &d,
        proofs: template.proof_inputs(),
    }
    .emit(&p)
    .unwrap();
    let image = InspectedImage::parse(&bytes, &p).unwrap();
    verify_v1(
        &AnalysisInputs::new(&image, &p).unwrap(),
        &Default::default(),
    )
    .unwrap()
}

fn installed(source: &str, mode: u64, data: &[u8]) -> (Installer<Functional>, InstalledDeployment) {
    let mut installer = Installer::new(Functional::default()).unwrap();
    let image = installer.activate(approved(source, mode, data)).unwrap();
    (installer, image)
}

fn execute(source: &str, mode: u64, data: &[u8]) -> (ExecutionStop, Snapshot, Vec<TraceRecord>) {
    let (mut installer, image) = installed(source, mode, data);
    let mut trace = Vec::new();
    let stop = installer
        .backend_mut()
        .run(&image, 500, |event| trace.push(event.clone()))
        .unwrap();
    (stop, installer.backend().snapshot(&image).unwrap(), trace)
}

fn issue_cycles(trace: &[TraceRecord]) -> Vec<u128> {
    trace
        .iter()
        .filter_map(|r| matches!(r.event, TraceKind::Issue { .. }).then_some(r.cycle))
        .collect()
}

#[test]
fn installed_scalar_reads_old_bundle_values_and_publishes_at_leq_boundary() {
    let source = "{movi 8,0,7; movi 9,0,13}\n{mov 8,9,0; mov 9,8,0}\n{mul 10,8,9}\n{nop.n 0,0,2}\n{add 11,10,8}\n{halt 0,0,0}";
    let (stop, state, trace) = execute(source, 0, &[]);
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&trace), [1, 2, 3, 4, 6, 7]);
    let regs = &state.contexts[0].bank.registers.scalar;
    assert_eq!(&regs[8..12], &[13, 7, 91, 104]);
    assert!(trace.iter().any(|r| r.cycle == 6
        && matches!(&r.event, TraceKind::Writeback(w) if w.destination.index == 10)));
    let (stop, state, trace) = execute(source, 2, &[]);
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&trace), [4, 8, 12, 16, 20, 24]);
    assert_eq!(
        &state.contexts[0].bank.registers.scalar[8..12],
        &[13, 7, 91, 104]
    );
}

#[test]
fn rotating_writeback_uses_issue_mapping_and_loop_buffer_keeps_exact_timing() {
    let src = "{movi 8,0,2}\n{loop.set 0,8,2}\nbody:\n{mul 32,8,8; br.ctop @body}\n{nop.n 0,0,2}\n{mov 9,35,0}\n{halt 0,0,0}";
    let (stop, state, trace) = execute(src, 0, &[]);
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&trace), [1, 2, 3, 4, 5, 6, 7, 9, 10]);
    let bank = &state.contexts[0].bank;
    assert_eq!(
        (bank.registers.rrb, bank.registers.lc, bank.registers.ec),
        (61, 0, 1)
    );
    for n in [32, 63, 62, 61] {
        assert_eq!(bank.registers.scalar[n], 4);
    }
    assert_eq!(bank.registers.scalar[9], 4);
    assert_eq!(state.cores[0].fetch_counts[2], 2);
    // Old p8 migrates to p11. The epilogue injects false at new p8.
    assert!(bank.registers.predicate[8]);
    assert!(!bank.registers.predicate[13]);
}

#[test]
fn preparation_handoff_survives_same_bundle_invalidation_and_cold_has_bubbles() {
    let ready = "{bprep 3,@done}\n{nop.n 0,0,3}\n{bset 3,0,0; br.reg 3,0,0}\n{halt 0,0,0}\ndone:\n{movi 8,0,9}\n{halt 0,0,0}";
    let (stop, state, trace) = execute(ready, 0, &[]);
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&trace), [1, 2, 5, 6, 7]);
    assert_eq!(state.contexts[0].bank.registers.scalar[8], 9);
    assert_eq!(state.contexts[0].bank.registers.branch[3], 0);
    assert!(state.contexts[0].bank.preparations.is_empty());
    assert_eq!(state.cores[0].fetch_counts[1], 1);

    let cold = ready.replace("0,0,3}", "0,0,2}");
    let (stop, _, trace) = execute(&cold, 0, &[]);
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&trace), [1, 2, 4, 7, 8]);
}

#[test]
fn faults_cancel_post_and_prepare_while_draining_an_older_physical_write() {
    let src = "{movi 1,0,1}\n{movi 8,0,7}\n{mul 32,8,8}\n{ld.lsd 9,1,1; bprep 3,@done}\n{nop.n 0,0,4}\ndone:\n{halt 0,0,0}";
    let (stop, state, trace) = execute(src, 0, &[]);
    let ExecutionStop::Architectural(f) = stop else {
        panic!("{stop:?}")
    };
    assert_eq!(
        (
            f.cause,
            f.bad_address,
            f.pc,
            f.detected_cycle,
            f.ready_cycle
        ),
        (Cause::Data, Some(1), 3, 4, 6)
    );
    assert_eq!(issue_cycles(&trace), [1, 2, 3]);
    let c = &state.contexts[0];
    assert_eq!(c.pc, 3);
    assert_eq!(c.bank.registers.scalar[32], 49);
    assert_eq!(c.bank.registers.scalar[1], 1);
    assert_eq!(c.bank.registers.branch[3], 0);
    assert!(c.bank.pending.is_empty());
    assert_eq!(state.cores[0].fetch_counts[1], 0);
}

#[test]
fn spec_load_poison_overrides_reduction_and_varint_errors() {
    let src = "{movi 1,0,1}\n{ld.s 8,1,0}\n{nop.n 0,0,2}\n{cmp.eq 2,0,0}\n{cmp.eq 2,0,0 [3]; cmp.ne 2,8,0 [3]; varint.d 9,8,8}\n{nop.n 0,0,1}\n{halt 0,0,0}";
    let (stop, state, _) = execute(src, 0, &[]);
    assert_eq!(stop, ExecutionStop::Halted);
    let r = &state.contexts[0].bank.registers;
    assert!(!r.predicate[2] && !r.predicate[3]);
    assert!(r.scalar_poison[8] && r.scalar_poison[9]);
    assert_eq!(r.scalar[9], 0);
}

#[test]
fn verified_return_bitmap_fault_and_stale_epoch_are_distinct_from_host_budget() {
    let src = "{br.call @callee}\n{halt 0,0,0}\ncallee:\n{bset 0,0,0}\n{br.ret 0,0,0}";
    let (stop, _, trace) = execute(src, 0, &[]);
    let ExecutionStop::Architectural(f) = stop else {
        panic!("{stop:?}")
    };
    assert_eq!(f.cause, Cause::Fetch);
    assert_eq!(f.bad_address, Some(0));
    assert_eq!(issue_cycles(&trace), [1, 4]);

    let (mut installer, first) = installed("{halt 0,0,0}", 0, &[]);
    assert_eq!(
        installer.backend_mut().run(&first, 1, |_| {}).unwrap(),
        ExecutionStop::Host(HostStop::CycleBudget)
    );
    assert_eq!(
        installer.backend_mut().run(&first, 2, |_| {}).unwrap(),
        ExecutionStop::Halted
    );
    let second = installer
        .activate(approved("{halt 0,0,0}", 0, &[]))
        .unwrap();
    assert!(installer.backend_mut().step(&first).is_err());
    assert_eq!(
        installer.backend().snapshot(&second).unwrap().cores[0].cycle,
        0
    );
}

#[test]
fn store_forwarding_alias_reload_and_fixed_commit_publish_the_expected_bytes() {
    let src = "{movi 8,0,17; movi 2,0,16}\n{st.s 8,0,0}\n{ld.c 9,0,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,0,2}\n{(p3) br @abort}\n{chk.a 9,@abort}\n{scommit 0,0,0}\n{nop.n 0,0,15}\n{ld.lsd 10,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}\nabort:\n{sabort 0,0,0}\n{halt 0,0,0}";
    let (stop, state, trace) = execute(src, 0, &[]);
    assert_eq!(stop, ExecutionStop::Halted);
    let bank = &state.contexts[0].bank;
    assert_eq!(&bank.registers.scalar[9..11], &[17, 17]);
    assert_eq!(state.memory[0].bytes[..8], 17u64.to_le_bytes());
    assert!(bank.act.iter().all(|a| !a.valid));
    let commit = issue_cycles(&trace)[7];
    let publications: Vec<_> = trace
        .iter()
        .filter(|r| matches!(&r.event, TraceKind::Publication(_)))
        .map(|r| r.cycle)
        .collect();
    assert_eq!(publications, [commit + 16]);
}

#[test]
fn vector_and_crypto_results_match_literal_byte_and_lane_oracles() {
    let data: Vec<_> = (0..64).collect();
    let src = "{movi 1,0,0 [0]; movi 2,0,32 [0]}\n{vld 1,1,0; vld 2,2,0}\n{nop.n 0,0,2}\n{vadd 3,1,2 [9]; aesenclast 4,0,0}\n{vext 8,3,0 [505]; vperm 5,1,2}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    let (stop, state, _) = execute(src, 0, &data);
    assert_eq!(stop, ExecutionStop::Halted);
    let regs = &state.contexts[0].bank.registers;
    let expect: Vec<u8> = (0..32).map(|n| 32 + 2 * n).collect();
    assert_eq!(
        regs.vector[3]
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect::<Vec<_>>(),
        expect
    );
    assert_eq!(regs.scalar[8], 94);
    assert_eq!(regs.vector[4], [0x6363_6363_6363_6363; 4]);
    assert_eq!(regs.vector[5], [0; 4]);
}

#[test]
fn encoded_floating_and_approximation_instructions_use_architectural_rounding() {
    let inputs = [0x3f80_0000u64, 0x3380_0000, 0x3f00_0000];
    let data: Vec<_> = inputs.into_iter().flat_map(u64::to_le_bytes).collect();
    let source = "{movi 1,0,8; movi 2,0,16}\n{ld.lsd 8,0,0; ld.lsd 9,1,0}\n{ld.lsd 10,2,0}\n{nop.n 0,0,2}\n{fadd 11,8,9 [1]; vbcast 1,10,0 [1]}\n{vexp2 2,1,0 [1]; vrcp 3,1,0 [1]}\n{nop.n 0,0,5}\n{vext 12,2,0 [1]; vext 13,3,0 [1]}\n{halt 0,0,0}";
    let (stop, state, _) = execute(source, 0, &data);
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(
        &state.contexts[0].bank.registers.scalar[11..14],
        &[0x3f80_0000, 0x3fb5_0800, 0x4000_0000]
    );
}

fn response(
    cycle: u128,
    tag: u8,
    sequence: u128,
    error: bool,
) -> strata64::v1::execution::ExternalEvent {
    use strata64::v1::{
        deployment::ContextId,
        diagnostic::{TagIdentity, TagKind},
        execution::{EventKind, ExternalEvent, RequestKey, RequestOutcome},
    };
    ExternalEvent {
        cycle,
        kind: EventKind::Response {
            request: RequestKey {
                context: ContextId { core: 0, thread: 0 },
                tag: TagIdentity {
                    bank: TagKind::Async,
                    index: tag,
                    generation: 1,
                },
                sequence,
            },
            outcome: if error {
                RequestOutcome::Error { confirmed: 0 }
            } else {
                RequestOutcome::Success(vec![])
            },
        },
    }
}

#[test]
fn functional_replay_applies_atomic_events_and_restores_waits_and_fabric() {
    use strata64::v1::execution::{AddressSpace, ExecutionBinding, MemoryBytes, Replay, Scenario};
    let src = "{movi 8,0,3}\n{amo.add 0,0,8}\n{fence 0,0,0}\n{ldg.wait 9,0,0}\n{ldg.async 1,0,0}\n{ldg.wait 10,1,0}\n{halt 0,0,0}";
    let (mut loader, image) = installed(src, 0, &[]);
    let scenario = Scenario {
        binding: ExecutionBinding::installed(&image),
        initial_memory: vec![MemoryBytes {
            space: AddressSpace::Dram,
            base: 0,
            bytes: 7u64.to_le_bytes().to_vec(),
        }],
        events: vec![response(5, 0, 1, false), response(8, 1, 2, false)],
    };
    let mut replay = Replay::new(&scenario, &image).unwrap();
    replay.start(loader.backend_mut()).unwrap();
    for _ in 0..5 {
        assert!(
            loader
                .backend_mut()
                .replay_step(&image, &mut replay)
                .unwrap()
                .stop
                .is_none()
        );
    }
    let checkpoint = replay.checkpoint(loader.backend()).unwrap();
    assert_eq!(
        checkpoint.snapshot().contexts[0]
            .wait
            .as_ref()
            .unwrap()
            .start,
        3
    );
    assert_eq!(checkpoint.snapshot().contexts[0].bank.requests.len(), 1);
    let finish = |loader: &mut Installer<Functional>,
                  image: &InstalledDeployment,
                  replay: &mut Replay<'_>| {
        let mut trace = Vec::new();
        let mut halted = false;
        for _ in 0..64 {
            let boundary = loader.backend_mut().replay_step(image, replay).unwrap();
            trace.extend(boundary.trace);
            if let Some(stop) = boundary.stop {
                assert_eq!(stop, ExecutionStop::Halted);
                halted = true;
                break;
            }
        }
        assert!(halted);
        replay.finish().unwrap();
        (loader.backend().snapshot(image).unwrap(), trace)
    };
    let first = finish(&mut loader, &image, &mut replay);
    let regs = &first.0.contexts[0].bank.registers.scalar;
    assert_eq!(&regs[9..11], &[7, 10]);
    assert!(first.0.contexts[0].bank.requests.is_empty());
    let (mut isolated, same) = installed(src, 0, &[]);
    let mut replay = Replay::new(&scenario, &same).unwrap();
    replay
        .restore_isolated(isolated.backend_mut(), &checkpoint)
        .unwrap();
    assert_eq!(finish(&mut isolated, &same, &mut replay), first);
}

#[test]
fn timed_wait_hides_early_response_and_accepts_exact_deadline() {
    use strata64::v1::execution::{ExecutionBinding, Replay, Scenario};
    let src = "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{mov.sr 9,0,0}\n{halt 0,0,0}";
    for (events, cause) in [
        (vec![response(2, 0, 1, false)], None),
        (vec![response(7, 0, 1, false)], None),
        (vec![], Some(Cause::Deadline)),
        (vec![response(3, 0, 1, true)], Some(Cause::External)),
    ] {
        let (mut loader, image) = installed(src, 1, &[]);
        let scenario = Scenario {
            binding: ExecutionBinding::installed(&image),
            initial_memory: vec![],
            events,
        };
        let mut replay = Replay::new(&scenario, &image).unwrap();
        replay.start(loader.backend_mut()).unwrap();
        let mut stop = None;
        for _ in 0..12 {
            let boundary = loader
                .backend_mut()
                .replay_step(&image, &mut replay)
                .unwrap();
            if let Some(done) = boundary.stop {
                stop = Some(done);
                break;
            }
        }
        let state = loader.backend().snapshot(&image).unwrap();
        let c = &state.contexts[0];
        if let Some(cause) = cause {
            let Some(ExecutionStop::Architectural(f)) = stop else {
                panic!("{stop:?}")
            };
            assert_eq!((f.cause, f.detected_cycle, f.ready_cycle), (cause, 7, 7));
            assert_eq!(c.bank.requests.len(), 1);
            assert!(c.wait.is_some());
            assert_eq!(c.issue_count, 1);
        } else {
            assert_eq!(stop, Some(ExecutionStop::Halted));
            assert_eq!(c.bank.registers.scalar[9], 7);
            assert_eq!(c.issue_count, 4);
        }
        replay.finish().unwrap();
    }
}

#[test]
fn switch_owner_can_issue_while_another_contexts_wait_publishes() {
    use strata64::v1::execution::{ExecutionBinding, Replay, Scenario};
    let source = "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{movi 10,0,1}\n{halt 0,0,0}\n{movi 9,0,9}\n{nop.n 0,0,1}\n{halt 0,0,0}";
    let p = MachineProfile::reference();
    let words = assemble(source, p.bundle_limits()).unwrap();
    let meta = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let mut manifest = parse_json(meta.deployment().bytes()).unwrap();
    let Json::Object(fields) = &mut manifest else {
        panic!()
    };
    let Json::Array(entries) = fields.get_mut("contexts").unwrap() else {
        panic!()
    };
    entries.push(fixture::o(vec![
        ("core", fixture::n(0)),
        ("thread", fixture::n(1)),
        ("entry", fixture::n(4)),
    ]));
    let Json::Array(ranges) = fields.get_mut("ranges").unwrap() else {
        panic!()
    };
    for (kind, base, size) in [("stack", 65536, 32768), ("trap", 516096, 4096)] {
        ranges.push(fixture::o(vec![
            ("core", fixture::n(0)),
            ("thread", fixture::n(1)),
            ("kind", fixture::s(kind)),
            ("base", fixture::n(base)),
            ("bytes", fixture::n(size)),
        ]));
    }
    let deployment = Deployment::parse(&manifest.canonical(), &p).unwrap();
    let segments = [ImageSegment {
        id: 0,
        base: 0,
        supervisor: false,
        contents: SegmentContents::Code(words),
    }];
    let file = ImageSpec {
        entry: 0,
        core: None,
        segments: &segments,
        handlers: &[],
        overlays: &[],
        deployment: &deployment,
        proofs: meta.proof_inputs(),
    }
    .emit(&p)
    .unwrap();
    let inspected = InspectedImage::parse(&file, &p).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&inspected, &p).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let mut loader = Installer::new(Functional::default()).unwrap();
    let image = loader.activate(approval).unwrap();
    let scenario = Scenario {
        binding: ExecutionBinding::installed(&image),
        initial_memory: vec![],
        events: vec![response(4, 0, 1, false)],
    };
    let mut replay = Replay::new(&scenario, &image).unwrap();
    replay.start(loader.backend_mut()).unwrap();
    let mut trace = Vec::new();
    let mut halted = false;
    for _ in 0..64 {
        let b = loader
            .backend_mut()
            .replay_step(&image, &mut replay)
            .unwrap();
        trace.extend(b.trace);
        if let Some(stop) = b.stop {
            assert_eq!(stop, ExecutionStop::Halted);
            halted = true;
            break;
        }
    }
    assert!(halted);
    let events: Vec<_> = trace.iter().filter(|e| e.cycle == 4).collect();
    assert!(
        events
            .iter()
            .any(|e| e.context.thread == 0 && matches!(e.event, TraceKind::WaitPublication { .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| e.context.thread == 1 && matches!(e.event, TraceKind::Issue { .. }))
    );
    assert_eq!(
        loader.backend().snapshot(&image).unwrap().contexts[0]
            .bank
            .registers
            .scalar[10],
        1
    );
}

#[test]
fn reduction_pair_wraps_at_the_rotating_predicate_bank_boundary() {
    let source =
        "{movi 8,0,1}\n{mov.rs 4,8,0}\n{cmp.eq 14,0,0 [3]; cmp.ne 14,0,0 [3]}\n{halt 0,0,0}";
    let (stop, state, _) = execute(source, 0, &[]);
    assert_eq!(stop, ExecutionStop::Halted);
    let p = state.contexts[0].bank.registers.predicate;
    assert!(p[8] && p[15] && !p[14]);
}

#[test]
fn unsupported_programs_leave_the_previous_installation_current() {
    let (mut loader, image) = installed("{halt 0,0,0}", 0, &[]);
    assert_eq!(
        loader.backend_mut().run(&image, 5, |_| {}).unwrap(),
        ExecutionStop::Halted
    );
    let unsupported = approved(
        "{dma.get 0,0,0 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
        0,
        &[],
    );
    assert!(
        loader
            .activate(unsupported)
            .unwrap_err()
            .contains("dma.get")
    );
    assert_eq!(loader.current().unwrap().identity(), image.identity());
    assert_eq!(
        loader.backend().snapshot(&image).unwrap().contexts[0].issue_count,
        1
    );
}

#[test]
fn earlier_commit_publishes_during_trap_drain() {
    let src = "{movi 8,0,19}\n{st.s 8,0,0}\n{scommit 0,0,0}\n{trap 0,0,0}";
    let (stop, state, trace) = execute(src, 0, &[]);
    let ExecutionStop::Architectural(f) = stop else {
        panic!("{stop:?}")
    };
    assert_eq!(
        (f.cause, f.detected_cycle, f.ready_cycle),
        (Cause::Trap, 4, 19)
    );
    assert_eq!(state.memory[0].bytes[..8], 19u64.to_le_bytes());
    assert!(state.contexts[0].bank.commit.is_none());
    assert!(
        trace
            .iter()
            .any(|t| t.cycle == 19 && matches!(t.event, TraceKind::Publication(_)))
    );
}
