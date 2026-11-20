#[path = "support/v1_differential.rs"]
mod differential;

use strata64::v1::{
    Opcode,
    execution::{AddressSpace, ExecutionStop, TraceKind},
    image::InspectedImage,
    profile::MachineProfile,
    verify::{inputs::AnalysisInputs, verify_v1},
};

#[test]
#[ignore = "scripts/test_frontends.py provides the verified C executable"]
fn compiled_v1_bootstrap_preserves_abi_and_fixed_transfer_timing() {
    let profile = MachineProfile::reference();
    let bytes = std::fs::read(std::env::var_os("STRATA_V1_COMPILER_FIXTURE").unwrap()).unwrap();
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let run = differential::run(approval, vec![], vec![], 1000, |_, _, _| {});
    assert_eq!(run.stop, ExecutionStop::Halted);
    let context = &run.snapshot.contexts[0];
    let r = &context.bank.registers.scalar;
    let stack_top = 496 * 1024;
    let stack_floor = stack_top / 2;
    assert_eq!(
        &r[1..=8],
        &[
            32,
            0,
            16,
            stack_floor,
            stack_floor,
            context.pc as u64,
            stack_top,
            81
        ]
    );
    assert_eq!(context.bank.registers.branch[0], context.pc as u64);

    let issues = run
        .trace
        .iter()
        .filter_map(|item| match item.event {
            TraceKind::Issue { pc } => Some((item.cycle, pc)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let bundles = image.structure().bundles();
    for transfer in [Opcode::BrCall, Opcode::BrRet] {
        let (index, _) = issues
            .iter()
            .enumerate()
            .find(|(_, (_, pc))| bundles[pc].instructions[0].opcode == transfer)
            .unwrap();
        assert_eq!(issues[index + 1].0 - issues[index].0, 3);
    }

    let base = run
        .trace
        .iter()
        .find_map(|entry| match &entry.event {
            TraceKind::Publication(bytes)
                if bytes.space == AddressSpace::Local(0)
                    && (stack_floor..stack_top).contains(&bytes.base) =>
            {
                Some(bytes.base as usize)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(base % 32, 0);
    let bytes = &run
        .snapshot
        .memory
        .iter()
        .find(|bytes| bytes.space == AddressSpace::Local(0))
        .unwrap()
        .bytes;
    assert_eq!(&bytes[base..base + 8], &stack_top.to_le_bytes());
    assert_eq!(
        &bytes[base + 8..base + 16],
        &(context.pc as u64).to_le_bytes()
    );
    assert_eq!(&bytes[32..40], &7u64.to_le_bytes());
    assert_eq!(&bytes[40..42], &81u16.to_le_bytes());
}

#[test]
#[ignore = "scripts/test_v1_native.py provides the verified native-call executables"]
fn compiled_v1_native_frames() {
    use strata64::v1::{Bank, diagnostic::Cause};

    let directory =
        std::path::PathBuf::from(std::env::var_os("STRATA_V1_NATIVE_FIXTURES").unwrap());
    let profile = MachineProfile::reference();
    const TOP: u64 = 496 * 1024;
    const FLOOR: u64 = TOP / 2;
    for (file, expected, wanted_depth) in [
        ("mixed-block-local.elf", Some(8_321_562_660), 3),
        ("recursive.elf", Some(17_003), 7),
        ("exhaust.elf", None, 5),
    ] {
        let image =
            InspectedImage::parse(&std::fs::read(directory.join(file)).unwrap(), &profile).unwrap();
        let approval = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap();
        let run = differential::run(approval, vec![], vec![], 2000, |_, _, _| {});
        let mut stack = Vec::new();
        let mut depth = 0;
        let mut calls = 0;
        let mut previous = None;
        let mut registers = [0; 64];
        let mut b0 = 0;
        let mut saved = Vec::new();
        for record in &run.trace {
            match &record.event {
                TraceKind::Writeback(w) if w.destination.bank == Bank::Scalar => {
                    registers[w.destination.index as usize] = w.value[0];
                    if w.destination.index == 7 {
                        assert!((FLOOR..=TOP).contains(&registers[7]), "{file}");
                        assert!(registers[7].is_multiple_of(32));
                    }
                }
                TraceKind::Writeback(w)
                    if w.destination.bank == Bank::Branch && w.destination.index == 0 =>
                {
                    b0 = w.value[0];
                }
                TraceKind::Issue { pc } => {
                    if let Some((target, cycle)) = previous.take() {
                        assert_eq!((*pc, record.cycle), (target, cycle));
                    }
                    let bundle = &image.structure().bundles()[pc];
                    let instruction = bundle.instructions.last().unwrap();
                    match instruction.opcode {
                        Opcode::BrCall => {
                            calls += 1;
                            assert_eq!(&registers[1..=5], &[32, 0, 16, FLOOR, FLOOR]);
                            if file.starts_with("mixed") && calls == 2 {
                                assert!((FLOOR..TOP).contains(&registers[8]));
                                assert_eq!(
                                    &registers[9..=15],
                                    &[u64::MAX - 2, 0xfedcba98, 4, 5, 6, 7, 8]
                                );
                            } else if file.starts_with("mixed") && calls == 3 {
                                assert_eq!(registers[9], u64::MAX - 2);
                            }
                            let target = instruction.target(bundle.end).unwrap();
                            previous = Some((target, record.cycle + 3));
                            stack.push((bundle.end, registers[7], calls));
                            depth = depth.max(stack.len());
                        }
                        Opcode::BrRet => {
                            let (target, sp, ordinal) = stack.pop().unwrap();
                            assert_eq!((b0, registers[7]), (target as u64, sp));
                            if file.starts_with("mixed") && ordinal == 4 {
                                assert_eq!(registers[8], 0xf1234567);
                            }
                            previous = Some((target, record.cycle + 3));
                        }
                        _ => {}
                    }
                }
                TraceKind::Publication(bytes)
                    if bytes.space == AddressSpace::Local(0)
                        && (FLOOR..TOP).contains(&bytes.base) =>
                {
                    assert!(bytes.base + bytes.bytes.len() as u64 <= TOP);
                    if bytes.base.is_multiple_of(32) && bytes.bytes.len() == 8 {
                        saved.push((
                            bytes.base,
                            u64::from_le_bytes(bytes.bytes[..8].try_into().unwrap()),
                        ));
                    }
                }
                _ => {}
            }
        }
        assert_eq!(depth, wanted_depth, "{file}");
        assert!(saved.iter().any(|(_, word)| *word == TOP));
        if let Some(result) = expected {
            assert_eq!(run.stop, ExecutionStop::Halted);
            assert!(stack.is_empty());
            assert_eq!(registers[8], result, "{file}");
        } else {
            let ExecutionStop::Architectural(fault) = run.stop else {
                panic!("{:?}", run.stop)
            };
            assert_eq!(fault.cause, Cause::Data);
            assert_eq!(
                saved
                    .iter()
                    .filter(|(base, old)| old > base && *old <= TOP)
                    .count(),
                4
            );
            assert!((FLOOR..FLOOR + 65536).contains(&registers[7]));
        }
    }
}
