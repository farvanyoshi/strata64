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

fn matrix_events(
    approval: &VerifiedDeployment,
    bundles: &BTreeMap<usize, Bundle>,
    initial: &[MemoryBytes],
    delay: u128,
    fail: bool,
) -> (Vec<ExternalEvent>, Vec<u64>, Vec<(u8, u128)>) {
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
    for cycle in 0..6000 {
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
                if !matches!(i.opcode, Opcode::DmaGet | Opcode::LdgAsync) {
                    continue;
                }
                let dma = i.opcode == Opcode::DmaGet;
                let tag = if dma { (i.extensions[0] & 7) as u8 } else { 0 };
                generations[tag as usize] += 1;
                let sequence = issues.len() as u128 + 1;
                if dma {
                    assert_eq!(tag, ((sequence - 1) % 2) as u8);
                    if sequence == 3 {
                        assert!(consumed.contains(&1), "d0 reused before consumption");
                    }
                }
                issues.push((tag, cycle));
                let request = RequestKey {
                    context: ContextId { core: 0, thread: 0 },
                    tag: TagIdentity {
                        bank: if dma { TagKind::Dma } else { TagKind::Async },
                        index: tag,
                        generation: generations[tag as usize],
                    },
                    sequence,
                };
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
            return (events, checkpoints, issues);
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
            let (events, checkpoints, issues) =
                matrix_events(&approval, bundles, &initial, delay, fail);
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
                    let prefetch = issues[1].1;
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
