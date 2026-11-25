#[path = "support/v1_differential.rs"]
mod differential;

use strata64::v1::{
    Bank, Opcode,
    execution::{AddressSpace, ExecutionStop, MemoryBytes, TraceKind},
    image::InspectedImage,
    profile::MachineProfile,
    verify::{inputs::AnalysisInputs, verify_v1},
};

fn local(base: u64, bytes: Vec<u8>) -> MemoryBytes {
    MemoryBytes {
        space: AddressSpace::Local(0),
        base,
        bytes,
    }
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn f32_bits(value: f32) -> u32 {
    if value.is_nan() {
        0x7fc0_0000
    } else {
        value.to_bits()
    }
}

#[test]
#[ignore = "scripts/test_v1_loop_opt.py supplies compiled images"]
fn binary32() {
    let dir = std::path::PathBuf::from(std::env::var_os("STRATA_V1_LOOP_FIXTURES").unwrap());
    let profile = MachineProfile::reference();
    let samples = [
        0x0000_0000,
        0x8000_0000,
        0x0000_0001,
        0x0080_0000,
        0x7f80_0000,
        0x7fc0_0100,
        0x3f80_0001,
        0x4b80_0000,
        0xcb80_0000,
        0x3f80_0000,
        0x7f7f_ffff,
        0xbf80_0000,
    ];
    for lang in ["c", "rs"] {
        for (kernel, scalar_op, vector_op, destination) in [
            ("map_add", Opcode::Fadd, Opcode::Vadd, Some(0x4400)),
            ("map_sub", Opcode::Fsub, Opcode::Vsub, Some(0x4400)),
            ("map_mul", Opcode::Fmul, Opcode::Vmul, Some(0x4400)),
            ("dot", Opcode::Fmul, Opcode::Vmul, None),
            ("misaligned", Opcode::Fmul, Opcode::Vmul, Some(0x4404)),
            ("overlap", Opcode::Fmul, Opcode::Vmul, Some(0x4120)),
        ] {
            let mut baseline_cycles = 0;
            for mode in ["off", "vector"] {
                let bytes = std::fs::read(dir.join(format!("{kernel}-{lang}-{mode}.elf"))).unwrap();
                let image = InspectedImage::parse(&bytes, &profile).unwrap();
                let approval = verify_v1(
                    &AnalysisInputs::new(&image, &profile).unwrap(),
                    &Default::default(),
                )
                .unwrap();
                let optimized = mode == "vector" && !matches!(kernel, "misaligned" | "overlap");
                let bundles = image.structure().bundles();
                let code_bytes = bundles.values().map(|b| b.end - b.pc).sum::<usize>() * 4;
                let lengths = [0usize, 1, 7, 8, 9, 15, 16, 17, 24, 31]
                    .into_iter()
                    .map(|n| (n, false));
                let rounding = [(16, true), (17, true)]
                    .into_iter()
                    .filter(|_| kernel == "dot");
                for (n, finite) in lengths.chain(rounding) {
                    let finite_values = [
                        16_777_216.0f32,
                        1.0,
                        -16_777_216.0,
                        -2.0,
                        1.5,
                        0.125,
                        4.0,
                        -3.0,
                    ];
                    let mut a: Vec<_> = (0..40)
                        .map(|i| {
                            if finite {
                                finite_values[i % finite_values.len()].to_bits()
                            } else {
                                samples[i % samples.len()]
                            }
                        })
                        .collect();
                    let b: Vec<_> = (0..32)
                        .map(|i| {
                            if finite {
                                1.0f32.to_bits()
                            } else {
                                samples[(i * 5 + 3) % samples.len()]
                            }
                        })
                        .collect();
                    let canary = vec![0xa5; 136];
                    let seeds = vec![
                        local(0x4000, (n as u64).to_le_bytes().to_vec()),
                        local(0x4100, words(&a)),
                        local(0x4200, words(&b)),
                        local(0x4400, canary.clone()),
                    ];
                    let mut output = canary;
                    let mut sum = 0.0f32;
                    for i in 0..n {
                        let (x, y) = (f32::from_bits(a[i]), f32::from_bits(b[i]));
                        let value = f32_bits(match kernel {
                            "map_add" => x + y,
                            "map_sub" => x - y,
                            _ => x * y,
                        });
                        match destination {
                            None => sum += f32::from_bits(value),
                            Some(0x4120) => a[i + 8] = value,
                            Some(base) => {
                                let start = (base - 0x4400) as usize + 4 * i;
                                output[start..start + 4].copy_from_slice(&value.to_le_bytes());
                            }
                        }
                    }
                    let run =
                        differential::run(approval.clone(), seeds, vec![], 5000, |_, _, _| {});
                    assert_eq!(
                        run.stop,
                        ExecutionStop::Halted,
                        "{kernel} {lang} {mode} {n}"
                    );
                    let expected = if destination.is_none() {
                        f32_bits(sum) as u64
                    } else {
                        n as u64
                    };
                    assert_eq!(run.snapshot.contexts[0].bank.registers.scalar[8], expected);
                    let mem = &run
                        .snapshot
                        .memory
                        .iter()
                        .find(|m| m.space == AddressSpace::Local(0))
                        .unwrap()
                        .bytes;
                    assert_eq!(&mem[0x4100..0x41a0], words(&a));
                    assert_eq!(&mem[0x4400..0x4488], output);
                    let ops: Vec<_> = run
                        .trace
                        .iter()
                        .filter_map(|record| match record.event {
                            TraceKind::Issue { pc } => bundles.get(&pc),
                            _ => None,
                        })
                        .flat_map(|b| b.instructions.iter().map(|i| i.opcode))
                        .collect();
                    assert_eq!(
                        ops.iter().filter(|&&op| op == vector_op).count(),
                        if optimized { n / 8 } else { 0 },
                        "{kernel} {lang} {mode} {n}"
                    );
                    assert_eq!(
                        ops.iter().filter(|&&op| op == scalar_op).count(),
                        if optimized { n % 8 } else { n },
                        "{kernel} {lang} {mode} {n}"
                    );
                    if n == 24 {
                        let cycles = run.snapshot.cores[0].cycle;
                        if mode == "off" {
                            baseline_cycles = cycles;
                        } else if kernel == "map_mul" {
                            assert!(
                                cycles < baseline_cycles,
                                "{lang}: {cycles} vs {baseline_cycles}"
                            );
                        }
                        let frame_floor = run
                            .trace
                            .iter()
                            .filter_map(|item| match &item.event {
                                TraceKind::Writeback(w)
                                    if w.destination.bank == Bank::Scalar
                                        && w.destination.index == 7 =>
                                {
                                    Some(w.value[0])
                                }
                                _ => None,
                            })
                            .min()
                            .unwrap();
                        println!(
                            "V1_LOOP_METRIC {kernel}-{lang}-{mode} {{\"cycles\":{cycles},\"code_bytes\":{code_bytes},\"frame_bytes\":{}}}",
                            496 * 1024 - frame_floor
                        );
                    }
                }
            }
        }
    }
}

use std::collections::BTreeMap;
use strata64::v1::{
    Bundle,
    cycle::CycleSimulator,
    deployment::ContextId,
    diagnostic::{Cause, TagIdentity, TagKind},
    execution::{
        EventKind, ExecutionBackend, ExecutionBinding, ExternalEvent, Replay, RequestKey,
        RequestOutcome, Scenario,
    },
    install::{InstallationBackend, Installer},
    verify::VerifiedDeployment,
};

struct MatrixIssue {
    cycle: u128,
    transfer: Option<[u64; 5]>,
}

struct MatrixSchedule {
    events: Vec<ExternalEvent>,
    checkpoints: Vec<u64>,
    issues: Vec<MatrixIssue>,
}

fn matrix_events(
    approval: &VerifiedDeployment,
    bundles: &BTreeMap<usize, Bundle>,
    initial: &[MemoryBytes],
    delay: u128,
    fail: bool,
) -> MatrixSchedule {
    let mut probe = Installer::new(CycleSimulator::default()).unwrap();
    let handle = probe.activate(approval.clone()).unwrap();
    let binding = ExecutionBinding::installed(&handle);
    let scenario = Scenario {
        binding,
        initial_memory: initial.to_vec(),
        events: vec![],
    };
    Replay::new(&scenario, &handle)
        .unwrap()
        .start(probe.backend_mut())
        .unwrap();
    let mut events: Vec<ExternalEvent> = vec![];
    let mut checkpoints = vec![];
    let mut issues = vec![];
    let mut consumed = vec![];
    let mut generations = [0; 8];
    for cycle in 0..20000 {
        if let Some(event) = events.iter().find(|event| event.cycle == cycle) {
            let revision = probe.backend().installation_boundary().revision;
            probe
                .backend_mut()
                .apply_external(binding, revision, cycle, std::slice::from_ref(event))
                .unwrap();
        }
        let boundary = probe.backend_mut().step(&handle).unwrap();
        for item in boundary.trace {
            if let TraceKind::WaitPublication { sequence } = item.event {
                consumed.push(sequence);
            }
            let TraceKind::Issue { pc } = item.event else {
                continue;
            };
            for i in &bundles[&pc].instructions {
                if !matches!(
                    i.opcode,
                    Opcode::DmaGet | Opcode::DmaGet2d | Opcode::LdgAsync
                ) {
                    continue;
                }
                let dma = i.opcode != Opcode::LdgAsync;
                let tag = if dma { (i.extensions[0] & 7) as u8 } else { 0 };
                generations[tag as usize] += 1;
                let sequence = issues.len() as u128 + 1;
                if dma {
                    assert_eq!(tag, ((sequence - 1) % 2) as u8);
                    if sequence == 3 {
                        assert!(consumed.contains(&1), "d0 reused before consumption");
                    }
                }
                let request = RequestKey {
                    context: ContextId { core: 0, thread: 0 },
                    tag: TagIdentity {
                        bank: if dma { TagKind::Dma } else { TagKind::Async },
                        index: tag,
                        generation: generations[tag as usize],
                    },
                    sequence,
                };
                let transfer = dma.then(|| {
                    let snapshot = probe.backend().snapshot(&handle).unwrap();
                    let saved = snapshot.contexts[0]
                        .bank
                        .requests
                        .iter()
                        .find(|record| record.key == request)
                        .unwrap();
                    assert_eq!(saved.opcode, i.opcode);
                    assert_eq!(saved.leases.len(), 1);
                    assert_eq!(saved.leases[0].space, AddressSpace::Local(0));
                    assert!(saved.leases[0].write);
                    assert_eq!(saved.leases[0].bytes, 64);
                    saved.captured.as_slice().try_into().unwrap()
                });
                issues.push(MatrixIssue { cycle, transfer });
                if dma && sequence == 2 {
                    checkpoints.push(cycle as u64);
                }
                let outcome = if fail && sequence == 2 {
                    RequestOutcome::Error { confirmed: 0 }
                } else {
                    RequestOutcome::Success(vec![])
                };
                events.push(ExternalEvent {
                    cycle: cycle + delay,
                    kind: EventKind::Response { request, outcome },
                });
            }
        }
        if let Some(stop) = boundary.stop {
            if fail {
                assert!(
                    matches!(stop, ExecutionStop::Architectural(f) if f.cause == Cause::External)
                );
            } else {
                assert_eq!(stop, ExecutionStop::Halted);
            }
            return MatrixSchedule {
                events,
                checkpoints,
                issues,
            };
        }
    }
    panic!("matrix scheduling probe exceeded its budget")
}

#[test]
#[ignore = "scripts/test_v1_loop_opt.py supplies compiled images"]
fn dma_panels() {
    let dir = std::path::PathBuf::from(std::env::var_os("STRATA_V1_LOOP_FIXTURES").unwrap());
    let profile = MachineProfile::reference();
    let rows: Vec<_> = (0..48)
        .map(|i| (i as u32).wrapping_mul(0xe160_c4f3).wrapping_add(37))
        .collect();
    let a = 0xf000_011fu32;
    let b = 0xed00_5678u32;
    let mut serial = 0;
    for label in [
        "serial",
        "matrix-c-dma",
        "matrix-rs-dma",
        "matrix-c-off",
        "matrix-rs-off",
        "short_range-c-dma",
        "wrapped_range-rs-dma",
        "other_layout-c-dma",
    ] {
        let bytes = std::fs::read(dir.join(format!("{label}.elf"))).unwrap();
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        let approval = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap();
        let bundles = image.structure().bundles();
        let code_bytes = bundles.values().map(|b| b.end - b.pc).sum::<usize>() * 4;
        let optimized = label.starts_with("matrix") && label.ends_with("-dma");
        let scalar = label != "serial" && !optimized;
        let cases = if optimized {
            vec![
                (0usize, 6, false),
                (1, 6, false),
                (7, 6, false),
                (8, 6, false),
                (9, 6, false),
                (16, 120, false),
                (17, 6, false),
                (24, 120, false),
                (24, 120, true),
                (25, 6, false),
            ]
        } else if scalar {
            vec![(5, 6, false), (17, 6, false)]
        } else {
            vec![(24, 120, false)]
        };
        for (n, delay, fail) in cases {
            let initial = vec![
                local(0x5000, (n as u64).to_le_bytes().to_vec()),
                local(0x5100, words(&[a, b])),
                local(0x5500, vec![0xa5; 104]),
                MemoryBytes {
                    space: AddressSpace::Dram,
                    base: 512,
                    bytes: words(&rows),
                },
            ];
            let columns = if n > 24 {
                0
            } else if fail {
                8
            } else {
                n
            };
            let stride = if label.starts_with("other_layout") {
                10
            } else {
                8
            };
            let mut expected = vec![0xa5; 104];
            for i in 0..columns {
                let tile = 16 * (i / 8);
                let lane = i % 8;
                let result = rows[tile + lane]
                    .wrapping_mul(a)
                    .wrapping_add(rows[tile + stride + lane].wrapping_mul(b));
                expected[4 * i..4 * i + 4].copy_from_slice(&result.to_le_bytes());
            }
            let MatrixSchedule {
                events,
                checkpoints,
                issues,
            } = matrix_events(&approval, bundles, &initial, delay, fail);
            let count = if scalar {
                2 * columns
            } else if fail {
                2
            } else {
                columns.div_ceil(8)
            };
            assert_eq!(issues.len(), count, "{label} n={n}");
            let run = differential::run_with_checkpoints(
                approval.clone(),
                initial,
                events,
                6000,
                &checkpoints,
                |_, _, _| {},
            );
            if fail {
                assert!(
                    matches!(run.stop, ExecutionStop::Architectural(f) if f.cause == Cause::External)
                );
            } else {
                assert_eq!(run.stop, ExecutionStop::Halted);
                assert_eq!(
                    run.snapshot.contexts[0].bank.registers.scalar[8],
                    columns as u64
                );
            }
            let memory = run
                .snapshot
                .memory
                .iter()
                .find(|m| m.space == AddressSpace::Local(0))
                .unwrap();
            assert_eq!(&memory.bytes[0x5500..0x5568], expected, "{label} n={n}");
            if n == 24 && !fail {
                let cycles = run.snapshot.cores[0].cycle;
                if label == "serial" {
                    serial = cycles;
                } else {
                    assert!(
                        cycles < serial,
                        "{label} double-buffered {cycles} vs serial {serial}"
                    );
                    let prefetch = issues[1].cycle;
                    assert!(
                        run.trace
                            .iter()
                            .any(|r| matches!(r.event, TraceKind::Issue { pc }
                        if bundles[&pc].instructions.iter().any(|i| i.opcode == Opcode::Vfma))
                                && r.cycle > prefetch
                                && r.cycle < prefetch + delay)
                    );
                }
                let frame_floor = run
                    .trace
                    .iter()
                    .filter_map(|item| match &item.event {
                        TraceKind::Writeback(w)
                            if w.destination.bank == Bank::Scalar && w.destination.index == 7 =>
                        {
                            Some(w.value[0])
                        }
                        _ => None,
                    })
                    .min()
                    .unwrap();
                println!(
                    "V1_DMA_METRIC {label} {{\"cycles\":{cycles},\"code_bytes\":{code_bytes},\"frame_bytes\":{},\"transfer_bytes\":{}}}",
                    496 * 1024 - frame_floor,
                    64 * count
                );
            }
        }
    }
}

fn source_rows(layout: &str, panel: usize, choice: bool) -> [usize; 2] {
    match layout {
        "row_major" | "short_affine" => [512 + 32 * panel, 640 + 32 * panel],
        "reverse_rows" => [640 + 32 * panel, 512 + 32 * panel],
        "padded_panels" => [512 + 96 * panel, 552 + 96 * panel],
        "reverse_panels" => [576 - 32 * panel, 704 - 32 * panel],
        "runtime_stride" | "runtime_short" => {
            let base = 512 + 32 * panel;
            [base, base + if choice { 160 } else { 112 }]
        }
        "nonlinear" => [512 + 32 * panel * panel, 640 + 32 * panel],
        _ => unreachable!("unknown matrix layout"),
    }
}

#[test]
#[ignore = "scripts/test_v1_loop_opt.py supplies compiled images"]
fn affine_dma() {
    let dir = std::path::PathBuf::from(std::env::var_os("STRATA_V1_LOOP_FIXTURES").unwrap());
    let profile = MachineProfile::reference();
    let data: Vec<_> = (0..96u32)
        .map(|i| i.wrapping_mul(0x4f37_236d).wrapping_add(51))
        .collect();
    let a = 0x8500_551du32;
    let b = 0xd800_6301u32;
    let mut scenarios = 0;
    for lang in ["c", "rs"] {
        for (layout, mode) in [
            ("row_major", "dma"),
            ("reverse_rows", "dma"),
            ("padded_panels", "dma"),
            ("reverse_panels", "dma"),
            ("runtime_stride", "dma"),
            ("row_major", "off"),
            ("runtime_stride", "off"),
            ("short_affine", "dma"),
            ("runtime_short", "dma"),
            ("nonlinear", "dma"),
        ] {
            let label = format!("{layout}-{lang}-{mode}");
            let bytes = std::fs::read(dir.join(format!("affine-{label}.elf"))).unwrap();
            let image = InspectedImage::parse(&bytes, &profile).unwrap();
            let approval = verify_v1(
                &AnalysisInputs::new(&image, &profile).unwrap(),
                &Default::default(),
            )
            .unwrap();
            let bundles = image.structure().bundles();
            let code_bytes = bundles.values().map(|b| b.end - b.pc).sum::<usize>() * 4;
            let optimized =
                mode == "dma" && !matches!(layout, "short_affine" | "runtime_short" | "nonlinear");
            let contains_dma2d = bundles.values().any(|bundle| {
                bundle
                    .instructions
                    .iter()
                    .any(|i| i.opcode == Opcode::DmaGet2d)
            });
            assert_eq!(contains_dma2d, optimized, "{label}");
            let tests: &[(usize, u128, bool)] = if optimized {
                &[
                    (0, 6, false),
                    (1, 6, false),
                    (8, 6, false),
                    (9, 180, false),
                    (17, 6, false),
                    (24, 180, false),
                    (24, 180, true),
                    (25, 6, false),
                ]
            } else {
                &[(17, 6, false), (24, 180, false)]
            };
            let choices: &[bool] = if layout.starts_with("runtime") {
                &[false, true]
            } else {
                &[false]
            };
            for &choice in choices {
                for &(n, delay, fail) in tests {
                    let initial = vec![
                        local(0x5000, (n as u64).to_le_bytes().to_vec()),
                        local(0x5008, u64::from(choice).to_le_bytes().to_vec()),
                        local(0x5100, words(&[a, b])),
                        local(0x5500, vec![0xa5; 104]),
                        MemoryBytes {
                            space: AddressSpace::Dram,
                            base: 512,
                            bytes: words(&data),
                        },
                    ];
                    let columns = if n > 24 {
                        0
                    } else if fail {
                        8
                    } else {
                        n
                    };
                    let mut expected = vec![0xa5; 104];
                    for lane in 0..columns {
                        let rows = source_rows(layout, lane / 8, choice);
                        let i = (rows[0] - 512) / 4 + lane % 8;
                        let j = (rows[1] - 512) / 4 + lane % 8;
                        let value = a
                            .wrapping_mul(data[i])
                            .wrapping_add(b.wrapping_mul(data[j]));
                        expected[4 * lane..4 * lane + 4].copy_from_slice(&value.to_le_bytes());
                    }
                    let MatrixSchedule {
                        events,
                        checkpoints,
                        issues,
                    } = matrix_events(&approval, bundles, &initial, delay, fail);
                    let count = if !optimized {
                        2 * columns
                    } else if fail {
                        2
                    } else {
                        columns.div_ceil(8)
                    };
                    assert_eq!(issues.len(), count, "{label} n={n} choice={choice}");
                    if optimized {
                        for (panel, issue) in issues.iter().enumerate() {
                            let [dst, src, rows, width, stride] = issue.transfer.unwrap();
                            let expected = source_rows(layout, panel, choice);
                            assert_eq!(
                                (src, rows, width, stride as i64),
                                (
                                    expected[0] as u64,
                                    2,
                                    32,
                                    expected[1] as i64 - expected[0] as i64
                                )
                            );
                            assert_eq!(dst % 32, 0);
                            if panel > 0 {
                                let previous = issues[panel - 1].transfer.unwrap()[0];
                                assert!(previous.abs_diff(dst) >= 64);
                            }
                            if panel == 2 {
                                assert_eq!(issues[0].transfer.unwrap()[0], dst);
                            }
                        }
                    }
                    let run = differential::run_with_checkpoints(
                        approval.clone(),
                        initial,
                        events,
                        20000,
                        &checkpoints,
                        |_, _, _| {},
                    );
                    if fail {
                        let ExecutionStop::Architectural(fault) = &run.stop else {
                            panic!("{label} failed to fault");
                        };
                        assert_eq!(fault.cause, Cause::External);
                        let external = fault.external.unwrap();
                        assert_eq!(external.completed, 0);
                        assert!(!external.irreversible);
                    } else {
                        assert_eq!(run.stop, ExecutionStop::Halted);
                        assert_eq!(
                            run.snapshot.contexts[0].bank.registers.scalar[8],
                            columns as u64
                        );
                    }
                    let local = run
                        .snapshot
                        .memory
                        .iter()
                        .find(|m| m.space == AddressSpace::Local(0))
                        .unwrap();
                    assert_eq!(
                        &local.bytes[0x5500..0x5568],
                        expected,
                        "{label} n={n} choice={choice}"
                    );
                    if optimized && n == 24 && !fail {
                        let in_flight = issues[1].cycle;
                        assert!(run.trace.iter().any(
                            |r| matches!(r.event, TraceKind::Issue { pc }
                            if bundles[&pc].instructions.iter().any(|i| i.opcode == Opcode::Vfma))
                                && in_flight < r.cycle
                                && r.cycle < in_flight + delay
                        ));
                    }
                    if n == 24 && !fail {
                        let cycles = run.snapshot.cores[0].cycle;
                        let frame_floor = run
                            .trace
                            .iter()
                            .filter_map(|record| match &record.event {
                                TraceKind::Writeback(w)
                                    if w.destination.bank == Bank::Scalar
                                        && w.destination.index == 7 =>
                                {
                                    Some(w.value[0])
                                }
                                _ => None,
                            })
                            .min()
                            .unwrap();
                        let transfer_bytes = count * if optimized { 64 } else { 8 };
                        println!(
                            "V1_AFFINE_METRIC {label}-{} {{\"cycles\":{cycles},\"code_bytes\":{code_bytes},\"frame_bytes\":{},\"transfer_bytes\":{transfer_bytes}}}",
                            u8::from(choice),
                            496 * 1024 - frame_floor
                        );
                    }
                    scenarios += 1;
                }
            }
        }
    }
    println!("V1_AFFINE_SCENARIOS {scenarios}");
}
