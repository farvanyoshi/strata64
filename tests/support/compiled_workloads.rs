use super::*;
use std::{collections::BTreeMap, fs, path::Path};
use strata64::v1::{
    Opcode,
    execution::{ExecutionBackend, ExecutionBinding, Scenario},
    install::{InstallationBackend, Installer},
};

const BUDGET: u64 = 6000;
use AddressSpace::{Dram, Local};

fn words(address: u64, values: &[u64]) -> MemoryBytes {
    seed(
        Local(0),
        address,
        values.iter().flat_map(|v| v.to_le_bytes()).collect(),
    )
}

#[derive(Default)]
enum Requests {
    #[default]
    None,
    Dma {
        bytes: u64,
        delay: u128,
    },
    DoubleBuffer,
    Chase {
        loads: usize,
        delay: u128,
    },
}

#[derive(Default)]
struct Case {
    name: String,
    initial: Vec<MemoryBytes>,
    expected: Vec<MemoryBytes>,
    result: u64,
    fault: Option<Cause>,
    ops: Vec<(&'static str, u64)>,
    requests: Requests,
}

fn cases(kernel: &str) -> Vec<Case> {
    let canary = |base, len| seed(Local(0), base, vec![0xa5; len]);
    match kernel {
        "dot" => [0, 5, 8, 31]
            .into_iter()
            .map(|n| {
                let a: Vec<_> = (0..32).map(|i| ((i * 3 % 11) - 5) as f32).collect();
                let b: Vec<_> = (0..32).map(|i| ((i * 7 % 13) - 6) as f32).collect();
                // All products and sums are exactly representable, including
                // the lane accumulators, balanced reduction and scalar tail.
                let sum = (0..n).fold(0.0, |total, i| total + a[i] * b[i]);
                let mut output = sum.to_le_bytes().to_vec();
                output.extend([0xa5; 4]);
                let fp_bytes = |v: Vec<f32>| v.iter().flat_map(|x| x.to_le_bytes()).collect();
                Case {
                    name: format!("terms-{n}"),
                    initial: vec![
                        words(0x4000, &[n as u64]),
                        seed(Local(0), 0x4100, fp_bytes(a)),
                        seed(Local(0), 0x4200, fp_bytes(b)),
                        canary(0x4400, 8),
                    ],
                    expected: vec![seed(Local(0), 0x4400, output)],
                    result: u64::from(sum.to_bits()),
                    ops: vec![
                        ("vfma", n as u64 / 8),
                        ("vred.add", 1),
                        ("fma", n as u64 % 8),
                    ],
                    ..Case::default()
                }
            })
            .collect(),
        "matmul" => [(0, 3), (1, 0), (2, 3), (3, 3)]
            .into_iter()
            .map(|(rows, depth)| {
                let a: Vec<_> = (0..12i32).map(|i| i % 9 - 4).collect();
                let b: Vec<_> = (0..48i32).map(|i| i * 7 % 17 - 8).collect();
                let mut output = vec![0xa5; 192];
                for i in 0..rows {
                    for j in 0..10 {
                        let sum: i32 = (0..depth).map(|k| a[i * 4 + k] * b[k * 16 + j]).sum();
                        let index = i * 64 + j * 4;
                        output[index..index + 4].copy_from_slice(&sum.to_le_bytes());
                    }
                }
                let i32_bytes = |v: Vec<i32>| v.iter().flat_map(|x| x.to_le_bytes()).collect();
                Case {
                    name: format!("rows-{rows}-depth-{depth}"),
                    initial: vec![
                        words(0x5000, &[rows as u64, depth as u64]),
                        seed(Local(0), 0x5100, i32_bytes(a)),
                        seed(Local(0), 0x5200, i32_bytes(b)),
                        canary(0x5500, 192),
                    ],
                    expected: vec![seed(Local(0), 0x5500, output)],
                    result: rows as u64,
                    ops: vec![("vfma", (rows * 2 * depth) as u64)],
                    ..Case::default()
                }
            })
            .collect(),
        "varint" => {
            let good = hex("00e58e26ac02ffffffffffffffffff018000");
            let expected = [(0, 1), (624485, 3), (300, 2), (u64::MAX, 10), (0, 2)];
            [
                ("empty", vec![], &expected[..0], 0, None, 0),
                ("mixed", good, &expected[..], 5, None, 5),
                ("truncated", vec![0x80], &expected[..0], u64::MAX, None, 1),
                (
                    "overflow",
                    vec![0xff; 10],
                    &expected[..0],
                    0,
                    Some(Cause::Varint),
                    1,
                ),
            ]
            .into_iter()
            .map(|(name, mut input, records, result, fault, checks)| {
                let mut output: Vec<_> = records
                    .iter()
                    .flat_map(|(v, n): &(u64, u64)| [v.to_le_bytes(), n.to_le_bytes()].concat())
                    .collect();
                output.resize(128, 0xa5);
                let header = words(0x6000, &[input.len() as u64]);
                input.resize(128, 0);
                Case {
                    name: name.into(),
                    initial: vec![header, seed(Local(0), 0x6100, input), canary(0x6200, 128)],
                    expected: vec![seed(Local(0), 0x6200, output)],
                    result,
                    fault,
                    // A faulting issue need not emit an ordinary issue record.
                    ops: if fault.is_none() {
                        vec![("varint.len", checks), ("varint.d", records.len() as u64)]
                    } else {
                        vec![]
                    },
                    ..Case::default()
                }
            })
            .collect()
        }
        "crc" => [0, 7, 8, 9, 15]
            .into_iter()
            .map(|n| {
                let input = b"123456789abcdef".to_vec();
                Case {
                    name: format!("bytes-{n}"),
                    result: u64::from(crc32c_expected(&input[..n])),
                    initial: vec![words(0x7000, &[n as u64]), seed(Local(0), 0x7100, input)],
                    ops: vec![("crc32c", u64::from(n >= 8))],
                    ..Case::default()
                }
            })
            .collect(),
        "aes" => [0, 1, 2]
            .into_iter()
            .map(|blocks| {
                let (input, mut output, keys) = aes_known_answer();
                output.truncate(16 * blocks);
                output.resize(40, 0xa5);
                Case {
                    name: format!("blocks-{blocks}"),
                    initial: vec![
                        words(0x7200, &[blocks as u64]),
                        seed(Local(0), 0x7300, input),
                        seed(Local(0), 0x7500, keys),
                        canary(0x7800, 40),
                    ],
                    expected: vec![seed(Local(0), 0x7800, output)],
                    result: blocks as u64,
                    ops: vec![
                        ("aesenc", if blocks == 0 { 0 } else { 9 }),
                        ("aesenclast", u64::from(blocks != 0)),
                    ],
                    ..Case::default()
                }
            })
            .collect(),
        "dma_copy" => [(0, 32, 0, 2), (1, 32, 96, 3), (2, 512, 96, 8)]
            .into_iter()
            .map(|(mode, dest, count, delay)| {
                let data: Vec<_> = (0..640).map(|i| (i * 13 + i / 5) as u8).collect();
                let mut expected = data.clone();
                expected.copy_within(..count, dest);
                Case {
                    name: format!("mode-{mode}"),
                    initial: vec![words(0x8000, &[mode]), seed(Dram, 512, data)],
                    expected: vec![seed(Dram, 512, expected)],
                    result: mode,
                    ops: vec![("dma.copy", 1), ("dma.wait", 1)],
                    requests: Requests::Dma {
                        bytes: count as u64,
                        delay,
                    },
                    ..Case::default()
                }
            })
            .collect(),
        "pointer_chase" => [(0u64, 7, 2), (8, 7, 3), (24, 3, 8), (24, 0, 3)]
            .into_iter()
            .map(|(initial, limit, delay)| {
                let graph = [0u64, 32, 0, 40, 16, 24, 0, 0];
                let (mut ptr, mut digest, mut loads) = (initial, 0, 0);
                for _ in 0..limit {
                    if ptr == 0 {
                        break;
                    }
                    digest ^= ptr;
                    ptr = graph[ptr as usize / 8];
                    loads += 1;
                }
                Case {
                    name: format!("start-{initial}-limit-{limit}"),
                    initial: vec![
                        words(0x9000, &[initial, limit]),
                        seed(
                            Dram,
                            0,
                            graph.iter().flat_map(|v| v.to_le_bytes()).collect(),
                        ),
                    ],
                    result: digest,
                    ops: vec![("ldg.async", loads as u64), ("ldg.wait", loads as u64)],
                    requests: Requests::Chase { loads, delay },
                    ..Case::default()
                }
            })
            .collect(),
        "dma_matrix" => [false, true]
            .into_iter()
            .map(|enabled| {
                let left = [2i32, -3];
                let right: Vec<i32> = (0..20).map(|i| i % 7 - 3).collect();
                let mut packed = vec![];
                for tile in 0..2 {
                    for k in 0..2 {
                        for lane in 0..8 {
                            let col = tile * 8 + lane;
                            let value = if col < 10 { right[10 * k + col] } else { 0 };
                            packed.extend(value.to_le_bytes());
                        }
                    }
                }
                let mut expected = vec![0xa5; 64];
                if enabled {
                    for col in 0..10 {
                        let sum = (0..2).map(|k| left[k] * right[10 * k + col]).sum::<i32>();
                        let out = 4 * col;
                        expected[out..out + 4].copy_from_slice(&sum.to_le_bytes());
                    }
                }
                Case {
                    name: if enabled { "two-tiles" } else { "empty" }.into(),
                    initial: vec![
                        words(0x5000, &[u64::from(enabled)]),
                        seed(
                            Local(0),
                            0x5100,
                            left.iter().flat_map(|v| v.to_le_bytes()).collect(),
                        ),
                        seed(Dram, 512, packed),
                        canary(0x5500, 64),
                    ],
                    expected: vec![seed(Local(0), 0x5500, expected)],
                    result: if enabled { 2 } else { 0 },
                    ops: vec![
                        ("dma.get", 2 * u64::from(enabled)),
                        ("dma.wait", 2 * u64::from(enabled)),
                        ("vfma", 4 * u64::from(enabled)),
                    ],
                    requests: if enabled {
                        Requests::DoubleBuffer
                    } else {
                        Requests::None
                    },
                    ..Case::default()
                }
            })
            .collect(),
        _ => panic!("unknown workload {kernel}"),
    }
}

// Use a probe to place externally controlled delays relative to actual compiled
// issue PCs. Both restarted engines receive that exact immutable event stream.
// The request counts and output bytes are checked by the separate host oracles.
fn schedule(
    approval: &VerifiedDeployment,
    case: &Case,
    instructions: &BTreeMap<usize, strata64::v1::Bundle>,
) -> (Vec<ExternalEvent>, Vec<u64>) {
    if matches!(case.requests, Requests::None) {
        return (vec![], vec![]);
    }
    let mut probe = Installer::new(strata64::v1::cycle::CycleSimulator::default()).unwrap();
    let installed = probe.activate(approval.clone()).unwrap();
    let binding = ExecutionBinding::installed(&installed);
    let scenario = Scenario {
        binding,
        initial_memory: case.initial.clone(),
        events: vec![],
    };
    strata64::v1::execution::Replay::new(&scenario, &installed)
        .unwrap()
        .start(probe.backend_mut())
        .unwrap();
    let mut events: Vec<ExternalEvent> = vec![];
    let mut checkpoints = vec![];
    let mut sequence = 0;
    for cycle in 0..u128::from(BUDGET) {
        if let Some(event) = events.iter().find(|e| e.cycle == cycle) {
            let revision = probe.backend().installation_boundary().revision;
            probe
                .backend_mut()
                .apply_external(binding, revision, cycle, std::slice::from_ref(event))
                .unwrap();
        }
        let boundary = probe.backend_mut().step(&installed).unwrap();
        for record in boundary.trace {
            if let TraceKind::Issue { pc } = record.event {
                assert_eq!(record.cycle, cycle);
                for instruction in &instructions[&pc].instructions {
                    match (&case.requests, instruction.opcode) {
                        (Requests::Dma { bytes, delay }, Opcode::DmaCopy) => {
                            sequence += 1;
                            if *bytes != 0 {
                                let key = request(true, 0, sequence, sequence);
                                let mut at = cycle + delay;
                                for confirmed in (32..*bytes).step_by(32) {
                                    events.push(ExternalEvent {
                                        cycle: at,
                                        kind: EventKind::Progress {
                                            request: key,
                                            confirmed,
                                        },
                                    });
                                    at += delay;
                                }
                                checkpoints.push((cycle + delay) as u64);
                                events.push(success(at, key));
                            }
                        }
                        (Requests::DoubleBuffer, Opcode::DmaGet) => {
                            let tag = instruction.extensions[0] as u8 & 7;
                            assert_eq!(u128::from(tag), sequence);
                            sequence += 1;
                            let key = request(true, tag, sequence, 1);
                            let mut response = cycle + if tag == 0 { 18 } else { 80 };
                            while events.iter().any(|event| event.cycle == response) {
                                response += 1;
                            }
                            events.push(success(response, key));
                            if tag == 1 {
                                checkpoints.push(cycle as u64);
                            }
                        }
                        (Requests::Chase { delay, .. }, Opcode::LdgAsync) => {
                            sequence += 1;
                            if sequence == 1 {
                                checkpoints.push((cycle + 1) as u64);
                            }
                            events.push(success(
                                cycle + delay,
                                request(false, 0, sequence, sequence),
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Some(stop) = boundary.stop {
            assert_eq!(stop, ExecutionStop::Halted);
            let expected = match case.requests {
                Requests::Chase { loads, .. } => loads as u128,
                Requests::Dma { .. } => 1,
                Requests::DoubleBuffer => 2,
                Requests::None => unreachable!(),
            };
            assert_eq!(sequence, expected);
            assert!(events.iter().all(|e| e.cycle < cycle));
            events.sort_by_key(|event| event.cycle);
            return (events, checkpoints);
        }
    }
    panic!("{} probe exhausted its budget", case.name);
}

#[test]
#[ignore = "scripts/test_v1_workload_compiler.py supplies compiled V1 executables"]
fn compiled_reference_workloads() {
    run_compiled_workloads(&[
        "dot",
        "matmul",
        "varint",
        "crc",
        "aes",
        "dma_copy",
        "pointer_chase",
    ]);
}

#[test]
#[ignore = "scripts/test_v1_dma_matrix.py supplies compiled V1 executables"]
fn compiled_dma_matrix() {
    run_compiled_workloads(&["dma_matrix"]);
}

fn run_compiled_workloads(kernels: &[&str]) {
    let directory = std::env::var_os("STRATA_V1_WORKLOAD_DIR").unwrap();
    let profile = MachineProfile::reference();
    for &kernel in kernels {
        for language in ["c", "rs"] {
            let bytes =
                fs::read(Path::new(&directory).join(format!("{kernel}-{language}.elf"))).unwrap();
            let image = InspectedImage::parse(&bytes, &profile).unwrap();
            let approval = verify_v1(
                &AnalysisInputs::new(&image, &profile).unwrap(),
                &Default::default(),
            )
            .unwrap();
            let program = image.structure().bundles();
            for case in cases(kernel) {
                let label = format!("{kernel}-{language}-{}", case.name);
                let (events, checkpoints) = schedule(&approval, &case, program);
                let external_events = events.len();
                let run = differential::run_with_checkpoints(
                    approval.clone(),
                    case.initial,
                    events,
                    BUDGET,
                    &checkpoints,
                    |_, _, _| {},
                );
                if matches!(case.requests, Requests::DoubleBuffer) {
                    let waits: Vec<_> = run
                        .trace
                        .iter()
                        .filter_map(|r| {
                            matches!(r.event, TraceKind::WaitPublication { .. }).then_some(r.cycle)
                        })
                        .collect();
                    let response = run
                        .trace
                        .iter()
                        .find_map(|r| match &r.event {
                            TraceKind::External(ExternalEvent {
                                kind: EventKind::Response { request, .. },
                                ..
                            }) if request.tag.index == 1 => Some(r.cycle),
                            _ => None,
                        })
                        .unwrap();
                    assert_eq!(waits.len(), 2);
                    assert!(waits[0] < response && response <= waits[1]);
                    assert!(
                        run.trace
                            .iter()
                            .any(|r| matches!(r.event,TraceKind::Issue {pc}
                        if program[&pc].instructions.iter().any(|inst| inst.opcode == Opcode::Vfma))
                                && r.cycle > waits[0]
                                && r.cycle < response),
                        "{label} executed a MAC with the next tile in flight"
                    );
                }
                match &run.stop {
                    ExecutionStop::Halted => {
                        assert_eq!(case.fault, None, "{label}");
                        assert_eq!(
                            run.snapshot.contexts[0].bank.registers.scalar[8], case.result,
                            "{label}"
                        );
                    }
                    ExecutionStop::Architectural(fault) => {
                        assert_eq!(Some(fault.cause), case.fault, "{label}: {fault:?}")
                    }
                    other => panic!("{label}: {other:?}"),
                }
                for expected in &case.expected {
                    let bytes = run
                        .snapshot
                        .memory
                        .iter()
                        .find_map(|region| {
                            if region.space != expected.space {
                                return None;
                            }
                            let offset =
                                usize::try_from(expected.base.checked_sub(region.base)?).ok()?;
                            region
                                .bytes
                                .get(offset..offset.checked_add(expected.bytes.len())?)
                        })
                        .unwrap();
                    assert_eq!(
                        bytes, expected.bytes,
                        "{label} {:?} {:#x}",
                        expected.space, expected.base
                    );
                }
                let mut issued = BTreeMap::<&str, u64>::new();
                let mut bundles = 0;
                let mut published_bytes = 0;
                for item in &run.trace {
                    match &item.event {
                        TraceKind::Issue { pc } => {
                            bundles += 1;
                            for i in &program[pc].instructions {
                                *issued.entry(i.opcode.spec().name).or_default() += 1;
                            }
                        }
                        TraceKind::Publication(memory) => published_bytes += memory.bytes.len(),
                        _ => {}
                    }
                }
                for (op, count) in case.ops {
                    assert_eq!(issued.get(op).copied().unwrap_or(0), count, "{label} {op}");
                }
                let cycles = run.snapshot.cores[0].cycle;
                let code_words = program.values().map(|b| b.end - b.pc).sum::<usize>();
                let operations = issued.values().sum::<u64>();
                let opcodes = issued
                    .iter()
                    .map(|(op, n)| format!(r#""{op}":{n}"#))
                    .collect::<Vec<_>>()
                    .join(",");
                let fault = case.fault.map_or("null".into(), |f| format!(r#""{f:?}""#));
                println!(
                    concat!(
                        "COMPILED_WORKLOAD {} ",
                        "{{\"cycles\":{},\"bundles\":{},\"code_bytes\":{},\"issued_operations\":{},",
                        "\"opcodes\":{{{}}},\"published_bytes\":{},\"external_events\":{},",
                        "\"checkpoints\":{:?},\"fault\":{}}}"
                    ),
                    label,
                    cycles,
                    bundles,
                    code_words * 4,
                    operations,
                    opcodes,
                    published_bytes,
                    external_events,
                    checkpoints,
                    fault
                );
            }
        }
    }
}
