#[path = "support/v1_differential.rs"]
mod differential;
#[path = "support/v1_image.rs"]
mod fixture;

use strata64::v1::{
    assembly::assemble,
    deployment::Deployment,
    diagnostic::{Cause, HostStop},
    execution::{ExecutionStop, Snapshot, TraceKind, TraceRecord},
    functional::Functional,
    image::{InspectedImage, Overlay},
    image_writer::{ImageSegment, ImageSpec, SegmentContents},
    install::{InstalledDeployment, Installer},
    metadata::{Json, parse_json},
    profile::MachineProfile,
    verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
};

fn approved(source: &str, mode: u64, data: &[u8]) -> VerifiedDeployment {
    approved_with_overlay(source, mode, data, None)
}

fn approved_with_overlay(
    source: &str,
    mode: u64,
    data: &[u8],
    staged: Option<u32>,
) -> VerifiedDeployment {
    let p = MachineProfile::reference();
    let template = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let Json::Object(mut fields) = parse_json(template.deployment().bytes()).unwrap() else {
        panic!()
    };
    fields.insert("mode".into(), Json::Number(mode));
    if staged.is_some() {
        let Json::Array(entries) = fields.get_mut("contexts").unwrap() else {
            panic!()
        };
        let Json::Object(context) = &mut entries[0] else {
            panic!()
        };
        context.insert("entry".into(), Json::Number(64));
    }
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
    let overlays: Vec<_> = staged
        .into_iter()
        .map(|word| {
            segments.push(ImageSegment {
                id: 2,
                base: 64,
                supervisor: false,
                contents: SegmentContents::Code(vec![word]),
            });
            Overlay {
                region_id: 2,
                global_source: 0,
                byte_count: 4,
                digest: strata64::v1::metadata::sha256(&word.to_le_bytes()),
                entry_targets: [64].into(),
            }
        })
        .collect();
    let bytes = ImageSpec {
        entry: if staged.is_some() { 64 } else { 0 },
        core: None,
        segments: &segments,
        handlers: &[],
        overlays: &overlays,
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
    let run = differential::run(
        approved(source, mode, data),
        vec![],
        vec![],
        500,
        |_, _, _| {},
    );
    (run.stop, run.snapshot, run.trace)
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
    let c = state.contexts[0].suspended.as_ref().unwrap();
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
            let saved = c.suspended.as_ref().unwrap();
            assert_eq!(saved.bank.requests.len(), 1);
            assert!(saved.wait.is_some());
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
    let (snapshot, trace) = compare_cycle_replay(approval, vec![response(4, 0, 1, false)], vec![]);
    let boundary: Vec<_> = trace.iter().filter(|record| record.cycle == 4).collect();
    let position = |thread, event: fn(&TraceKind) -> bool| {
        boundary
            .iter()
            .position(|r| r.context.thread == thread && event(&r.event))
            .unwrap()
    };
    let publication = position(0, |event| {
        matches!(event, TraceKind::WaitPublication { .. })
    });
    let wait_write = position(
        0,
        |event| matches!(event, TraceKind::Writeback(w) if w.destination.index == 8),
    );
    let issue = position(1, |event| matches!(event, TraceKind::Issue { .. }));
    assert!(publication < wait_write && wait_write < issue);
    assert_eq!(snapshot.contexts[0].bank.registers.scalar[10], 1);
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

fn event(
    cycle: u128,
    request: strata64::v1::execution::RequestKey,
    outcome: strata64::v1::execution::RequestOutcome,
) -> strata64::v1::execution::ExternalEvent {
    strata64::v1::execution::ExternalEvent {
        cycle,
        kind: strata64::v1::execution::EventKind::Response { request, outcome },
    }
}

fn request(
    core: u8,
    thread: u8,
    dma: bool,
    tag: u8,
    generation: u128,
    sequence: u128,
) -> strata64::v1::execution::RequestKey {
    use strata64::v1::{
        deployment::ContextId,
        diagnostic::{TagIdentity, TagKind},
        execution::RequestKey,
    };
    RequestKey {
        context: ContextId { core, thread },
        tag: TagIdentity {
            bank: if dma { TagKind::Dma } else { TagKind::Async },
            index: tag,
            generation,
        },
        sequence,
    }
}

fn dma_event(
    cycle: u128,
    tag: u8,
    generation: u128,
    sequence: u128,
) -> strata64::v1::execution::ExternalEvent {
    event(
        cycle,
        request(0, 0, true, tag, generation, sequence),
        strata64::v1::execution::RequestOutcome::Success(vec![]),
    )
}

fn chunk(
    mut event: strata64::v1::execution::ExternalEvent,
    confirmed: u64,
) -> strata64::v1::execution::ExternalEvent {
    use strata64::v1::execution::EventKind;
    let EventKind::Response { request, .. } = event.kind else {
        panic!()
    };
    event.kind = EventKind::Progress { request, confirmed };
    event
}

fn replayed(
    loader: &mut Installer<Functional>,
    image: &InstalledDeployment,
    events: Vec<strata64::v1::execution::ExternalEvent>,
    initial_memory: Vec<strata64::v1::execution::MemoryBytes>,
) -> (ExecutionStop, Snapshot, Vec<TraceRecord>) {
    use strata64::v1::execution::{ExecutionBinding, Replay, Scenario};
    let scenario = Scenario {
        binding: ExecutionBinding::installed(image),
        initial_memory,
        events,
    };
    let mut replay = Replay::new(&scenario, image).unwrap();
    replay.start(loader.backend_mut()).unwrap();
    let mut trace = Vec::new();
    for _ in 0..200 {
        let b = loader
            .backend_mut()
            .replay_step(image, &mut replay)
            .unwrap_or_else(|error| {
                panic!(
                    "replay at cycle {}: {error}",
                    loader.backend().snapshot(image).unwrap().cores[0].cycle
                )
            });
        trace.extend(b.trace);
        if let Some(stop) = b.stop {
            replay.finish().unwrap();
            return (stop, loader.backend().snapshot(image).unwrap(), trace);
        }
    }
    panic!("replay exceeded test cycle budget");
}

fn seed(
    space: strata64::v1::execution::AddressSpace,
    base: u64,
    bytes: Vec<u8>,
) -> strata64::v1::execution::MemoryBytes {
    strata64::v1::execution::MemoryBytes { space, base, bytes }
}

#[test]
fn dma_wait_consumes_after_fence_and_services_rounded_publication() {
    use strata64::v1::execution::AddressSpace::Dram;
    let source = "{movi 2,0,0 [1]}\n{dma.get 0,0,2 [0]}\n{fence 0,0,0}\n{dma.wait 0,0,0}\n{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    let (mut loader, image) = installed(source, 0, &[]);
    let (stop, state, trace) = replayed(
        &mut loader,
        &image,
        vec![dma_event(4, 0, 1, 1)],
        vec![seed(Dram, 0, (0..64).collect())],
    );
    assert_eq!(stop, ExecutionStop::Halted);
    let publications: Vec<_> = trace
        .iter()
        .filter(|t| matches!(&t.event,TraceKind::Publication(m) if m.bytes.len()==64))
        .collect();
    assert_eq!(publications.len(), 1);
    assert_eq!(publications[0].cycle, 6);
    assert_eq!(
        state.contexts[0].bank.registers.scalar[8],
        0x0706_0504_0302_0100
    );
    assert!(state.contexts[0].bank.requests.is_empty());

    let (stop, state, _) = execute(
        "{dma.get 0,0,0 [0]; dma.copy 0,0,0 [1]}\n{dma.wait 0,0,0}\n{dma.wait 1,0,0}\n{halt 0,0,0}",
        0,
        &[],
    );
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(&state.contexts[0].tag_generations[16..18], &[1, 1]);
}

#[test]
fn outbound_dma_prefix_survives_error_and_overlap_copy_uses_one_snapshot() {
    use strata64::v1::execution::{AddressSpace::Dram, RequestOutcome};
    let source = "{movi 2,0,0 [1]}\n{dma.put 0,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let bytes: Vec<u8> = (0..64).map(|n| n + 1).collect();
    let (mut loader, image) = installed(source, 0, &bytes);
    let (stop, state, _) = replayed(
        &mut loader,
        &image,
        vec![
            chunk(dma_event(3, 0, 1, 1), 32),
            event(
                4,
                request(0, 0, true, 0, 1, 1),
                RequestOutcome::Error { confirmed: 32 },
            ),
        ],
        vec![],
    );
    let ExecutionStop::Architectural(f) = stop else {
        panic!("{stop:?}")
    };
    assert_eq!(f.cause, Cause::External);
    assert_eq!(f.external.unwrap().completed, 32);
    assert!(f.external.unwrap().irreversible);
    assert_eq!(
        state.contexts[0].suspended.as_ref().unwrap().bank.requests[0].leases[0].bytes,
        64
    );
    let dram = state.memory.iter().find(|m| m.space == Dram).unwrap();
    assert_eq!(&dram.bytes[..32], &bytes[..32]);
    assert_eq!(dram.bytes[32..64], [0; 32]);

    let source =
        "{movi 1,0,8; movi 2,0,0 [1]}\n{dma.copy 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let (mut loader, image) = installed(source, 0, &[]);
    let (stop, state, _) = replayed(
        &mut loader,
        &image,
        vec![chunk(dma_event(3, 0, 1, 1), 32), dma_event(4, 0, 1, 1)],
        vec![seed(Dram, 0, bytes.clone())],
    );
    assert_eq!(stop, ExecutionStop::Halted);
    let dram = state.memory.iter().find(|m| m.space == Dram).unwrap();
    assert_eq!(&dram.bytes[8..72], &bytes);
}

#[test]
fn strided_dma_and_list_dma_use_captured_geometry_and_slot_order() {
    use strata64::v1::execution::AddressSpace::Dram;
    let source = "{movi 1,0,16; movi 2,0,2}\n{movi 3,0,8; movi 4,0,56}\n{dma.get2d 0,1,2 [2072]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let (mut loader, image) = installed(source, 0, &[]);
    let (stop, state, _) = replayed(
        &mut loader,
        &image,
        vec![dma_event(5, 0, 1, 1)],
        vec![seed(Dram, 0, (0..24).collect())],
    );
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(
        &state.memory[0].bytes[..16],
        &(16..24).chain(8..16).collect::<Vec<_>>()
    );
    // Two list words are established by code, then kept under a read lease.
    let source = "{movi 1,0,0 [2]; movi 2,0,8}\n{movi 3,0,2}\n{st.lsd 2,1,0; st.lsd 0,1,0 [0,8]}\n{dma.gather 0,1,3 [16]}\n{dma.wait 0,0,0}\n{dma.scatter 0,1,3 [17]}\n{dma.wait 1,0,0}\n{halt 0,0,0}";
    let (mut loader, image) = installed(source, 0, &[]);
    let (stop, state, _) = replayed(
        &mut loader,
        &image,
        vec![
            dma_event(6, 0, 1, 1),
            chunk(dma_event(8, 1, 1, 2), 8),
            dma_event(9, 1, 1, 2),
        ],
        vec![seed(Dram, 0, (0..16).collect())],
    );
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(
        &state.memory[0].bytes[..16],
        &(8..16).chain(0..8).collect::<Vec<_>>()
    );
    let dram = state.memory.iter().find(|m| m.space == Dram).unwrap();
    assert_eq!(&dram.bytes[..16], &(0..16).collect::<Vec<_>>());
}

#[test]
fn mailbox_fifo_ack_and_receive_are_distinct_publications() {
    let source = "{movi 8,0,19}\n{mbox.send 0,0,8}\n{movi 8,0,20}\n{mbox.send 1,0,8}\n{ldg.wait 9,0,0}\n{mbox.recv 10,0,0}\n{ldg.wait 11,1,0}\n{mbox.recv 12,0,0}\n{halt 0,0,0}";
    let (mut loader, image) = installed(source, 0, &[]);
    let (stop, state, _) = replayed(
        &mut loader,
        &image,
        vec![response(4, 0, 1, false), response(6, 1, 2, false)],
        vec![],
    );
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(
        &state.contexts[0].bank.registers.scalar[9..13],
        &[0, 19, 0, 20]
    );
    assert!(state.mailboxes.is_empty());
}

fn with_ranges(
    source: &str,
    mode: u64,
    entries: &[(u8, u8, usize)],
    ranges: &[(u8, u8, &str, u64, u64)],
    proposals: &[strata64::v1::verify::inputs::ControlProposal],
) -> (Installer<Functional>, InstalledDeployment) {
    let approval = approve_with_ranges(source, mode, entries, ranges, proposals);
    let mut loader = Installer::new(Functional::default()).unwrap();
    let installed = loader.activate(approval).unwrap();
    (loader, installed)
}

fn approve_with_ranges(
    source: &str,
    mode: u64,
    entries: &[(u8, u8, usize)],
    ranges: &[(u8, u8, &str, u64, u64)],
    proposals: &[strata64::v1::verify::inputs::ControlProposal],
) -> VerifiedDeployment {
    let p = MachineProfile::reference();
    let contexts = entries
        .iter()
        .map(|&(core, thread, pc)| {
            fixture::o(vec![
                ("core", fixture::n(core.into())),
                ("thread", fixture::n(thread.into())),
                ("entry", fixture::n(pc as u64)),
            ])
        })
        .collect();
    let ranges = ranges
        .iter()
        .map(|&(core, thread, kind, base, bytes)| {
            fixture::o(vec![
                ("core", fixture::n(core.into())),
                ("thread", fixture::n(thread.into())),
                ("kind", fixture::s(kind)),
                ("base", fixture::n(base)),
                ("bytes", fixture::n(bytes)),
            ])
        })
        .collect();
    let d = fixture::o(vec![
        ("contexts", fixture::a(contexts)),
        ("mode", fixture::n(mode)),
        ("ranges", fixture::a(ranges)),
        ("wait_budgets", fixture::a(vec![fixture::n(5); 4])),
    ])
    .canonical();
    let words = assemble(source, p.bundle_limits()).unwrap();
    let file = fixture::analysis_image(&words, b"[]", Some(&d), &p);
    let image = InspectedImage::parse(&file, &p).unwrap();
    let mut inputs = AnalysisInputs::new(&image, &p).unwrap();
    if !proposals.is_empty() {
        inputs = inputs.with_control_proposals(proposals).unwrap();
    }
    verify_v1(&inputs, &Default::default()).unwrap()
}

fn compare_cycle_replay(
    approval: VerifiedDeployment,
    events: Vec<strata64::v1::execution::ExternalEvent>,
    initial: Vec<strata64::v1::execution::MemoryBytes>,
) -> (Snapshot, Vec<TraceRecord>) {
    let run = differential::run(approval, initial, events, 200, |_, _, _| {});
    assert_eq!(run.stop, ExecutionStop::Halted);
    (run.snapshot, run.trace)
}

const CACHE_RANGES: [(u8, u8, &str, u64, u64); 4] = [
    (0, 0, "stack", 32768, 32768),
    (0, 0, "arena", 0, 4096),
    (0, 0, "cache", 4096, 256),
    (0, 0, "trap", 520192, 4096),
];

#[test]
fn cache_fill_miss_store_and_dirty_flush_obey_exact_visibility() {
    use strata64::v1::execution::AddressSpace::Dram;
    let source = "{movi 1,0,0 [64]; movi 2,0,6 [32]}\n{sc.cfg 0,1,2}\n{movi 8,0,19}\n{sc.ldd 8,0,1}\n{nop.n 0,0,3}\n{mov 9,8,0}\n{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n{sc.pin 0,0,0}\n{sc.ldd 10,0,2}\n{nop.n 0,0,3}\n{sc.std 9,0,3}\n{nop.n 0,0,3}\n{sc.unpin 0,0,0}\n{sc.flush 0,0,0 [1]}\n{dma.wait 1,0,0}\n{sc.inv 0,0,0}\n{halt 0,0,0}";
    let approval = approve_with_ranges(source, 0, &[(0, 0, 0)], &CACHE_RANGES, &[]);
    let data: Vec<_> = (0..64).collect();
    let (state, trace) = compare_cycle_replay(
        approval,
        vec![
            dma_event(10, 0, 1, 1),
            chunk(dma_event(24, 1, 1, 2), 32),
            dma_event(25, 1, 1, 2),
        ],
        vec![seed(Dram, 0, data.clone())],
    );
    let bank = &state.contexts[0].bank;
    assert_eq!(bank.registers.scalar[9], 19);
    assert_eq!(bank.registers.scalar[10], 0x0706_0504_0302_0100);
    assert!(
        bank.registers.predicate[1] && !bank.registers.predicate[2] && !bank.registers.predicate[3]
    );
    assert!(bank.cache_lines.is_empty());
    let expected = [19u64.to_le_bytes().as_slice(), &data[8..]].concat();
    let dram = state.memory.iter().find(|m| m.space == Dram).unwrap();
    assert_eq!(&dram.bytes[..64], &expected);
    assert!(trace.iter().any(
        |r| matches!(&r.event,TraceKind::Publication(m) if m.base==4096 && m.bytes.len()==64)
    ));
}

#[test]
fn dirty_victim_failure_keeps_old_cache_tag_and_preserves_partial_writeback() {
    use strata64::v1::execution::{AddressSpace::Dram, RequestOutcome};
    let source = "{movi 1,0,0 [64]; movi 2,0,6 [32]}\n{sc.cfg 0,1,2}\n{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n{movi 8,0,21; movi 9,0,0 [1]}\n{sc.std 8,0,1}\n{nop.n 0,0,3}\n{sc.fill 0,9,0 [1]}\n{dma.wait 1,0,0}\n{halt 0,0,0}";
    let approval = approve_with_ranges(source, 0, &[(0, 0, 0)], &CACHE_RANGES, &[]);
    for progress in [32, 64] {
        let mut events = vec![dma_event(4, 0, 1, 1), chunk(dma_event(12, 1, 1, 2), 32)];
        if progress == 64 {
            events.push(chunk(dma_event(13, 1, 1, 2), 64));
        }
        events.push(event(
            14,
            request(0, 0, true, 1, 1, 2),
            RequestOutcome::Error {
                confirmed: progress,
            },
        ));
        let run = differential::run_with_checkpoints(
            approval.clone(),
            vec![seed(Dram, 0, (0..128).collect())],
            events,
            30,
            &[11, 12, 13],
            |_, _, _| {},
        );
        let (stop, state) = (run.stop, run.snapshot);
        let ExecutionStop::Architectural(f) = stop else {
            panic!("{stop:?}")
        };
        assert_eq!(f.external.unwrap().completed, progress);
        let bank = &state.contexts[0].suspended.as_ref().unwrap().bank;
        assert_eq!(bank.cache_lines.len(), 1);
        assert_eq!(bank.cache_lines[0].backing, 0);
        assert_eq!(bank.cache_lines[0].dirty, progress == 32);
        assert_eq!(state.memory[0].bytes[4096..4104], 21u64.to_le_bytes());
        assert_eq!(bank.requests.len(), 1);
    }
}

#[test]
fn cross_core_release_requires_the_consumed_producer_and_fifo_generation() {
    use strata64::v1::{
        deployment::ContextId,
        execution::{
            AddressSpace::{Dram, Local},
            RequestOutcome,
        },
        verify::inputs::{ControlIntent, ControlProposal},
    };
    let from = ContextId { core: 0, thread: 0 };
    let to = ContextId { core: 1, thread: 1 };
    let pointer = (2u64 << 60) | (1u64 << 46);
    let source = "{movi 2,0,16}\n{dma.get 0,0,2 [0]}\n{dma.wait 0,0,0}\n{movi 5,0,5; movi 6,0,0 [0x800100]}\n{shli 6,6,32 [0]}\n{mbox.send 0,5,6}\n{ldg.wait 9,0,0}\n{halt 0,0,0}\n{mbox.recv 8,0,0}\n{ldg.async 0,8,0}\n{ldg.wait 9,0,0}\n{movi 2,0,8; movi 10,0,32 [0]}\n{dma.copy 10,8,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let words = assemble(source, Default::default()).unwrap();
    let bundles = strata64::v1::decode(&words).unwrap();
    let proposals = [
        ControlProposal {
            context: from,
            at_pc: bundles[2].pc,
            intent: ControlIntent::BeginOwnership {
                base: 0,
                target: to,
                dma: true,
                tag: 0,
            },
        },
        ControlProposal {
            context: from,
            at_pc: bundles[5].pc,
            intent: ControlIntent::PublishOwnership { base: 0 },
        },
    ];
    let ranges = [
        (0, 0, "stack", 32768, 32768),
        (0, 0, "trap", 520192, 4096),
        (0, 0, "owned", 0, 16),
        (1, 1, "stack", 65536, 32768),
        (1, 1, "trap", 516096, 4096),
    ];
    for (mode, producer, send, load, copy) in [(0, 4, 8, 9, 12), (2, 10, 25, 26, 38)] {
        let approval = approve_with_ranges(
            source,
            mode,
            &[(0, 0, 0), (1, 1, bundles[8].pc)],
            &ranges,
            &proposals,
        );
        let run = differential::run_with_checkpoints(
            approval,
            vec![seed(Dram, 0, (0..16).collect())],
            vec![
                dma_event(producer, 0, 1, 1),
                response(send, 0, 2, false),
                event(
                    load,
                    request(1, 1, false, 0, 1, 1),
                    RequestOutcome::Success(vec![]),
                ),
                event(
                    copy,
                    request(1, 1, true, 0, 1, 2),
                    RequestOutcome::Success(vec![]),
                ),
            ],
            100,
            &[producer as u64, send as u64 - 1, copy as u64 - 1],
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let state = run.snapshot;
        let regs = &state.contexts[1].bank.registers.scalar;
        assert_eq!(regs[8], pointer);
        assert_eq!(regs[9], 0x0706_0504_0302_0100);
        assert_eq!(
            state
                .ownership
                .iter()
                .find(|o| o.location.space == Local(0) && o.location.base == 0)
                .unwrap()
                .holder,
            Some(to)
        );
        let dram = state.memory.iter().find(|m| m.space == Dram).unwrap();
        assert_eq!(&dram.bytes[32..40], &[0, 1, 2, 3, 4, 5, 6, 7]);
        assert!(state.mailboxes.is_empty());
    }
}

#[test]
fn staged_instruction_bytes_need_a_consumed_dma_and_new_installation() {
    use strata64::v1::{
        execution::AddressSpace::Dram,
        install::{InstallationBackend, StageId},
    };
    let source = "{movi 1,0,0 [4]; movi 2,0,4}\n{ifetch 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let word = assemble("{halt 0,0,0}", Default::default()).unwrap()[0];
    let (mut loader, image) = installed(source, 0, &[]);
    let stage = StageId {
        owner: request(0, 0, true, 0, 1, 1).context,
        tag: 0,
        generation: 1,
    };
    assert!(loader.backend().staged_code(stage).is_err());
    let (stop, _, _) = replayed(
        &mut loader,
        &image,
        vec![dma_event(4, 0, 1, 1)],
        vec![seed(Dram, 0, word.to_le_bytes().to_vec())],
    );
    assert_eq!(stop, ExecutionStop::Halted);
    let captured = loader.backend().staged_code(stage).unwrap();
    assert_eq!(captured.bytes.as_ref(), &word.to_le_bytes());
    assert_eq!(captured.destination, 256);
    assert!(!image.permissions()[0].bundle_starts.contains(&64));
    let candidate = approved_with_overlay(source, 0, &[], Some(word));
    let next = loader.activate_staged(candidate.clone(), &[stage]).unwrap();
    assert_eq!(next.identity().epoch, image.identity().epoch + 1);
    assert!(next.permissions()[0].bundle_starts.contains(&64));
    assert!(loader.backend().snapshot(&image).is_err());
    assert!(loader.backend().staged_code(stage).is_err());
    assert!(loader.activate_staged(candidate, &[stage]).is_err());
    let mut trace = Vec::new();
    let stop = loader
        .backend_mut()
        .run(&next, 20, |r| trace.push(r.clone()))
        .unwrap();
    assert_eq!(stop, ExecutionStop::Halted);
    assert!(
        trace
            .iter()
            .any(|r| matches!(r.event, TraceKind::Issue { pc: 64 }))
    );
}

#[test]
fn timed_dma_wait_accounts_for_publication_service_at_the_deadline() {
    use strata64::v1::execution::AddressSpace::{Dram, Local};
    let source = "{movi 2,0,0 [1]}\n{dma.get 0,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let bytes: Vec<u8> = (0..64).map(|n| n + 1).collect();
    let approval = approved(source, 1, &[]);
    for (response, success) in [(3, true), (7, true), (8, false)] {
        let run = differential::run_with_checkpoints(
            approval.clone(),
            vec![seed(Dram, 0, bytes.clone())],
            vec![dma_event(response, 0, 1, 1)],
            14,
            &[3, 7],
            |_, _, _| {},
        );
        let (stop, state, trace) = (run.stop, run.snapshot, run.trace);
        let local = state.memory.iter().find(|m| m.space == Local(0)).unwrap();
        if success {
            assert_eq!(stop, ExecutionStop::Halted);
            assert_eq!(&local.bytes[..64], bytes);
            assert!(trace.iter().any(|t| t.cycle == 8
                && matches!(&t.event, TraceKind::Publication(m) if m.space == Local(0))));
        } else {
            let ExecutionStop::Architectural(f) = stop else {
                panic!("{stop:?}")
            };
            assert_eq!((f.cause, f.detected_cycle), (Cause::Deadline, 8));
            assert_eq!(&local.bytes[..64], &[0; 64]);
            assert_eq!(
                state.contexts[0].suspended.as_ref().unwrap().bank.requests[0].leases[0].bytes,
                64
            );
        }
    }
}

#[test]
fn mailbox_delivery_can_survive_a_terminal_send_error() {
    use strata64::v1::execution::RequestOutcome;
    let source = "{movi 8,0,42 [0]}\n{mbox.send 0,0,8}\n{ldg.wait 9,0,0}\n{halt 0,0,0}";
    for confirmed in [0, 8] {
        let (mut loader, image) = installed(source, 0, &[]);
        let (stop, state, _) = replayed(
            &mut loader,
            &image,
            vec![event(
                3,
                request(0, 0, false, 0, 1, 1),
                RequestOutcome::Error { confirmed },
            )],
            vec![],
        );
        let ExecutionStop::Architectural(f) = stop else {
            panic!("{stop:?}")
        };
        assert_eq!(f.cause, Cause::External);
        let external = f.external.unwrap();
        assert_eq!(
            (external.completed, external.irreversible),
            (confirmed, confirmed == 8)
        );
        assert_eq!(state.mailboxes.len(), (confirmed / 8) as usize);
        if let Some(message) = state.mailboxes.first() {
            assert_eq!(message.value, 42);
            assert!(message.ownership_release.is_none());
        }
        assert_eq!(
            state.contexts[0]
                .suspended
                .as_ref()
                .unwrap()
                .bank
                .requests
                .len(),
            1
        );
    }
}

#[test]
fn rejected_dma_boundary_rolls_back_earlier_chunk_in_the_batch() {
    use strata64::v1::{
        execution::{ExecutionBackend, ExecutionBinding, RequestOutcome},
        install::InstallationBackend,
    };
    let source = "{movi 2,0,0 [1]}\n{dma.put 0,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let (mut loader, image) = installed(source, 0, &[42; 64]);
    let binding = ExecutionBinding::installed(&image);
    let revision = loader.backend().installation_boundary().revision;
    loader
        .backend_mut()
        .initialize_scenario(binding, revision, &[])
        .unwrap();
    for _ in 0..3 {
        loader.backend_mut().step(&image).unwrap();
    }
    let revision = loader.backend().installation_boundary().revision;
    let before = loader.backend().snapshot(&image).unwrap();
    let first = chunk(dma_event(3, 0, 1, 1), 32);
    let invalid = event(
        3,
        request(0, 0, true, 0, 1, 1),
        RequestOutcome::Error { confirmed: 33 },
    );
    assert!(
        loader
            .backend_mut()
            .apply_external(binding, revision, 3, &[first.clone(), invalid])
            .is_err()
    );
    assert_eq!(loader.backend().snapshot(&image).unwrap(), before);
    assert_eq!(loader.backend().installation_boundary().revision, revision);
    loader
        .backend_mut()
        .apply_external(binding, revision, 3, &[first])
        .unwrap();
    loader.backend_mut().step(&image).unwrap();
    let revision = loader.backend().installation_boundary().revision;
    loader
        .backend_mut()
        .apply_external(binding, revision, 4, &[dma_event(4, 0, 1, 1)])
        .unwrap();
    let stop = loader.backend_mut().run(&image, 20, |_| {}).unwrap();
    assert_eq!(stop, ExecutionStop::Halted);
}

#[test]
fn cache_replacement_distinguishes_lru_and_round_robin() {
    use strata64::v1::execution::AddressSpace::Dram;
    for (cfg, first) in [(2304, 128), (3328, 0)] {
        let source = format!(
            "{{movi 1,0,0 [64]; movi 2,0,6 [{}]}}\n{{sc.cfg 0,1,2}}\n{{movi 3,0,0 [1]; movi 4,0,0 [2]}}\n{{sc.fill 0,0,0 [0]}}\n{{dma.wait 0,0,0}}\n{{sc.fill 0,3,0 [0]}}\n{{dma.wait 0,0,0}}\n{{sc.ldd 8,0,1}}\n{{nop.n 0,0,3}}\n{{sc.fill 0,4,0 [0]}}\n{{dma.wait 0,0,0}}\n{{sc.fill 0,4,0 [0]}}\n{{dma.wait 0,0,0}}\n{{halt 0,0,0}}",
            cfg / 64
        );
        let (mut loader, image) = with_ranges(&source, 0, &[(0, 0, 0)], &CACHE_RANGES, &[]);
        let (stop, state, _) = replayed(
            &mut loader,
            &image,
            vec![
                dma_event(5, 0, 1, 1),
                dma_event(9, 0, 2, 2),
                dma_event(17, 0, 3, 3),
            ],
            vec![seed(Dram, 0, (0..192).collect())],
        );
        assert_eq!(stop, ExecutionStop::Halted);
        let c = &state.contexts[0];
        let lines = &c.bank.cache_lines;
        assert_eq!(lines[0].backing, first);
        assert_eq!(lines[1].backing, if first == 0 { 128 } else { 64 });
        assert_eq!(c.bank.registers.scalar[8], 0x0706_0504_0302_0100);
        assert_eq!(c.tag_generations[16], 4);
    }
}

fn approved_handler(user: &str, handler: &str, mode: u64) -> VerifiedDeployment {
    let template = fixture::state_model_image("{halt 0,0,0}", mode, false, 5);
    handler_with_layout(user, handler, template.deployment(), None)
}

fn handler_with_layout(
    user: &str,
    handler: &str,
    deployment: &Deployment,
    peer: Option<&str>,
) -> VerifiedDeployment {
    use strata64::v1::{image::Handler, verify::analyze_state_model};
    let profile = MachineProfile::reference();
    let template = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let mut segments = vec![
        ImageSegment {
            id: 0,
            base: 0,
            supervisor: true,
            contents: SegmentContents::Code(assemble(user, profile.bundle_limits()).unwrap()),
        },
        ImageSegment {
            id: 1,
            base: 64,
            supervisor: true,
            contents: SegmentContents::Code(assemble(handler, profile.bundle_limits()).unwrap()),
        },
    ];
    if let Some(peer) = peer {
        segments.push(ImageSegment {
            id: 2,
            base: 128,
            supervisor: true,
            contents: SegmentContents::Code(assemble(peer, profile.bundle_limits()).unwrap()),
        });
    }
    let emit = |digest| {
        let handlers = [Handler {
            pc: 64,
            claimed_resume_digest: digest,
        }];
        let bytes = ImageSpec {
            entry: 0,
            core: None,
            segments: &segments,
            handlers: &handlers,
            overlays: &[],
            deployment,
            proofs: template.proof_inputs(),
        }
        .emit(&profile)
        .unwrap();
        InspectedImage::parse(&bytes, &profile).unwrap()
    };
    let draft = emit([0; 32]);
    let report = analyze_state_model(
        &AnalysisInputs::new(&draft, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let image = emit(report.checked.resume_contracts.contracts()[0].digest());
    verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap()
}

#[test]
fn functional_eret_checks_a_quiet_alternate_after_fixed_drain() {
    let user =
        "{movi 1,0,0 [1]; movi 8,0,7}\n{mov.rs 16,1,0}\n{mul 9,8,8}\n{trap 0,0,0}\n{halt 0,0,0}";
    let handler = "{mov.sr 10,18,0; movi 2,0,5}\n{st.lsd 10,4,0; addi 2,2,1}\n{mov.rs 17,2,0}\n{movi 2,0,2}\n{mov.rs 22,2,0}\n{eret 0,0,0}";
    let mut loader = Installer::new(Functional::default()).unwrap();
    let image = loader.activate(approved_handler(user, handler, 0)).unwrap();
    let (stop, state, trace) = replayed(&mut loader, &image, vec![], vec![]);
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&trace), [1, 2, 3, 7, 8, 9, 10, 11, 12, 13]);
    let c = &state.contexts[0];
    assert_eq!(c.bank.registers.scalar[9], 49);
    assert_eq!(c.bank.registers.scalar[10], 0);
    assert_eq!(c.csr[&18], Cause::Trap as u64);
    assert!(c.suspended.is_none());
    assert_eq!(&state.memory[0].bytes[520192..520200], &10u64.to_le_bytes());
}

#[test]
fn functional_host_resume_rejects_forged_register_repair_and_stale_revision() {
    use strata64::v1::cycle::CycleSimulator;
    let approval = approved("{movi 8,0,7}\n{trap 0,0,0}", 0, &[]);
    rejected_repairs::<CycleSimulator>(&approval, |backend, image| {
        backend.step(image).unwrap().stop
    });
    rejected_repairs::<Functional>(&approval, |backend, image| {
        backend.step(image).unwrap().stop
    });
}

fn rejected_repairs<B: Default + strata64::v1::execution::ExecutionBackend>(
    approval: &VerifiedDeployment,
    step: impl Fn(&mut B, &InstalledDeployment) -> Option<ExecutionStop>,
) {
    use strata64::v1::{
        deployment::ContextId,
        execution::{ExecutionBinding, resume},
        verify::resume::{ResumeBankId, ResumeStateView, validate_resume},
    };
    let mut loader = Installer::new(B::default()).unwrap();
    let image = loader.activate(approval.clone()).unwrap();
    let binding = ExecutionBinding::installed(&image);
    let first = (0..10)
        .find_map(|_| step(loader.backend_mut(), &image))
        .unwrap();
    assert!(matches!(first, ExecutionStop::Architectural(ref f) if f.cause == Cause::Trap));
    let id = ContextId { core: 0, thread: 0 };
    let approval = image.approval();
    let input = AnalysisInputs::new(approval.images()[0].image(), approval.profile()).unwrap();
    let cap = loader
        .backend()
        .capture_resume(ExecutionBinding::installed(&image))
        .unwrap();
    let mut bad = cap
        .bank(ResumeBankId {
            context: id,
            suspended: true,
        })
        .unwrap()
        .clone();
    bad.scalar[8] = 99;
    let before = loader.backend().capture_checkpoint(binding).unwrap().0;
    let boundary = loader.backend().installation_boundary();
    assert!(
        resume(
            loader.backend_mut(),
            &image,
            &input,
            id,
            Some(&bad),
            &Default::default()
        )
        .is_err()
    );
    assert_eq!(loader.backend().installation_boundary(), boundary);
    assert!(loader.backend().capture_checkpoint(binding).unwrap().0 == before);
    let view = ResumeStateView::new(&cap, id, None).unwrap();
    let token = validate_resume(
        &input,
        &approval.evidence().resume_contracts,
        &view,
        &Default::default(),
    )
    .unwrap();
    let revision = loader.backend().installation_boundary().revision;
    assert!(
        loader
            .backend_mut()
            .commit_resume(revision, &token, Some(&bad))
            .is_err()
    );
    assert_eq!(loader.backend().installation_boundary(), boundary);
    assert!(loader.backend().capture_checkpoint(binding).unwrap().0 == before);
    resume(
        loader.backend_mut(),
        &image,
        &input,
        id,
        None,
        &Default::default(),
    )
    .unwrap();
    let resumed = loader.backend().installation_boundary();
    let restored = loader.backend().capture_checkpoint(binding).unwrap().0;
    assert!(
        loader
            .backend_mut()
            .commit_resume(revision, &token, None)
            .is_err()
    );
    assert_eq!(loader.backend().installation_boundary(), resumed);
    assert!(loader.backend().capture_checkpoint(binding).unwrap().0 == restored);
    let second = (0..10)
        .find_map(|_| step(loader.backend_mut(), &image))
        .unwrap();
    assert!(matches!(second, ExecutionStop::Architectural(ref f)
        if f.cause == Cause::Trap && f.detected_cycle == before.cores[0].cycle + 1));
}

fn irq(cycle: u128, line: u8, high: bool) -> strata64::v1::execution::ExternalEvent {
    use strata64::v1::{
        deployment::ContextId,
        execution::{EventKind, ExternalEvent},
    };
    ExternalEvent {
        cycle,
        kind: EventKind::InterruptLevel {
            context: ContextId { core: 0, thread: 0 },
            line,
            high,
        },
    }
}

#[test]
fn functional_interrupt_preserves_explicit_delay_across_handler_cycles() {
    let handler = "{movi 1,0,1}\n{mov.rs 29,1,0}\n{eret 0,0,0}";
    for (delay, resume_at) in [("{nop.n 0,0,5}", 14), ("{br @resume}", 12)] {
        let user = format!(
            "{{movi 1,0,0 [1]}}\n{{mov.rs 16,1,0}}\n{{movi 1,0,1}}\n{{mov.rs 28,1,0}}\n{delay}\nresume:\n{{movi 8,0,7}}\n{{halt 0,0,0}}"
        );
        let (state, trace) = compare_cycle_replay(
            approved_handler(&user, handler, 4),
            vec![irq(6, 0, true), irq(7, 0, false)],
            vec![],
        );
        assert_eq!(
            issue_cycles(&trace),
            [1, 2, 3, 4, 5, 7, 8, 9, resume_at, resume_at + 1]
        );
        assert_eq!(state.contexts[0].bank.registers.scalar[8], 7);
    }
}

#[test]
fn functional_interrupt_latches_dma_at_deadline_before_suspending_publication() {
    use strata64::v1::execution::AddressSpace::{Dram, Local};
    let user = "{movi 1,0,0 [1]}\n{mov.rs 16,1,0}\n{movi 1,0,1}\n{mov.rs 28,1,0}\n{movi 2,0,8}\n{dma.get 0,0,2 [0]}\n{dma.wait 0,0,0}\n{ld.lsd 8,0,0}\n{nop.n 0,0,3}\n{halt 0,0,0}";
    let handler = "{mov.sr 2,22,0}\n{cmp.eq 2,2,0}\n{(p2) br @stop}\n{movi 1,0,1}\n{mov.rs 29,1,0}\n{mov.rs 28,0,0}\n{eret 0,0,0}\nstop:\n{halt 0,0,0}";
    let approval = approved_handler(user, handler, 5);
    let run = differential::run_with_checkpoints(
        approval.clone(),
        vec![seed(Dram, 0, (1..=8).collect())],
        vec![dma_event(12, 0, 1, 1), irq(12, 0, true), irq(13, 0, false)],
        40,
        &[11, 12, 13],
        |boundary, _, snapshot| {
            if boundary == 12 {
                let suspended = snapshot.contexts[0].suspended.as_ref().unwrap();
                assert_eq!(suspended.wait.as_ref().unwrap().deadline, Some(12));
                assert_eq!(suspended.bank.requests[0].key, request(0, 0, true, 0, 1, 1));
            }
        },
    );
    let (stop, state, trace) = (run.stop, run.snapshot, run.trace);
    assert_eq!(stop, ExecutionStop::Halted);
    let publication = trace
        .iter()
        .find(|r| {
            matches!(&r.event,
        TraceKind::Publication(m) if m.space == Local(0))
        })
        .unwrap();
    assert_eq!(publication.cycle, 20);
    assert_eq!(
        state.contexts[0].bank.registers.scalar[8],
        0x0807_0605_0403_0201
    );
    assert!(state.contexts[0].bank.requests.is_empty());

    // The handler runs through the deadline. A later completion must remain
    // staged and the resumed wait must fault without allocating a new tag.
    for (event, expected_cause) in [
        (dma_event(13, 0, 1, 1), Cause::Deadline),
        (
            event(
                12,
                request(0, 0, true, 0, 1, 1),
                strata64::v1::execution::RequestOutcome::Error { confirmed: 0 },
            ),
            Cause::External,
        ),
    ] {
        let mut events = vec![irq(11, 0, true), event, irq(12, 0, false)];
        events.sort_by_key(|e| e.cycle);
        let run = differential::run_with_checkpoints(
            approval.clone(),
            vec![seed(Dram, 0, (1..=8).collect())],
            events,
            40,
            &[11, 13],
            |_, _, _| {},
        );
        let (stop, state, trace) = (run.stop, run.snapshot, run.trace);
        assert_eq!(stop, ExecutionStop::Halted);
        assert!(trace.iter().any(|r| matches!(&r.event, TraceKind::Fault(f)
        if f.cause == expected_cause && f.detected_cycle == 19)));
        assert!(
            !trace
                .iter()
                .any(|r| matches!(&r.event, TraceKind::Publication(m)
        if m.space == Local(0)))
        );
        let saved = state.contexts[0].suspended.as_ref().unwrap();
        assert_eq!(saved.wait.as_ref().unwrap().deadline, Some(12));
        assert_eq!(saved.bank.requests[0].key.tag.generation, 1);
    }
}

#[test]
fn functional_handler_discards_failed_mailbox_send_without_retracting_delivery() {
    use strata64::v1::execution::RequestOutcome;
    let user = "{movi 1,0,0 [1]; movi 8,0,17}\n{mov.rs 16,1,0}\n{mbox.send 0,0,8}\n{ldg.wait 9,0,0}\n{mbox.recv 10,0,0}\n{halt 0,0,0}";
    let handler = "{tag.cancel 0,0,0}\n{mov.sr 6,39,0; movi 1,0,6}\n{mov.rs 17,1,0}\n{movi 1,0,2}\n{mov.rs 22,1,0}\n{eret 0,0,0}";
    let mut loader = Installer::new(Functional::default()).unwrap();
    let image = loader.activate(approved_handler(user, handler, 0)).unwrap();
    let (stop, state, trace) = replayed(
        &mut loader,
        &image,
        vec![event(
            5,
            request(0, 0, false, 0, 1, 1),
            RequestOutcome::Error { confirmed: 8 },
        )],
        vec![],
    );
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(state.contexts[0].bank.registers.scalar[10], 17);
    assert!(state.mailboxes.is_empty());
    assert_eq!(state.contexts[0].tag_generations[0], 1);
    assert_eq!(
        trace
            .iter()
            .filter(|r| matches!(r.event, TraceKind::External(_)))
            .count(),
        1
    );
}

#[test]
fn functional_double_fault_retains_original_suspension() {
    let user = "{movi 1,0,0 [1]}\n{mov.rs 16,1,0}\n{trap 0,0,0}";
    let handler = "{movi 1,0,1}\n{ld.lsd 9,1,0}\n{nop.n 0,0,3}\n{halt 0,0,0}";
    let run = differential::run(
        approved_handler(user, handler, 0),
        vec![],
        vec![],
        30,
        |_, _, _| {},
    );
    let ExecutionStop::Architectural(f) = run.stop else {
        panic!("{:?}", run.stop)
    };
    let state = run.snapshot;
    assert_eq!(
        (f.cause, f.pc, f.detected_cycle),
        (Cause::DoubleFault, 65, 5)
    );
    assert!(!f.retryable);
    let original = &state.contexts[0].suspended.as_ref().unwrap().fault;
    assert_eq!(
        (original.cause, original.pc, original.detected_cycle),
        (Cause::Trap, 3, 3)
    );
}

#[test]
fn functional_handler_repairs_saved_physical_register_and_retries_cancelled_bundle() {
    let user = "{movi 1,0,0 [1]}\n{mov.rs 16,1,0}\n{movi 8,0,1}\n{ld.lsd 9,8,0; addi 10,10,1}\n{nop.n 0,0,3}\n{halt 0,0,0}";
    let handler = "{movi 2,0,8}\n{mov.rs 32,2,0}\n{mov.sr 9,33,0}\n{mov.rs 33,0,0}\n{eret 0,0,0}";
    let (state, trace) = compare_cycle_replay(
        approved_handler(user, handler, 0),
        vec![],
        vec![seed(
            strata64::v1::execution::AddressSpace::Local(0),
            0,
            0x1234u64.to_le_bytes().to_vec(),
        )],
    );
    assert_eq!(
        &state.contexts[0].bank.registers.scalar[8..11],
        &[0, 0x1234, 1]
    );
    assert_eq!(
        trace
            .iter()
            .filter(|r| matches!(&r.event, TraceKind::Fault(f) if f.cause == Cause::Data))
            .count(),
        1
    );
}

#[test]
fn functional_resume_preserves_live_and_retires_dead_speculation() {
    use strata64::v1::{
        deployment::ContextId,
        execution::{ExecutionBackend, ExecutionBinding, resume},
        verify::resume::ResumeBankId,
    };
    let cases = [
        "{ld.s 8,0,0}\n{nop.n 0,0,2}\n{trap 0,0,0}",
        "{ld.s 8,0,0}\n{nop.n 0,0,2}\n{mov 9,8,0}\n{movi 8,0,1}\n{movi 9,0,2}\n{trap 0,0,0}",
        "{ld.a 8,0,0}\n{nop.n 0,0,2}\n{ld.c 8,0,0}\n{nop.n 0,0,2}\n{trap 0,0,0}",
        "{movi 1,0,1}\n{ld.sa 8,1,0}\n{nop.n 0,0,2}\n{cmp.eq 2,8,0}\n{trap 0,0,0}",
        "{ld.s 8,0,0}\n{nop.n 0,0,2}\n{vbcast 1,8,0 [0]}\n{nop.n 0,0,3}\n{vext 9,1,0 [0]}\n{nop.n 0,0,3}\n{trap 0,0,0}",
    ];
    let id = ContextId { core: 0, thread: 0 };
    for source in cases {
        let (mut loader, image) = installed(source, 0, &[0; 8]);
        assert!(matches!(
            loader.backend_mut().run(&image, 50, |_| {}).unwrap(),
            ExecutionStop::Architectural(_)
        ));
        let cap = loader
            .backend()
            .capture_resume(ExecutionBinding::installed(&image))
            .unwrap_or_else(|err| panic!("{source}\n{err}"));
        let registers = cap
            .bank(ResumeBankId {
                context: id,
                suspended: true,
            })
            .unwrap();
        let approval = image.approval();
        let inputs = AnalysisInputs::new(approval.images()[0].image(), approval.profile()).unwrap();
        resume(
            loader.backend_mut(),
            &image,
            &inputs,
            id,
            Some(registers),
            &Default::default(),
        )
        .unwrap_or_else(|err| panic!("{source}\n{err}"));
        assert!(
            matches!(loader.backend_mut().run(&image, 50, |_| {}).unwrap(),
            ExecutionStop::Architectural(f) if f.cause == Cause::Trap)
        );
    }
}

fn recovery_layout(mode: u64, peer: bool) -> Deployment {
    use fixture::{a, n, o, s};
    let context = |core, pc| o(vec![("core", n(core)), ("thread", n(0)), ("entry", n(pc))]);
    let range = |core, kind, base, bytes| {
        o(vec![
            ("core", n(core)),
            ("thread", n(0)),
            ("kind", s(kind)),
            ("base", n(base)),
            ("bytes", n(bytes)),
        ])
    };
    let mut contexts = vec![context(0, 0)];
    let mut ranges = vec![
        range(0, "stack", 32768, 32768),
        range(0, "arena", 0, 4096),
        range(0, "cache", 4096, 256),
        range(0, "trap", 520192, 4096),
    ];
    if peer {
        contexts.push(context(1, 128));
        ranges.extend([
            range(1, "stack", 32768, 32768),
            range(1, "arena", 0, 4096),
            range(1, "trap", 520192, 4096),
        ]);
    }
    Deployment::parse(
        &o(vec![
            ("contexts", a(contexts)),
            ("mode", n(mode)),
            ("ranges", a(ranges)),
            ("wait_budgets", a(vec![n(5); 4])),
        ])
        .canonical(),
        &MachineProfile::reference(),
    )
    .unwrap()
}

#[test]
fn functional_trap_retains_speculation_dirty_cache_and_peer_publications() {
    use strata64::v1::execution::AddressSpace::{Dram, Local};
    let user = "{movi 1,0,0 [1]; movi 10,0,0 [64]}\n{mov.rs 16,1,0}\n{movi 11,0,6 [32]}\n{sc.cfg 0,10,11}\n{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n{sc.pin 0,0,0}\n{movi 9,0,27}\n{sc.std 9,0,2}\n{ld.a 8,0,0; movi 12,0,0 [1]}\n{nop.n 0,0,2}\n{sc.ldd 8,12,3}\n{nop.n 0,0,3}\n{trap 0,0,0}\n{sc.ldd 9,0,4}\n{nop.n 0,0,3}\n{sc.unpin 0,0,0}\n{halt 0,0,0}";
    let bundles = strata64::v1::decode(&assemble(user, Default::default()).unwrap()).unwrap();
    let restart = bundles
        .iter()
        .find(|b| b.instructions[0].opcode == strata64::v1::Opcode::Trap)
        .unwrap()
        .end;
    let handler = format!(
        "{{mov.sr 2,22,0}}\n{{cmp.eq 2,2,0}}\n{{(p2) br @stop}}\n{{movi 1,0,{restart} [0]}}\n{{mov.rs 17,1,0}}\n{{movi 1,0,2}}\n{{mov.rs 22,1,0}}\n{{eret 0,0,0}}\nstop:\n{{halt 0,0,0}}"
    );
    for (mode, response_cycle, delay, publication_cycle) in [
        (0, 7, "{nop.n 0,0,12}", 15),
        (3, 24, "{nop.n 0,0,24}\n{nop.n 0,0,28}", 61),
    ] {
        let peer = format!("{{movi 8,0,13}}\n{delay}\n{{st.lsd 8,0,0}}\n{{halt 0,0,0}}");
        let run = differential::run_with_checkpoints(
            handler_with_layout(user, &handler, &recovery_layout(mode, true), Some(&peer)),
            vec![
                seed(Dram, 0, vec![0; 64]),
                seed(Local(0), 0, 0x4321u64.to_le_bytes().to_vec()),
            ],
            vec![dma_event(response_cycle, 0, 1, 1)],
            200,
            &[publication_cycle - 1, publication_cycle],
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let (state, trace) = (run.snapshot, run.trace);
        let c = &state.contexts[0];
        assert!(c.suspended.is_none());
        assert_eq!(&c.bank.registers.scalar[8..10], &[0x4321, 27]);
        assert!(c.bank.act[0].valid);
        assert!(c.bank.registers.predicate[3]);
        assert!(c.bank.cache_lines[0].dirty && !c.bank.cache_lines[0].pinned);
        let publication = trace
            .iter()
            .find(|r| matches!(&r.event, TraceKind::Publication(m) if m.space == Local(1)))
            .unwrap();
        assert_eq!(publication.cycle, u128::from(publication_cycle));
        assert_eq!(&state.memory[1].bytes[..8], &13u64.to_le_bytes());
    }
}

#[test]
fn functional_interrupt_defers_during_commit_and_reasserts_after_acknowledge() {
    use strata64::v1::execution::AddressSpace::Local;
    let user = "{movi 1,0,0 [1]}\n{mov.rs 16,1,0}\n{movi 1,0,1}\n{mov.rs 28,1,0}\n{movi 8,0,19}\n{st.s 8,0,0}\n{scommit 0,0,0}\n{nop.n 0,0,16}\n{ld.lsd 9,0,0}\n{nop.n 0,0,3}\n{halt 0,0,0}";
    let handler = "{movi 1,0,1}\n{mov.rs 29,1,0}\n{mov.sr 2,29,0}\n{cmp.eq 2,2,1}\n{(p2) br @masked}\n{halt 0,0,0}\nmasked:\n{mov.rs 28,0,0}\n{eret 0,0,0}";
    let run = differential::run_with_checkpoints(
        approved_handler(user, handler, 4),
        vec![],
        vec![irq(9, 0, true)],
        50,
        &[7, 9, 22, 23],
        |boundary, _, state| {
            if (7..23).contains(&boundary) {
                assert_eq!(state.contexts[0].bank.commit.as_ref().unwrap().0, 23);
                assert_eq!(&state.memory[0].bytes[..8], &[0; 8]);
            }
        },
    );
    let (stop, state, trace) = (run.stop, run.snapshot, run.trace);
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(state.contexts[0].bank.registers.scalar[9], 19);
    let published = trace
        .iter()
        .position(|r| matches!(&r.event, TraceKind::Publication(m) if m.space == Local(0)))
        .unwrap();
    let interrupted = trace
        .iter()
        .position(|r| matches!(&r.event, TraceKind::Fault(f) if f.cause == Cause::Irq0))
        .unwrap();
    assert!(published < interrupted);
    assert_eq!(trace[published].cycle, 23);
    assert_eq!(trace[interrupted].cycle, 23);
}

#[test]
fn functional_sha256_matches_padded_abc_state_and_schedule() {
    let mut words = [0u32; 32];
    words[..10].copy_from_slice(&[
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
        0xa3ec_9318,
        0x7137_4491,
    ]);
    words[16] = 0x6162_6380;
    words[31] = 24;
    let data: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    let source = "{movi 1,0,32 [0]; movi 2,0,0 [1]}\n{movi 3,0,32 [1]}\n{vld 1,0,0; vld 2,1,0}\n{vld 3,2,0; vld 4,3,0}\n{nop.n 0,0,2}\n{sha256r 1,2,0}\n{sha256msg 5,3,4}\n{nop.n 0,0,4}\n{halt 0,0,0}";
    let (stop, state, _) = execute(source, 0, &data);
    assert_eq!(stop, ExecutionStop::Halted);
    let lanes = |n: usize| {
        state.contexts[0].bank.registers.vector[n]
            .into_iter()
            .flat_map(|d| [d as u32, (d >> 32) as u32])
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lanes(1),
        [
            0x5a6a_d9ad,
            0x5d6a_ebcd,
            0x6a09_e667,
            0xbb67_ae85,
            0x78ce_7989,
            0xfa2a_4622,
            0x510e_527f,
            0x9b05_688c,
        ]
    );
    assert_eq!(
        lanes(5),
        [
            0x6162_6380,
            0x000f_0000,
            0x7da8_6405,
            0x6000_03c6,
            0x3e9d_7b78,
            0x0183_fc00,
            0x12dc_bfdb,
            0xe2e2_c38e,
        ]
    );
}

#[test]
fn functional_varint_matches_literal_encodings_and_cancels_overflow() {
    let words = [0x26_8e_e5u64, u64::MAX, 0x01ff];
    let data: Vec<_> = words.into_iter().flat_map(u64::to_le_bytes).collect();
    let source = "{movi 1,0,8; movi 2,0,16}\n{ld.lsd 3,0,0; ld.lsd 4,1,0}\n{ld.lsd 5,2,0}\n{nop.n 0,0,2}\n{varint.len 9,3,0; varint.d 8,3,0}\n{varint.len 11,4,5; varint.d 10,4,5}\n{nop.n 0,0,2}\n{varint.elen 13,8,0; varint.e 12,8,0}\n{nop.n 0,0,3}\n{halt 0,0,0}";
    let (stop, state, _) = execute(source, 0, &data);
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(
        &state.contexts[0].bank.registers.scalar[8..14],
        &[624485, 3, u64::MAX, 10, 0x26_8e_e5, 3],
    );
    let source = "{movi 1,0,1}\n{sub 4,0,1}\n{movi 9,0,1; varint.d 8,4,4}\n{halt 0,0,0}";
    let (stop, state, _) = execute(source, 0, &[]);
    assert!(matches!(stop, ExecutionStop::Architectural(f) if f.cause == Cause::Varint));
    let saved = state.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(&saved.bank.registers.scalar[8..10], &[0, 0]);
}

#[test]
fn cycle_engine_runs_all_eight_reference_contexts_in_both_modes() {
    let mut entries = Vec::new();
    let mut ranges = Vec::new();
    for core in 0..2u8 {
        for thread in 0..4u8 {
            entries.push((core, thread, 0));
            ranges.push((core, thread, "stack", 16384 * u64::from(thread + 1), 4096));
            ranges.push((
                core,
                thread,
                "trap",
                524288 - 4096 * u64::from(thread + 1),
                4096,
            ));
        }
    }
    let source = "{mov.sr 8,6,0; mov.sr 9,7,0}\n{mul 10,8,9}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    for mode in [0, 2] {
        let approval = approve_with_ranges(source, mode, &entries, &ranges, &[]);
        let run = differential::run_with_checkpoints(
            approval,
            vec![],
            vec![],
            45,
            &[4, 6, 9],
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let (state, trace) = (run.snapshot, run.trace);
        assert_eq!(state.contexts.len(), 8);
        for context in state.contexts {
            let id = context.context;
            assert_eq!(
                context.bank.registers.scalar[10],
                u64::from(id.core) * u64::from(id.thread)
            );
            let cycles: Vec<_> = trace
                .iter()
                .filter(|r| r.context == id && matches!(r.event, TraceKind::Issue { .. }))
                .map(|r| r.cycle)
                .collect();
            let first = if mode == 0 {
                1 + u128::from(id.thread) * 5
            } else if id.thread == 0 {
                4
            } else {
                u128::from(id.thread)
            };
            let relative = if mode == 0 {
                [0, 1, 2, 4]
            } else {
                [0, 4, 8, 12]
            };
            assert_eq!(cycles, relative.map(|n| first + n), "{id:?}");
        }
    }
}

#[test]
fn cycle_engine_executes_trap_handler_with_original_bank_intact() {
    use strata64::v1::cycle::CycleSimulator;
    let user = "{movi 1,0,0 [1]; movi 8,0,3}\n{mov.rs 16,1,0}\n{mul 9,8,8}\n{trap 0,0,0}";
    let handler = "{movi 2,0,9}\n{mov.rs 32,2,0}\n{mov.sr 10,33,0}\n{mov.rs 33,0,0}\n{halt 0,0,0}";
    let mut loader = Installer::new(CycleSimulator::default()).unwrap();
    let installed = loader.activate(approved_handler(user, handler, 0)).unwrap();
    let mut trace = Vec::new();
    assert_eq!(
        loader
            .backend_mut()
            .run(&installed, 30, |r| trace.push(r.clone()))
            .unwrap(),
        ExecutionStop::Halted
    );
    assert_eq!(issue_cycles(&trace), [1, 2, 3, 7, 8, 9, 10, 11]);
    let state = loader.backend().snapshot(&installed).unwrap();
    let context = &state.contexts[0];
    let saved = context.suspended.as_ref().unwrap();
    assert_eq!(
        (
            saved.fault.cause,
            saved.fault.detected_cycle,
            saved.fault.ready_cycle
        ),
        (Cause::Trap, 4, 6)
    );
    assert_eq!(context.bank.registers.scalar[7], 524288);
    assert_eq!(context.bank.registers.scalar[10], 9);
    assert_eq!(&saved.bank.registers.scalar[8..10], &[3, 0]);
}

#[test]
fn cycle_engine_activates_only_consumed_verified_staging() {
    use strata64::v1::cycle::CycleSimulator;
    let source = "{movi 1,0,0 [4]; movi 2,0,4}\n{ifetch 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let word = assemble("{halt 0,0,0}", Default::default()).unwrap()[0];
    let producer = approved(source, 0, &[]);
    let staged = approved_with_overlay(source, 0, &[], Some(word));
    let (mut cycle, mut a) =
        checked_staging::<CycleSimulator>(&producer, &staged, word, |backend, image, replay| {
            let b = backend.replay_step(image, replay)?;
            Ok((b.stop, b.trace))
        });
    let (mut functional, mut b) =
        checked_staging::<Functional>(&producer, &staged, word, |backend, image, replay| {
            let b = backend.replay_step(image, replay)?;
            Ok((b.stop, b.trace))
        });
    differential::assert_trace(&mut cycle, &mut functional, "staged activation");
    differential::assert_snapshot(&mut a, &mut b, "staged activation");
}

fn checked_staging<B: Default + strata64::v1::execution::ExecutionBackend>(
    producer: &VerifiedDeployment,
    staged: &VerifiedDeployment,
    word: u32,
    step: impl Fn(
        &mut B,
        &InstalledDeployment,
        &mut strata64::v1::execution::Replay<'_>,
    ) -> strata64::Result<(Option<ExecutionStop>, Vec<TraceRecord>)>,
) -> (Vec<TraceRecord>, Snapshot) {
    use strata64::v1::{
        execution::{AddressSpace::Dram, ExecutionBinding, Replay, Scenario},
        install::StageId,
    };
    let mut loader = Installer::new(B::default()).unwrap();
    let image = loader.activate(producer.clone()).unwrap();
    let stage = StageId {
        owner: request(0, 0, true, 0, 1, 1).context,
        tag: 0,
        generation: 1,
    };
    assert!(loader.backend().staged_code(stage).is_err());
    let scenario = Scenario {
        binding: ExecutionBinding::installed(&image),
        initial_memory: vec![seed(Dram, 0, word.to_le_bytes().to_vec())],
        events: vec![dma_event(4, 0, 1, 1)],
    };
    let mut replay = Replay::new(&scenario, &image).unwrap();
    replay.start(loader.backend_mut()).unwrap();
    let mut trace = Vec::new();
    for cycle in 0..=4 {
        if cycle == 4 {
            let before = loader.backend().installation_boundary();
            let snapshot = replay.checkpoint(loader.backend()).unwrap();
            assert!(loader.backend().staged_code(stage).is_err());
            assert!(loader.activate_staged(staged.clone(), &[stage]).is_err());
            assert!(loader.remove().is_err());
            assert_eq!(loader.backend().installation_boundary(), before);
            assert_eq!(
                replay.checkpoint(loader.backend()).unwrap().snapshot(),
                snapshot.snapshot()
            );
        }
        let (stop, issued) = step(loader.backend_mut(), &image, &mut replay).unwrap();
        trace.extend(issued);
        assert_eq!(stop, (cycle == 4).then_some(ExecutionStop::Halted));
    }
    replay.finish().unwrap();
    assert!(!image.permissions()[0].bundle_starts.contains(&64));
    assert_eq!(
        loader.backend().staged_code(stage).unwrap().bytes.as_ref(),
        &word.to_le_bytes()
    );
    let before = loader.backend().installation_boundary();
    let stale = StageId {
        generation: 2,
        ..stage
    };
    assert!(loader.activate_staged(staged.clone(), &[stale]).is_err());
    assert!(loader.activate(staged.clone()).is_err());
    assert_eq!(loader.backend().installation_boundary(), before);
    assert_eq!(
        loader.backend().staged_code(stage).unwrap().bytes.as_ref(),
        &word.to_le_bytes()
    );

    let activated = loader.activate_staged(staged.clone(), &[stage]).unwrap();
    assert!(loader.backend().staged_code(stage).is_err());
    assert!(step(loader.backend_mut(), &image, &mut replay).is_err());
    assert_eq!(activated.identity().epoch, image.identity().epoch + 1);
    let permits = &activated.permissions()[0];
    assert!(permits.bundle_starts.contains(&64));
    assert_eq!(permits.return_bitmap, vec![0; 1024]);
    let next = Scenario {
        binding: ExecutionBinding::installed(&activated),
        initial_memory: vec![],
        events: vec![],
    };
    let mut replay = Replay::new(&next, &activated).unwrap();
    replay.start(loader.backend_mut()).unwrap();
    let (stop, initial) = step(loader.backend_mut(), &activated, &mut replay).unwrap();
    assert!(stop.is_none() && initial.is_empty());
    let (stop, executed) = step(loader.backend_mut(), &activated, &mut replay).unwrap();
    assert_eq!(stop, Some(ExecutionStop::Halted));
    assert!(
        executed
            .iter()
            .any(|t| t.cycle == 1 && t.event == (TraceKind::Issue { pc: 64 }))
    );
    trace.extend(executed);
    let state = replay
        .checkpoint(loader.backend())
        .unwrap()
        .snapshot()
        .clone();
    loader.remove().unwrap();
    assert!(step(loader.backend_mut(), &activated, &mut replay).is_err());
    (trace, state)
}

#[test]
fn cycle_engine_checked_eret_restores_a_quiet_alternate() {
    use strata64::v1::cycle::CycleSimulator;
    let user =
        "{movi 1,0,0 [1]; movi 8,0,7}\n{mov.rs 16,1,0}\n{mul 9,8,8}\n{trap 0,0,0}\n{halt 0,0,0}";
    let handler = "{mov.sr 10,18,0; movi 2,0,5}\n{st.lsd 10,4,0; addi 2,2,1}\n{mov.rs 17,2,0}\n{movi 2,0,2}\n{mov.rs 22,2,0}\n{eret 0,0,0}";
    let mut cycle = Installer::new(CycleSimulator::default()).unwrap();
    let image = cycle.activate(approved_handler(user, handler, 0)).unwrap();
    let mut trace = vec![];
    let stop = cycle
        .backend_mut()
        .run(&image, 30, |r| trace.push(r.clone()))
        .unwrap();
    assert_eq!(stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&trace), [1, 2, 3, 7, 8, 9, 10, 11, 12, 13]);
    let state = cycle.backend().snapshot(&image).unwrap();
    assert_eq!(state.contexts[0].bank.registers.scalar[9], 49);
    assert!(state.contexts[0].suspended.is_none());
    assert_eq!(&state.memory[0].bytes[520192..520200], &10u64.to_le_bytes());
}

#[test]
fn cycle_engine_resumes_timed_dma_without_renewing_the_deadline() {
    use strata64::v1::execution::{
        AddressSpace::{Dram, Local},
        TraceKind,
    };
    let user = "{movi 1,0,0 [1]}\n{mov.rs 16,1,0}\n{movi 1,0,1}\n{mov.rs 28,1,0}\n{movi 2,0,8}\n{dma.get 0,0,2 [0]}\n{dma.wait 0,0,0}\n{ld.lsd 8,0,0}\n{nop.n 0,0,3}\n{halt 0,0,0}";
    let handler = "{mov.sr 2,22,0}\n{cmp.eq 2,2,0}\n{(p2) br @stop}\n{movi 1,0,1}\n{mov.rs 29,1,0}\n{mov.rs 28,0,0}\n{eret 0,0,0}\nstop:\n{halt 0,0,0}";
    let (state, trace) = compare_cycle_replay(
        approved_handler(user, handler, 5),
        vec![dma_event(12, 0, 1, 1), irq(12, 0, true), irq(13, 0, false)],
        vec![seed(Dram, 0, (1..=8).collect())],
    );
    assert_eq!(
        state.contexts[0].bank.registers.scalar[8],
        0x0807_0605_0403_0201
    );
    let publication = trace
        .iter()
        .find(|r| matches!(&r.event, TraceKind::Publication(m) if m.space == Local(0)))
        .unwrap();
    assert_eq!(publication.cycle, 20);
}

#[test]
fn cycle_engine_discards_failed_send_without_retracting_delivery() {
    use strata64::v1::execution::RequestOutcome;
    let user = "{movi 1,0,0 [1]; movi 8,0,17}\n{mov.rs 16,1,0}\n{mbox.send 0,0,8}\n{ldg.wait 9,0,0}\n{mbox.recv 10,0,0}\n{halt 0,0,0}";
    let handler = "{tag.cancel 0,0,0}\n{mov.sr 6,39,0; movi 1,0,6}\n{mov.rs 17,1,0}\n{movi 1,0,2}\n{mov.rs 22,1,0}\n{eret 0,0,0}";
    let (state, trace) = compare_cycle_replay(
        approved_handler(user, handler, 0),
        vec![event(
            5,
            request(0, 0, false, 0, 1, 1),
            RequestOutcome::Error { confirmed: 8 },
        )],
        vec![],
    );
    assert_eq!(state.contexts[0].bank.registers.scalar[10], 17);
    assert!(state.mailboxes.is_empty());
    assert_eq!(
        trace
            .iter()
            .filter(|r| matches!(r.event, TraceKind::External(_)))
            .count(),
        1
    );
}

#[test]
fn cycle_retries_after_acquiring_a_transferred_remote_object() {
    use strata64::v1::{
        cycle::CycleSimulator,
        deployment::ContextId,
        execution::AddressSpace::{Dram, Local},
        execution::{ExecutionBinding, Replay, Scenario, resume},
        verify::inputs::{ControlIntent, ControlProposal},
    };
    let from = ContextId { core: 0, thread: 0 };
    let to = ContextId { core: 1, thread: 1 };
    let source = "{movi 2,0,16}\n{dma.get 0,0,2 [0]}\n{dma.wait 0,0,0}\n{movi 5,0,5; movi 6,0,0 [0x800100]}\n{shli 6,6,32 [0]}\n{mbox.send 0,5,6}\n{ldg.wait 9,0,0}\n{halt 0,0,0}\n{mbox.recv 8,0,0}\n{nop.n 0,0,24}\n{trap 0,0,0}";
    let words = assemble(source, Default::default()).unwrap();
    let bundles = strata64::v1::decode(&words).unwrap();
    let proposals = [
        ControlProposal {
            context: from,
            at_pc: bundles[2].pc,
            intent: ControlIntent::BeginOwnership {
                base: 0,
                target: to,
                dma: true,
                tag: 0,
            },
        },
        ControlProposal {
            context: from,
            at_pc: bundles[5].pc,
            intent: ControlIntent::PublishOwnership { base: 0 },
        },
    ];
    let ranges = [
        (0, 0, "stack", 32768, 32768),
        (0, 0, "trap", 520192, 4096),
        (0, 0, "owned", 0, 16),
        (1, 1, "stack", 65536, 32768),
        (1, 1, "trap", 516096, 4096),
    ];
    for (mode, producer, send) in [(0, 4, 8), (2, 10, 25)] {
        let approved = approve_with_ranges(
            source,
            mode,
            &[(0, 0, 0), (1, 1, bundles[8].pc)],
            &ranges,
            &proposals,
        );
        let mut loader = Installer::new(CycleSimulator::default()).unwrap();
        let image = loader.activate(approved).unwrap();
        let scenario = Scenario {
            binding: ExecutionBinding::installed(&image),
            initial_memory: vec![seed(Dram, 0, (0..16).collect())],
            events: vec![dma_event(producer, 0, 1, 1), response(send, 0, 2, false)],
        };
        let mut replay = Replay::new(&scenario, &image).unwrap();
        replay.start(loader.backend_mut()).unwrap();
        let stop = (0..100)
            .find_map(|_| {
                loader
                    .backend_mut()
                    .replay_step(&image, &mut replay)
                    .unwrap()
                    .stop
            })
            .expect("receiver never reached its trap");
        assert!(
            matches!(stop, ExecutionStop::Architectural(f) if f.context == to && f.cause == Cause::Trap)
        );
        replay.finish().unwrap();
        let before = loader.backend().snapshot(&image).unwrap();
        assert_eq!(
            before
                .ownership
                .iter()
                .find(|o| o.location.space == Local(0) && o.location.base == 0)
                .unwrap()
                .holder,
            Some(to)
        );
        assert_eq!(&before.memory[0].bytes[..16], &(0..16).collect::<Vec<u8>>());
        let approval = image.approval();
        let inputs = AnalysisInputs::new(approval.images()[0].image(), approval.profile())
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        resume(
            loader.backend_mut(),
            &image,
            &inputs,
            to,
            None,
            &Default::default(),
        )
        .unwrap_or_else(|e| panic!("mode {mode} {e}"));
        let stop = loader.backend_mut().run(&image, 20, |_| {}).unwrap();
        assert!(
            matches!(stop, ExecutionStop::Architectural(f) if f.context == to && f.cause == Cause::Trap)
        );
        let after = loader.backend().snapshot(&image).unwrap();
        assert_eq!(after.ownership, before.ownership);
        assert_eq!(after.mailboxes, before.mailboxes);
        assert!(after.memory == before.memory);
    }
}

#[test]
fn cycle_return_capture_survives_a_peer_alternate_fetch() {
    let peer = "{movi 1,0,0 [1]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{movi 8,0,31}\n{halt 0,0,0}";
    let user = "{movi 1,0,0 [1]}\n{mov.rs 16,1,0}\n{nop.n 0,0,1}\n{trap 0,0,0}\n{movi 8,0,17}\n{halt 0,0,0}";
    let handler = "{mov.sr 1,17,0}\n{addi 1,1,1}\n{mov.rs 17,1,0}\n{movi 1,0,2}\n{mov.rs 22,1,0}\n{eret 0,0,0}";
    let run = differential::run_with_checkpoints(
        handler_with_layout(user, handler, &recovery_layout(0, true), Some(peer)),
        vec![],
        vec![],
        25,
        &[4, 9, 10],
        |_, _, _| {},
    );
    assert_eq!(run.stop, ExecutionStop::Halted);
    let (state, trace) = (run.snapshot, run.trace);
    assert_eq!(state.contexts[0].bank.registers.scalar[8], 17);
    assert_eq!(state.contexts[1].bank.registers.scalar[8], 31);
    let mut returns = [0; 2];
    for record in trace {
        if matches!(record.event, TraceKind::Issue { pc: 69 }) {
            returns[record.context.core as usize] = record.cycle;
        }
    }
    assert_eq!(returns, [10, 9]);
}

#[test]
fn cycle_discards_failed_cache_fill_without_replaying_a_dirty_prefix() {
    use strata64::v1::execution::{AddressSpace::Dram, RequestOutcome};
    let user = "{movi 3,0,0 [1]}\n{mov.rs 16,3,0}\n{movi 1,0,0 [64]; movi 2,0,6 [32]}\n{sc.cfg 0,1,2}\n{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n{movi 8,0,21; movi 9,0,0 [1]}\n{sc.std 8,0,1}\n{nop.n 0,0,3}\n{sc.fill 0,9,0 [1]}\n{dma.wait 1,0,0}\n{halt 0,0,0}";
    let words = assemble(user, Default::default()).unwrap();
    let bundles = strata64::v1::decode(&words).unwrap();
    let wait = bundles[bundles.len() - 2].pc;
    let handler = format!(
        "{{mov.sr 1,17,0; movi 2,0,{wait}}}\n{{cmp.eq 2,1,2}}\n{{(p3) br @stop}}\n{{mov.sr 3,18,0; movi 2,0,9}}\n{{cmp.eq 2,3,2}}\n{{(p3) br @stop}}\n{{tag.cancel 1,1,0}}\n{{addi 1,1,1}}\n{{mov.rs 17,1,0}}\n{{movi 1,0,2}}\n{{mov.rs 22,1,0}}\n{{eret 0,0,0}}\nstop:\n{{halt 0,0,0}}"
    );
    let data: Vec<_> = (0..128).collect();
    let (state, trace) = compare_cycle_replay(
        handler_with_layout(user, &handler, &recovery_layout(0, false), None),
        vec![
            dma_event(6, 0, 1, 1),
            chunk(dma_event(14, 1, 1, 2), 32),
            event(
                16,
                request(0, 0, true, 1, 1, 2),
                RequestOutcome::Error { confirmed: 32 },
            ),
        ],
        vec![seed(Dram, 0, data.clone())],
    );
    assert_eq!(state.contexts[0].bank.cache_lines.len(), 1);
    assert!(state.contexts[0].bank.cache_lines[0].dirty);
    assert!(state.contexts[0].bank.requests.is_empty());
    let result = state.memory.iter().find(|m| m.space == Dram).unwrap();
    assert_eq!(&result.bytes[..8], &21u64.to_le_bytes());
    assert_eq!(&result.bytes[8..128], &data[8..128]);
    let publications: Vec<_> = trace
        .iter()
        .filter_map(|record| match &record.event {
            TraceKind::Publication(m) if m.space == Dram => {
                Some((record.cycle, m.base, m.bytes.len()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(publications, [(14, 0, 32)]);
}

#[test]
fn full_width_bundle_at_instruction_store_limit_preserves_every_result() {
    // Branch from the final 48-byte bundle back to an explicit drain and halt.
    let source = format!(
        "{{br @wide}}\nstop:\n{{nop.n 0,0,5}}\n{{halt 0,0,0}}\n{}wide:\n{{ld.lsd 8,0,0 [0]; ld.lsd 9,0,0 [0]; add 10,0,0; addi 11,0,7;\
         vadd 1,0,0 [1]; vsub 2,0,0 [1]; crc32c 12,0,0; br @stop}}",
        "{halt 0,0,0}\n".repeat(32753)
    );
    let words = assemble(&source, Default::default()).unwrap();
    assert_eq!(words.len(), 32768);
    let run = differential::run_with_checkpoints(
        approved(&source, 0, &[17; 8]),
        vec![],
        vec![],
        16,
        &[1, 4],
        |_, _, _| {},
    );
    assert_eq!(run.stop, ExecutionStop::Halted);
    let issued: Vec<_> = run
        .trace
        .iter()
        .filter_map(|r| match r.event {
            TraceKind::Issue { pc } => Some((r.cycle, pc)),
            _ => None,
        })
        .collect();
    assert_eq!(issued, [(1, 0), (4, 32756), (7, 1), (12, 2)]);
    let writes: Vec<_> = run
        .trace
        .iter()
        .filter_map(|r| match &r.event {
            TraceKind::Writeback(_) => Some(r.cycle),
            _ => None,
        })
        .collect();
    assert_eq!(writes, [5, 5, 6, 7, 7, 8, 8]);
    assert_eq!(
        &run.snapshot.contexts[0].bank.registers.scalar[8..13],
        &[0x1111_1111_1111_1111, 0x1111_1111_1111_1111, 0, 7, 0],
    );
}

#[test]
fn direct_mapped_loop_capacity_preserves_one_cycle_back_edges() {
    for syllables in [127, 128, 129] {
        let source = format!(
            "{{movi 1,0,1}}\n{{lc.set 0,1,0}}\nbody:\n{}{{br.cloop @body}}\n{{halt 0,0,0}}",
            "{addi 8,8,1}\n".repeat(syllables - 1),
        );
        let back_edge = (2 + syllables - 1) as u64;
        let run = differential::run_with_checkpoints(
            approved(&source, 0, &[]),
            vec![],
            vec![],
            270,
            &[back_edge + 1],
            |boundary, _, state| {
                if boundary == back_edge + 1 {
                    let bank = &state.contexts[0].bank;
                    assert_eq!(bank.loop_words.len(), (syllables + 1).min(128));
                    assert_eq!(bank.loop_interval, Some((2, 2 + syllables)));
                }
            },
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let cycles = issue_cycles(&run.trace);
        assert!(cycles.iter().copied().eq(1..=(3 + 2 * syllables) as u128));
        assert_eq!(
            run.snapshot.contexts[0].bank.registers.scalar[8],
            (2 * (syllables - 1)) as u64,
        );
        // A 129-word interval aliases its head with its tail. The first
        // back-edge latches the head before the tail fill can evict it.
        // The head refill then evicts the tail before the second traversal reaches it.
        assert_eq!(
            run.snapshot.cores[0].fetch_counts[2],
            match syllables {
                127 | 128 => syllables as u64,
                129 => 128,
                _ => unreachable!(),
            }
        );
    }
}

#[test]
fn full_store_epoch_forwards_and_publishes_in_order_or_aborts() {
    use strata64::v1::execution::AddressSpace::Local;
    let mut prefix = String::from("{movi 8,0,0}\n");
    for _ in 0..16 {
        prefix.push_str("{addi 8,8,1}\n{st.s 8,0,0}\n");
    }
    for (compare, commit) in [("eq", true), ("ltu", false)] {
        let source = format!(
            "{prefix}{{ld.lsw.u 9,0,0; ld.lsd 13,0,0}}\n{{cmp.{compare} 2,0,0}}\n\
             {{(p2) scommit 0,0,0; (p3) sabort 0,0,0}}\n{{nop.n 0,0,15}}\n\
             {{ld.lsd 10,0,0}}\n{{nop.n 0,0,2}}\n{{halt 0,0,0}}",
        );
        let run = differential::run_with_checkpoints(
            approved(&source, 0, &[]),
            vec![seed(Local(0), 0, 99u64.to_le_bytes().to_vec())],
            vec![],
            60,
            &[33, 36],
            |boundary, _, snapshot| {
                let bank = &snapshot.contexts[0].bank;
                if boundary == 33 {
                    let stores = bank.store_epoch.as_ref().unwrap();
                    assert_eq!(stores.len(), 16);
                    for (record, value) in stores.iter().zip(1..=16u64) {
                        assert_eq!(record.bytes, value.to_le_bytes());
                    }
                }
                if boundary == 36 && commit {
                    assert_eq!(bank.commit.as_ref().unwrap().0, 52);
                }
                if (36..52).contains(&boundary) {
                    assert_eq!(&snapshot.memory[0].bytes[..8], &99u64.to_le_bytes());
                }
            },
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let bank = &run.snapshot.contexts[0].bank;
        assert_eq!(
            &bank.registers.scalar[9..11],
            &[16, if commit { 16 } else { 99 }]
        );
        assert_eq!(bank.registers.scalar[13], 16);
        let publications: Vec<_> = run
            .trace
            .iter()
            .filter_map(|t| match &t.event {
                TraceKind::Publication(m) if m.space == Local(0) => {
                    Some((t.cycle, m.bytes.clone()))
                }
                _ => None,
            })
            .collect();
        let expected: Vec<_> = if commit {
            (1..=16u64)
                .map(|value| (52, value.to_le_bytes().to_vec()))
                .collect()
        } else {
            vec![]
        };
        assert_eq!(publications, expected);
    }
    let oversized = format!("{prefix}{{st.s 8,0,0}}\n{{sabort 0,0,0}}\n{{halt 0,0,0}}");
    let image = fixture::state_model_image(&oversized, 0, false, 5);
    let profile = MachineProfile::reference();
    assert!(
        verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .to_string()
        .contains("SSB capacity")
    );
}

#[test]
fn maximum_dma_extent_retains_a_confirmed_prefix_across_error_and_restore() {
    use strata64::v1::execution::{AddressSpace::Dram, RequestOutcome};
    // The maximum is a global-to-global transfer. A local destination would
    // run into the smaller 512 KiB store before reaching the DMA limit.
    let cap = 16u64 * 1024 * 1024;
    let source = "{movi 1,0,0 [262144]; movi 2,0,0 [262144]}\n{dma.copy 1,0,2 [7]}\n{dma.wait 7,0,0}\n{halt 0,0,0}";
    let bytes: Vec<_> = (1..=64).collect();
    let run = differential::run_with_checkpoints(
        approved(source, 0, &[]),
        vec![
            seed(Dram, 0, bytes.clone()),
            seed(Dram, cap, vec![0xa5; 64]),
        ],
        vec![
            chunk(dma_event(3, 7, 1, 1), 32),
            event(
                5,
                request(0, 0, true, 7, 1, 1),
                RequestOutcome::Error { confirmed: 32 },
            ),
        ],
        12,
        &[2, 3, 4],
        |boundary, _, state| {
            let destination = state
                .memory
                .iter()
                .find(|m| m.space == Dram && m.base == cap)
                .unwrap();
            assert_eq!(
                &destination.bytes[..32],
                if boundary < 3 {
                    &[0xa5; 32]
                } else {
                    &bytes[..32]
                }
            );
            assert_eq!(&destination.bytes[32..64], &[0xa5; 32]);
            if boundary == 2 {
                let pending = &state.contexts[0].bank.requests[0];
                assert_eq!(pending.captured[..3], [cap, 0, cap]);
                assert_eq!(pending.key, request(0, 0, true, 7, 1, 1));
            }
        },
    );
    let ExecutionStop::Architectural(fault) = run.stop else {
        panic!("{:?}", run.stop)
    };
    assert_eq!((fault.cause, fault.detected_cycle), (Cause::External, 5));
    let progress = fault.external.unwrap();
    assert_eq!(progress.completed, 32);
    assert!(progress.irreversible);
    assert_eq!(
        run.trace
            .iter()
            .filter(|t| matches!(&t.event, TraceKind::Publication(m) if m.space == Dram))
            .count(),
        1
    );

    // Zero length ignores even two invalid pointers and completes without an event.
    let zero =
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{dma.copy 1,1,0 [7]}\n{dma.wait 7,0,0}\n{halt 0,0,0}";
    let run = differential::run_with_checkpoints(
        approved(zero, 0, &[]),
        vec![],
        vec![],
        8,
        &[2],
        |_, _, _| {},
    );
    assert_eq!(run.stop, ExecutionStop::Halted);
    assert_eq!(issue_cycles(&run.trace), [1, 2, 3, 4]);
    assert!(
        !run.trace
            .iter()
            .any(|r| matches!(r.event, TraceKind::Publication(_)))
    );
}

#[test]
fn all_async_and_dma_tags_survive_restore_until_consuming_waits() {
    use std::fmt::Write;
    use strata64::v1::execution::AddressSpace::Dram;
    let mut source = String::new();
    for tag in 0..16 {
        writeln!(source, "{{ldg.async {tag},0,0}}").unwrap();
    }
    for tag in 0..8 {
        writeln!(source, "{{dma.get 0,0,0 [{tag}]}}").unwrap();
    }
    let full = source.clone();
    for tag in 0..16 {
        writeln!(source, "{{ldg.wait {},{tag},0}}", 8 + tag).unwrap();
    }
    for tag in 0..8 {
        writeln!(source, "{{dma.wait {tag},0,0}}").unwrap();
    }
    source.push_str("{halt 0,0,0}");
    let value = 0x0123_4567_89ab_cdefu64;
    for (mode, allocated, completion) in [(0, 24, 25), (2, 96, 97)] {
        let events = (0..16)
            .map(|tag| response(completion, tag, u128::from(tag) + 1, false))
            .collect();
        let run = differential::run_with_checkpoints(
            approved(&source, mode, &[]),
            vec![seed(Dram, 0, value.to_le_bytes().to_vec())],
            events,
            200,
            &[allocated, allocated + 1],
            |boundary, _, state| {
                if boundary == allocated {
                    let queued = &state.contexts[0].bank.requests;
                    assert_eq!(queued.len(), 24);
                    for (i, pending) in queued.iter().enumerate() {
                        assert_eq!(
                            pending.key,
                            request(0, 0, i >= 16, (i % 16) as u8, 1, i as u128 + 1)
                        );
                        assert_eq!(pending.outcome.is_some(), (16..23).contains(&i));
                    }
                }
            },
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let bank = &run.snapshot.contexts[0].bank;
        assert!(bank.requests.is_empty());
        assert_eq!(&bank.registers.scalar[8..24], &[value; 16]);
        assert_eq!(
            run.trace
                .iter()
                .filter(|t| matches!(t.event, TraceKind::WaitPublication { .. }))
                .count(),
            24
        );
    }
    let profile = MachineProfile::reference();
    for duplicate in ["{ldg.async 0,0,0}", "{dma.get 0,0,0 [0]}"] {
        let source = format!("{full}{duplicate}\n{{halt 0,0,0}}");
        let image = fixture::state_model_image(&source, 0, false, 5);
        let error = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("tag"), "{error}");
    }
}

#[test]
fn rejected_batches_generations_and_installations_leave_live_state_intact() {
    use strata64::v1::cycle::CycleSimulator;
    let source = "{movi 2,0,0 [1]}\n{dma.put 0,0,2 [0]}\n{dma.wait 0,0,0}\n{dma.put 0,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let approval = approved(source, 0, &[42; 64]);
    rejected_external_actions::<CycleSimulator>(&approval, |backend, image| {
        backend.step(image).unwrap().stop
    });
    rejected_external_actions::<Functional>(&approval, |backend, image| {
        backend.step(image).unwrap().stop
    });
}

fn rejected_external_actions<B: Default + strata64::v1::execution::ExecutionBackend>(
    approval: &VerifiedDeployment,
    step: impl Fn(&mut B, &InstalledDeployment) -> Option<ExecutionStop>,
) {
    use strata64::v1::execution::{
        AddressSpace::Dram, ExecutionBinding, Replay, RequestOutcome, Scenario,
    };
    let mut loader = Installer::new(B::default()).unwrap();
    let image = loader.activate(approval.clone()).unwrap();
    let binding = ExecutionBinding::installed(&image);
    let first = chunk(dma_event(3, 0, 1, 1), 32);
    let invalid = event(
        3,
        request(0, 0, true, 0, 1, 1),
        RequestOutcome::Error { confirmed: 33 },
    );
    let scenario = Scenario {
        binding,
        initial_memory: vec![seed(Dram, 0, vec![7; 64])],
        events: vec![first.clone(), invalid],
    };
    let mut replay = Replay::new(&scenario, &image).unwrap();
    replay.start(loader.backend_mut()).unwrap();
    for _ in 0..3 {
        assert!(step(loader.backend_mut(), &image).is_none());
    }
    let before = loader.backend().installation_boundary();
    let snapshot = loader.backend().capture_checkpoint(binding).unwrap().0;
    assert!(replay.external_boundary(loader.backend_mut(), 3).is_err());
    assert_eq!(
        replay.checkpoint(loader.backend()).unwrap().event_cursor(),
        0
    );
    assert!(
        loader
            .backend_mut()
            .apply_external(binding, before.revision, 3, &scenario.events)
            .is_err()
    );
    assert!(loader.activate(approval.clone()).is_err());
    assert!(loader.remove().is_err());
    assert_eq!(loader.backend().installation_boundary(), before);
    assert!(loader.backend().capture_checkpoint(binding).unwrap().0 == snapshot);
    assert_eq!(loader.current().unwrap().identity(), image.identity());
    assert_eq!(
        &snapshot
            .memory
            .iter()
            .find(|m| m.space == Dram)
            .unwrap()
            .bytes[..64],
        &[7; 64],
    );

    let apply = |loader: &mut Installer<B>, cycle, events: &[_]| {
        let revision = loader.backend().installation_boundary().revision;
        loader
            .backend_mut()
            .apply_external(binding, revision, cycle, events)
            .unwrap();
    };
    apply(&mut loader, 3, &[first]);
    assert!(step(loader.backend_mut(), &image).is_none());
    apply(&mut loader, 4, &[dma_event(4, 0, 1, 1)]);
    assert!(step(loader.backend_mut(), &image).is_none());
    // The cycle-4 consuming wait allows the next DMA command to issue at
    // that same boundary, with generation 2 of tag 0.
    let before = loader.backend().installation_boundary();
    let checkpoint = loader.backend().capture_checkpoint(binding).unwrap().0;
    assert_eq!(
        loader.backend().response_slots(binding, 5).unwrap()[0].key,
        request(0, 0, true, 0, 2, 2)
    );
    let stale = dma_event(5, 0, 1, 1);
    assert!(
        loader
            .backend_mut()
            .apply_external(binding, before.revision, 5, &[stale])
            .is_err()
    );
    assert_eq!(loader.backend().installation_boundary(), before);
    assert!(loader.backend().capture_checkpoint(binding).unwrap().0 == checkpoint);
    apply(&mut loader, 5, &[chunk(dma_event(5, 0, 2, 2), 32)]);
    assert!(step(loader.backend_mut(), &image).is_none());
    apply(&mut loader, 6, &[dma_event(6, 0, 2, 2)]);
    assert_eq!(
        step(loader.backend_mut(), &image),
        Some(ExecutionStop::Halted)
    );
    let state = loader.backend().capture_checkpoint(binding).unwrap().0;
    assert_eq!(state.contexts[0].tag_generations[16], 2);
    assert_eq!(
        &state.memory.iter().find(|m| m.space == Dram).unwrap().bytes[..64],
        &[42; 64]
    );
}

#[test]
fn full_mailbox_retains_pending_send_until_head_is_consumed() {
    use std::fmt::Write;
    use strata64::v1::execution::RequestOutcome;
    let send = "{addi 8,8,1}\n{mbox.send 0,0,8}\n";
    let mut source = format!(
        "{}{send}{{mbox.recv 15,0,0}}\n{{ldg.wait 14,0,0}}\n",
        format!("{send}{{ldg.wait 14,0,0}}\n").repeat(16)
    );
    for register in 16..32 {
        writeln!(source, "{{mbox.recv {register},0,0}}").unwrap();
    }
    source.push_str("{halt 0,0,0}");
    let events = (1..=17)
        .map(|generation| {
            event(
                if generation == 17 { 53 } else { 3 * generation },
                request(0, 0, false, 0, generation, generation),
                RequestOutcome::Success(vec![]),
            )
        })
        .collect();
    let run = differential::run_with_checkpoints(
        approved(&source, 0, &[]),
        vec![],
        events,
        80,
        &[49, 51, 53],
        |boundary, _, state| {
            let values: Vec<_> = state.mailboxes.iter().map(|m| m.value).collect();
            match boundary {
                49..=51 => assert_eq!(values, (1..=16).collect::<Vec<_>>()),
                52 => assert_eq!(values, (2..=16).collect::<Vec<_>>()),
                53 => assert_eq!(values, (2..=17).collect::<Vec<_>>()),
                _ => {}
            }
            if boundary == 51 {
                let request = &state.contexts[0].bank.requests[0];
                assert_eq!(request.key.tag.generation, 17);
                assert!(request.outcome.is_none());
            }
        },
    );
    assert_eq!(run.stop, ExecutionStop::Halted);
    assert!(run.snapshot.mailboxes.is_empty());
    assert_eq!(
        &run.snapshot.contexts[0].bank.registers.scalar[15..32],
        (1..=17).collect::<Vec<_>>()
    );
}

#[test]
fn live_native_continuations_block_replacement_and_stale_map_bits_clear() {
    use strata64::v1::cycle::CycleSimulator;
    let live = approved(
        "{br.call @callee}\n{halt 0,0,0}\ncallee:\n{br.ret 0,0,0}",
        0,
        &[],
    );
    let cold = approved(
        "{halt 0,0,0}\n{br.call @callee}\n{halt 0,0,0}\ncallee:\n{br.ret 0,0,0}",
        0,
        &[],
    );
    let replacement = approved("{halt 0,0,0}", 0, &[]);
    reject_live_returns::<CycleSimulator>(&live, &cold, &replacement, |backend, image| {
        backend.step(image).unwrap().stop
    });
    reject_live_returns::<Functional>(&live, &cold, &replacement, |backend, image| {
        backend.step(image).unwrap().stop
    });
}

fn reject_live_returns<B: Default + strata64::v1::execution::ExecutionBackend>(
    live: &VerifiedDeployment,
    cold: &VerifiedDeployment,
    replacement: &VerifiedDeployment,
    step: impl Fn(&mut B, &InstalledDeployment) -> Option<ExecutionStop>,
) {
    use strata64::v1::execution::ExecutionBinding;
    let mut loader = Installer::new(B::default()).unwrap();
    let image = loader.activate(live.clone()).unwrap();
    assert_eq!(image.permissions()[0].return_bitmap[0], 1 << 1);
    for cycle in 0..7 {
        assert!(step(loader.backend_mut(), &image).is_none());
        if [1, 4].contains(&cycle) {
            let boundary = loader.backend().installation_boundary();
            assert!(matches!(
                boundary.contexts[0].continuations,
                strata64::v1::install::Continuations::Unknown
            ));
            let binding = ExecutionBinding::installed(&image);
            let snapshot = loader.backend().capture_checkpoint(binding).unwrap().0;
            assert_eq!(snapshot.contexts[0].pc, if cycle == 1 { 2 } else { 1 });
            assert!(loader.activate(replacement.clone()).is_err());
            assert!(loader.remove().is_err());
            assert_eq!(loader.backend().installation_boundary(), boundary);
            assert!(loader.backend().capture_checkpoint(binding).unwrap().0 == snapshot);
        }
    }
    assert_eq!(
        step(loader.backend_mut(), &image),
        Some(ExecutionStop::Halted)
    );

    // An unissued call leaves a statically permitted continuation in the old
    // bitmap without retaining a live return. Quiescent replacement is legal.
    let mut loader = Installer::new(B::default()).unwrap();
    let image = loader.activate(cold.clone()).unwrap();
    assert_eq!(image.permissions()[0].return_bitmap[0], 1 << 2);
    assert!(step(loader.backend_mut(), &image).is_none());
    assert_eq!(
        step(loader.backend_mut(), &image),
        Some(ExecutionStop::Halted)
    );
    let next = loader.activate(replacement.clone()).unwrap();
    assert_eq!(next.identity().epoch, image.identity().epoch + 1);
    assert_eq!(next.permissions()[0].return_bitmap, vec![0; 1024]);
    assert_eq!(
        next.permissions()[0]
            .bundle_starts
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [0]
    );
    assert!(
        loader
            .backend()
            .capture_checkpoint(ExecutionBinding::installed(&image))
            .is_err()
    );
}
