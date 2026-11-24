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
