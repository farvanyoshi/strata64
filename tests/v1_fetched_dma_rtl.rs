#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{
    build_bench, build_bench_in, compare, differential, executable, executable_mode, local,
};
use std::{fmt::Write, fs, process::Command};
use strata64::v1::{
    deployment::ContextId,
    diagnostic::{Cause, TagIdentity, TagKind},
    execution::{
        AddressSpace, EventKind, ExecutionStop, ExternalEvent, MemoryBytes, RequestKey,
        RequestOutcome, TraceKind,
    },
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{CODE_WORDS, FetchProfile, LOCAL_BYTES, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

const FETCH: FetchProfile = FetchProfile::InboundDma;

#[test]
fn fetched_inbound_dma_preserves_debug_visibility_and_feeds_publication_edge() {
    let (work, bench) = build_bench(FETCH);
    let profile = MachineProfile::reference();
    let inputs = work.join("build");
    fs::write(inputs.join("core.local.hex"), "2 cccccccccccccccc\n").unwrap();
    for (first, failed, swap_accesses, budget, stride) in [
        (3, false, false, None, None),
        (6, false, false, None, None),
        (3, true, false, None, None),
        (3, false, true, None, None),
        (3, false, false, Some(6), None),
        (3, false, false, Some(4), None),
        (3, false, false, Some(3), None),
        (3, true, false, Some(4), None),
        (3, false, false, None, Some(24)),
        (3, false, false, Some(4), Some(-24)),
        (3, false, false, None, Some(0)),
    ] {
        let memory = if swap_accesses {
            "{ld.lsb.u 8,1,0; st.lsb 0,4,0}"
        } else {
            "{ld.lsb.u 8,4,0; st.lsb 0,1,0}"
        };
        let (prelude, get, shift, source, rows, row_bytes, last) = if let Some(stride) = stride {
            let source = if stride < 0 { 48 } else { 0 };
            (
                format!(
                    "{{movi 11,0,3; movi 12,0,22}}\n{{movi 13,0,{}; movi 14,0,{source} [0]}}",
                    stride & 63
                ),
                "{dma.get2d 1,14,11 [6752]; movi 4,0,14 [1]}",
                2,
                source,
                3,
                22,
                78,
            )
        } else {
            (
                String::new(),
                "{dma.get 1,0,2 [0]; movi 4,0,13 [1]}",
                0,
                0,
                1,
                65,
                77,
            )
        };
        let first = first + shift;
        let dram = if stride.is_some() {
            (0..96).map(|n| (3 * n + 17) as u8).collect::<Vec<_>>()
        } else {
            [vec![0x12; 32], vec![0x34; 32], vec![0x56]].concat()
        };
        let mut input = vec![];
        for row in 0..rows {
            let base = (source as i64 + row as i64 * stride.unwrap_or(0)) as usize;
            input.extend_from_slice(&dram[base..base + row_bytes]);
        }
        let bytes = executable_mode(
            &format!(
                "{prelude}
                 {{movi 1,0,13; movi 2,0,1 [1]}}
                 {get}
                 {{dma.wait 0,0,0}}
                 {memory}
                 {{nop.n 0,0,2}}
                 {{halt 0,0,0}}"
            ),
            &profile,
            u8::from(budget.is_some()),
            [64, budget.unwrap_or(64), 64, 64],
        );
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        let approval = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap();
        let program = ScalarFetchImage::from_verified_for(&approval, FETCH).unwrap();
        let timing = program.async_timing().unwrap();
        fs::write(
            inputs.join("core.wait.hex"),
            format!(
                "{:x} {:x} {:x} {:x}\n",
                u8::from(timing.timed),
                timing.read_cycles,
                timing.dma_cycles,
                timing.fence_cycles
            ),
        )
        .unwrap();
        let mut image_hex = String::new();
        for word in program.words() {
            writeln!(image_hex, "{word:08x}").unwrap();
        }
        fs::write(inputs.join("core.hex"), image_hex).unwrap();
        fs::write(
            inputs.join("core.targets.hex"),
            "00000000\n".repeat(CODE_WORDS / 32),
        )
        .unwrap();
        let mut wire = String::new();
        let complete = if failed { first + 1 } else { first + 2 };
        let service_done = complete as u128 + 2;
        let deadline = budget.map(|w| (3 + shift) as u128 + u128::from(w));
        let expected_fault = if failed {
            Some(Cause::External)
        } else if deadline.is_some_and(|d| d < service_done) {
            Some(Cause::Deadline)
        } else {
            None
        };
        for (n, chunk) in input.chunks(32).enumerate() {
            if failed && n > 0 {
                break;
            }
            let final_packet = (n + 1) * 32 >= input.len();
            let mut payload = [0; 32];
            payload[..chunk.len()].copy_from_slice(chunk);
            let mut hex = String::new();
            for byte in payload.iter().rev() {
                write!(hex, "{byte:02x}").unwrap();
            }
            // A failed transfer can stage this beat, but it cannot report
            // its payload bytes as a committed prefix in an error response.
            let reply = u8::from(final_packet || failed);
            let error = u8::from(failed);
            let accept_reply = u8::from(final_packet && !failed);
            writeln!(
                wire,
                "{:x} 1 0 1 1 {:x} {hex} {reply} {error} 1 {accept_reply}",
                first + n,
                32 * n,
            )
            .unwrap();
        }
        if failed {
            writeln!(wire, "{complete:x} 1 0 1 0 0 0 1 1 0 1").unwrap();
        }
        fs::write(inputs.join("core.dma.hex"), wire).unwrap();
        let mut command = Command::new("vvp");
        command.current_dir(&work).arg(&bench).args([
            "+native",
            "+all_memory",
            "+seed_memory",
            "+dma_events",
            "+dma_probe_word=2",
            "+dma_probe_value=cccccccccccccccc",
        ]);
        if expected_fault.is_some() {
            command.arg("+fault");
        }
        let rtl = command.output().unwrap();
        let trace = String::from_utf8(rtl.stdout).unwrap();
        assert!(
            rtl.status.success(),
            "{}",
            trace.lines().rev().take(16).collect::<Vec<_>>().join("\n")
        );
        let out = differential::run(
            approval.clone(),
            vec![
                MemoryBytes {
                    space: AddressSpace::Local(0),
                    base: 16,
                    bytes: vec![0xcc; 8],
                },
                MemoryBytes {
                    space: AddressSpace::Dram,
                    base: 0,
                    bytes: dram,
                },
            ],
            vec![ExternalEvent {
                cycle: complete as u128,
                kind: EventKind::Response {
                    request: RequestKey {
                        context: ContextId { core: 0, thread: 0 },
                        tag: TagIdentity {
                            bank: TagKind::Dma,
                            index: 0,
                            generation: 1,
                        },
                        sequence: 1,
                    },
                    outcome: if failed {
                        RequestOutcome::Error { confirmed: 0 }
                    } else {
                        RequestOutcome::Success(vec![])
                    },
                },
            }],
            100,
            |_, _, _| {},
        );
        let mut memory = vec![0u8; LOCAL_BYTES as usize];
        let mut scalar = [0u64; 64];
        let mut issue = vec![];
        let mut dma_bytes = vec![];
        let mut publish_cycle = None;
        let mut cycles = None;
        let mut fault = None;
        let mut requests = vec![];
        let mut geometry = vec![];
        let mut waits = vec![];
        let mut writes = vec![];
        for line in trace.lines() {
            let f: Vec<_> = line.split_ascii_whitespace().collect();
            let n = |i: usize| f[i].parse::<u128>().unwrap();
            match f.first().copied() {
                Some("MEM") => {
                    let start = n(1) as usize * 8;
                    memory[start..start + 8].copy_from_slice(&(n(2) as u64).to_le_bytes());
                }
                Some("REG") => scalar[n(1) as usize] = n(2) as u64,
                Some("ISSUE") => issue.push((n(1), n(2) as usize)),
                Some("DMA_REQUEST") => {
                    requests.push((n(1), n(2), n(3), n(4), n(5), n(6), n(7), n(8), n(9)))
                }
                Some("DMA_GEOMETRY") => {
                    geometry.push((n(1), n(2), n(3), f[4].parse::<i64>().unwrap()))
                }
                Some("DMA_SLICE") => {
                    assert_eq!(n(2) as usize, 13 + dma_bytes.len());
                    for i in 0..n(3) as usize {
                        dma_bytes
                            .push(u8::from_str_radix(&f[4][62 - 2 * i..64 - 2 * i], 16).unwrap());
                    }
                    if n(5) != 0 {
                        publish_cycle = Some(n(1));
                    }
                }
                Some("WAIT_PUBLISH") => waits.push((n(1), n(2))),
                Some("WB") => writes.push((n(1), n(2), n(3), n(4))),
                Some("FAULT_CONTEXT") => fault = Some((n(1) as usize, n(2), n(3), n(4))),
                Some("CYCLES") => cycles = Some(n(1)),
                _ => {}
            }
        }
        let expected_issue: Vec<_> = out
            .trace
            .iter()
            .filter_map(|r| match r.event {
                TraceKind::Issue { pc } => Some((r.cycle, pc)),
                _ => None,
            })
            .collect();
        assert_eq!(issue, expected_issue);
        let expected_waits: Vec<_> = out
            .trace
            .iter()
            .filter_map(|r| match r.event {
                TraceKind::WaitPublication { sequence } => Some((r.cycle, sequence)),
                _ => None,
            })
            .collect();
        assert_eq!(waits, expected_waits);
        let mut expected_writes: Vec<_> = out
            .trace
            .iter()
            .filter_map(|r| match &r.event {
                TraceKind::Writeback(w) => Some((
                    r.cycle,
                    0,
                    u128::from(w.destination.index),
                    u128::from(w.value[0]),
                )),
                _ => None,
            })
            .collect();
        expected_writes.sort_unstable();
        writes.sort_unstable();
        assert_eq!(writes, expected_writes);
        assert_eq!(cycles, Some(out.snapshot.cores[0].cycle));
        let command_cycle = (2 + shift) as u128;
        let command_pc = expected_issue
            .iter()
            .find(|&&(cycle, _)| cycle == command_cycle)
            .unwrap()
            .1;
        assert_eq!(
            requests,
            [(
                command_cycle,
                command_pc as u128,
                0,
                1,
                1,
                source as u128,
                13,
                input.len() as u128,
                1
            )]
        );
        assert_eq!(
            geometry,
            [(
                command_cycle,
                rows as u128,
                row_bytes as u128,
                stride.unwrap_or(0)
            )]
        );
        let context = &out.snapshot.contexts[0];
        let bank = context
            .suspended
            .as_ref()
            .map_or(&context.bank, |s| &s.bank);
        assert_eq!(scalar, bank.registers.scalar);
        let ram = out
            .snapshot
            .memory
            .iter()
            .find(|m| m.space == AddressSpace::Local(0))
            .unwrap();
        assert_eq!(memory, ram.bytes);
        if let Some(cause) = expected_fault {
            assert!(matches!(out.stop, ExecutionStop::Architectural(_)));
            let saved = context.suspended.as_ref().unwrap();
            let record = &saved.fault;
            assert_eq!(
                fault,
                Some((
                    record.pc,
                    record.detected_cycle,
                    record.ready_cycle,
                    cause as u128
                ))
            );
            assert_eq!(record.cause, cause);
            assert_eq!(publish_cycle, None);
            assert!(waits.is_empty());
            if cause == Cause::Deadline {
                assert_eq!(dma_bytes, input[..64]);
            } else {
                assert!(dma_bytes.is_empty());
            }
            if let Some(deadline) = deadline {
                assert_eq!(record.detected_cycle, deadline);
                assert_eq!(saved.wait.as_ref().unwrap().deadline, Some(deadline));
            }
            assert_eq!(&memory[16..24], &[0xcc; 8]);
            assert_eq!(bank.requests.len(), 1);
        } else {
            assert_eq!(out.stop, ExecutionStop::Halted);
            assert_eq!(fault, None);
            let publication = deadline.unwrap_or(service_done);
            assert_eq!(waits, [(publication, 1)]);
            assert_eq!(
                publish_cycle,
                (publication == service_done).then_some(publication)
            );
            assert_eq!(dma_bytes, input);
            let (stored, loaded) = if swap_accesses {
                (last, input[0])
            } else {
                (13, *input.last().unwrap())
            };
            assert_eq!(memory[stored], 0);
            assert_eq!(scalar[8], u64::from(loaded));
        }
    }
    println!(
        "V1_DMA_GET early_and_late=true private_prefix=true final_byte_bypass=true ordered_store=true error_lease=true"
    );
    println!(
        "V1_DMA_TIMED early_hidden=true exact_deadline=true partial_service_hidden_on_timeout=true"
    );
    println!("V1_DMA_2D positive_negative_zero_strides=true packed_publication=true");
}

#[test]
fn fetched_zero_dma_reserves_and_consumes_without_touching_addresses() {
    let (work, bench) = build_bench_in(FETCH, "-zero");
    for command in ["dma.get 1,1,0 [0]", "dma.get2d 1,1,1 [512]"] {
        let bytes = executable(
            &format!("{{movi 1,0,63}}\n{{{command}}}\n{{dma.wait 0,0,0}}\n{{halt 0,0,0}}"),
            &MachineProfile::reference(),
        );
        let out = compare(
            (&work, &bench, FETCH),
            command,
            &bytes,
            None,
            vec![local(0, &[3, 0])],
        );
        assert_eq!(out.snapshot.cores[0].cycle, 5);
        assert!(out.snapshot.contexts[0].bank.requests.is_empty());
    }
}

#[test]
fn two_inbound_tags_overlap_and_reject_out_of_order_completion() {
    let (work, bench) = build_bench_in(FETCH, "-pair");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "{movi 1,0,13; movi 2,0,1 [1]}
         {dma.get 1,0,2 [0]; movi 3,0,0 [2]; movi 7,0,2}
         {movi 4,0,32 [1]; movi 5,0,16}
         {dma.get2d 3,4,7 [2601]; movi 6,0,13 [1]; movi 10,0,0 [3]}
         {dma.wait 0,0,0}
         {ld.lsb.u 8,6,0; dma.get 10,4,5 [0]}
         {dma.wait 1,0,0}
         {ld.lsd 9,3,0}
         {dma.wait 0,0,0}
         {ld.lsd 11,10,0}
         {nop.n 0,0,2}
         {halt 0,0,0}",
        &profile,
    );
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let program = ScalarFetchImage::from_verified_for(&approval, FETCH).unwrap();
    let inputs = work.join("build");
    let mut code = String::new();
    for word in program.words() {
        writeln!(code, "{word:08x}").unwrap();
    }
    fs::write(inputs.join("core.hex"), code).unwrap();
    fs::write(
        inputs.join("core.targets.hex"),
        "00000000\n".repeat(CODE_WORDS / 32),
    )
    .unwrap();
    fs::write(inputs.join("core.wait.hex"), "0 40 40 40\n").unwrap();

    let mut wire = String::new();
    // Ingress may overlap across tags. The attempted d1 response at cycle 5
    // is rejected while the older d0 request is still pending.
    for (cycle, tag, generation, offset, fill, reply, accepted) in [
        (3, 0, 1, 0, 0x12, 0, 0),
        (4, 0, 1, 32, 0x34, 0, 0),
        (5, 1, 1, 0, 0x99, 1, 0),
        (6, 0, 1, 64, 0x56, 1, 1),
        (9, 0, 2, 0, 0x99, 1, 0),
    ] {
        writeln!(
            wire,
            "{cycle:x} 1 {tag:x} {generation:x} 1 {offset:x} {} {reply} 0 1 {accepted}",
            format!("{fill:02x}").repeat(32)
        )
        .unwrap();
    }
    wire.push_str("a 1 1 1 0 0 0 1 0 0 1\nb 1 0 1 0 0 0 1 0 0 0\nc 1 0 2 0 0 0 1 0 0 1\n");
    fs::write(inputs.join("core.dma.hex"), wire).unwrap();
    let hw = Command::new("vvp")
        .current_dir(&work)
        .arg(&bench)
        .args(["+native", "+all_memory", "+dma_events"])
        .output()
        .unwrap();
    let trace = String::from_utf8(hw.stdout).unwrap();
    assert!(
        hw.status.success(),
        "{}",
        trace.lines().rev().take(16).collect::<Vec<_>>().join("\n")
    );

    let mut dram = vec![0; 128];
    dram[..32].fill(0x12);
    dram[32..64].fill(0x34);
    dram[64] = 0x56;
    dram[96..].fill(0x99);
    let response = |cycle, index, generation, sequence| ExternalEvent {
        cycle,
        kind: EventKind::Response {
            request: RequestKey {
                context: ContextId { core: 0, thread: 0 },
                tag: TagIdentity {
                    bank: TagKind::Dma,
                    index,
                    generation,
                },
                sequence,
            },
            outcome: RequestOutcome::Success(vec![]),
        },
    };
    let out = differential::run(
        approval,
        vec![MemoryBytes {
            space: AddressSpace::Dram,
            base: 0,
            bytes: dram,
        }],
        vec![
            response(6, 0, 1, 1),
            response(10, 1, 1, 2),
            response(12, 0, 2, 3),
        ],
        100,
        |_, _, _| {},
    );
    assert_eq!(out.stop, ExecutionStop::Halted);
    let local = out
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    let mut actual = vec![0u8; LOCAL_BYTES as usize];
    let mut issue = vec![];
    let mut waits = vec![];
    let mut scalar = [0u64; 64];
    let mut requests = vec![];
    let mut cycles = None;
    for line in trace.lines() {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let n = |i: usize| fields[i].parse::<u128>().unwrap();
        match fields.first().copied() {
            Some("MEM") => {
                let base = n(1) as usize * 8;
                actual[base..base + 8].copy_from_slice(&(n(2) as u64).to_le_bytes());
            }
            Some("REG") => scalar[n(1) as usize] = n(2) as u64,
            Some("ISSUE") => issue.push((n(1), n(2) as usize)),
            Some("WAIT_PUBLISH") => waits.push((n(1), n(2))),
            Some("DMA_REQUEST") => requests.push((n(1), n(3), n(4), n(5))),
            Some("CYCLES") => cycles = Some(n(1)),
            _ => {}
        }
    }
    assert_eq!(actual, local.bytes);
    assert_eq!(scalar, out.snapshot.contexts[0].bank.registers.scalar);
    assert_eq!(
        (scalar[8], scalar[9], scalar[11]),
        (0x56, 0x9999999999999999, 0x9999999999999999)
    );
    assert_eq!(requests, [(2, 0, 1, 1), (4, 1, 1, 2), (8, 0, 2, 3)]);
    assert_eq!(waits, [(8, 1), (10, 2), (12, 3)]);
    assert_eq!(cycles, Some(out.snapshot.cores[0].cycle));
    assert_eq!(
        issue,
        out.trace
            .iter()
            .filter_map(|record| match record.event {
                TraceKind::Issue { pc } => Some((record.cycle, pc)),
                _ => None,
            })
            .collect::<Vec<_>>()
    );
    println!(
        "V1_DMA_TWO_TAGS concurrent_leases=true same_cycle_reuse=true ordered_responses=true stale_rejected=true"
    );
}

#[test]
fn fetched_2d_dma_rejects_invalid_geometry_before_reserving_a_tag() {
    let (work, bench) = build_bench_in(FETCH, "-geometry-fault");
    let profile = MachineProfile::reference();
    for (name, addresses, bad_address) in [
        (
            "final row crosses DRAM end",
            "{movi 1,0,13; movi 2,0,24 [16777215]}",
            1073741784,
        ),
        (
            "packed output crosses local-store end",
            "{movi 1,0,56 [8191]; movi 2,0,3}",
            524280,
        ),
    ] {
        let bytes = executable(
            &format!(
                "{addresses}\n{{movi 3,0,2; movi 4,0,22}}\n{{movi 5,0,24}}\n\
                 {{dma.get2d 1,2,3 [2592]; movi 8,0,7}}\n{{dma.wait 0,0,0}}\n{{halt 0,0,0}}"
            ),
            &profile,
        );
        let out = compare(
            (&work, &bench, FETCH),
            name,
            &bytes,
            Some(Cause::Data),
            vec![],
        );
        let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
        assert_eq!(saved.fault.bad_address, Some(bad_address), "{name}");
        assert!(saved.bank.requests.is_empty(), "{name}");
        assert_eq!(saved.bank.registers.scalar[8], 0, "{name}");
    }
}

#[test]
fn verifier_rejects_unbounded_2d_dma_geometry_before_loading() {
    let profile = MachineProfile::reference();
    for (shape, obligation) in [
        ("{movi 3,0,2; movi 4,0,8}", "DMA 2D endpoints"),
        ("{movi 3,0,1 [8]; movi 4,0,0 [512]}", "DMA geometry"),
    ] {
        let bytes = executable(
            &format!(
                "{{movi 1,0,13; movi 2,0,3}}\n{shape}\n{{movi 5,0,40}}\n\
                 {{dma.get2d 1,2,3 [2592]}}\n{{dma.wait 0,0,0}}\n{{halt 0,0,0}}"
            ),
            &profile,
        );
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        let error = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap_err();
        assert_eq!(error.obligation, obligation);
    }
}
