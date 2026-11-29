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

#[test]
#[ignore = "scripts/test_v1_native.py supplies verified stack-argument executables"]
fn compiled_v1_native_stack_arguments() {
    use strata64::v1::{
        Bank,
        diagnostic::Cause,
        execution::{MemoryBytes, Snapshot},
    };

    const TOP: u64 = 496 * 1024;
    const FLOOR: u64 = TOP / 2;
    const LAST: u64 = 0x8899_aabb_ccdd_eeff;
    fn local(snapshot: &Snapshot) -> &MemoryBytes {
        snapshot
            .memory
            .iter()
            .find(|memory| memory.space == AddressSpace::Local(0))
            .unwrap()
    }
    fn word(memory: &MemoryBytes, address: u64) -> u64 {
        let offset = (address - memory.base) as usize;
        u64::from_le_bytes(memory.bytes[offset..offset + 8].try_into().unwrap())
    }

    let directory =
        std::path::PathBuf::from(std::env::var_os("STRATA_V1_NATIVE_FIXTURES").unwrap());
    let profile = MachineProfile::reference();
    let small = (1..=8).map(|word| word * word).sum::<u64>() - 99 + 23;
    let mixed_result = LAST + small - 7 + 60000 + 1 + 0x8000_0000 + 0xee + (11 ^ small) + 5;
    for (file, expected, expected_calls) in [
        ("stack-mixed-spill-all.elf", Some(mixed_result), 3),
        ("stack-mixed-block-local.elf", Some(mixed_result), 3),
        ("stack-mixed-global.elf", Some(mixed_result), 3),
        ("stack-recursive.elf", Some(307), 5),
        ("stack-exhaust.elf", None, 1),
    ] {
        let bytes = std::fs::read(directory.join(file)).unwrap();
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        let approval = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap();
        let recursive = file == "stack-recursive.elf";
        let (mut sp, mut caller_frame, mut b0) = (0, 0, 0);
        let mut calls = 0;
        let mut stack = Vec::<(usize, u64)>::new();
        let mut borrowed = None;
        let run = differential::run(approval, vec![], vec![], 2000, |_, trace, snapshot| {
            for record in trace {
                match &record.event {
                    TraceKind::Writeback(w)
                        if w.destination.bank == Bank::Scalar && w.destination.index == 7 =>
                    {
                        (caller_frame, sp) = (sp, w.value[0]);
                        assert!(
                            (FLOOR..=TOP).contains(&sp) && sp.is_multiple_of(32),
                            "{file}"
                        );
                    }
                    TraceKind::Writeback(w)
                        if w.destination.bank == Bank::Branch && w.destination.index == 0 =>
                    {
                        b0 = w.value[0];
                    }
                    TraceKind::Issue { pc } => {
                        let bundle = &image.structure().bundles()[pc];
                        match bundle.instructions.last().unwrap().opcode {
                            Opcode::BrCall => {
                                calls += 1;
                                if calls == 1 {
                                    assert_eq!(sp, TOP, "{file} bootstrap");
                                } else {
                                    let memory = local(snapshot);
                                    let payload = |slot: u64| word(memory, sp + 8 * slot);
                                    let (previous_continuation, previous_incoming) =
                                        stack.last().unwrap();
                                    assert_eq!(
                                        word(memory, caller_frame),
                                        *previous_incoming,
                                        "{file} saved SP"
                                    );
                                    assert_eq!(
                                        word(memory, caller_frame + 8),
                                        *previous_continuation as u64,
                                        "{file} saved b0"
                                    );
                                    let registers = &snapshot.contexts[0].bank.registers.scalar;
                                    if recursive {
                                        assert_eq!(caller_frame, sp + 96, "{file} argument area");
                                        let depth = calls - 2;
                                        assert_eq!(
                                            registers[8],
                                            3 - depth,
                                            "{file} recursive input"
                                        );
                                        assert_eq!(
                                            (0..9).map(payload).collect::<Vec<_>>(),
                                            (9..=16).chain([17 + depth]).collect::<Vec<_>>(),
                                            "{file} recursive stack arguments"
                                        );
                                    } else if calls == 2 {
                                        assert_eq!(&registers[8..16], &[1, 2, 3, 4, 5, 6, 7, 8]);
                                        assert_eq!(caller_frame, sp + 64, "{file} argument area");
                                        let object = payload(2);
                                        assert!(
                                            (caller_frame + 16..=TOP - 8).contains(&object),
                                            "{file} borrowed object"
                                        );
                                        assert_eq!(word(memory, object), 11);
                                        borrowed = Some(object);
                                        assert_eq!(
                                            (0..8).map(payload).collect::<Vec<_>>(),
                                            [
                                                (-7_i64) as u64,
                                                60000,
                                                object,
                                                1,
                                                0x8000_0000,
                                                (-99_i64) as u64,
                                                0xee,
                                                LAST,
                                            ],
                                            "{file} widened stack words"
                                        );
                                    } else {
                                        assert_eq!(caller_frame, sp + 32, "{file} argument area");
                                        assert_eq!(payload(0), (-99_i64) as u64);
                                    }
                                }
                                stack.push((bundle.end, sp));
                            }
                            Opcode::BrRet => {
                                let (continuation, incoming) = stack.pop().unwrap();
                                assert_eq!(
                                    (b0, sp),
                                    (continuation as u64, incoming),
                                    "{file} return ABI"
                                );
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        });
        assert_eq!(calls, expected_calls, "{file}");
        if let Some(result) = expected {
            assert_eq!(run.stop, ExecutionStop::Halted, "{file}");
            assert_eq!(
                run.snapshot.contexts[0].bank.registers.scalar[8], result,
                "{file}"
            );
            assert_eq!(sp, TOP, "{file} final SP");
            assert!(stack.is_empty(), "{file} unreturned call");
            if let Some(object) = borrowed {
                assert_eq!(
                    word(local(&run.snapshot), object),
                    11 ^ small,
                    "{file} borrowed object"
                );
            }
        } else {
            let ExecutionStop::Architectural(fault) = run.stop else {
                panic!("{file} expected outgoing stack exhaustion");
            };
            assert_eq!(
                (fault.cause, fault.bad_address),
                (Cause::Data, Some(u64::MAX - 7))
            );
            assert!(
                (FLOOR..FLOOR + 64).contains(&sp),
                "{file} fixed frame SP {sp}"
            );
            assert_eq!(
                word(local(&run.snapshot), sp),
                TOP,
                "{file} intact fixed frame header"
            );
            assert!(
                !run.trace.iter().any(|record| matches!(&record.event,
                TraceKind::Publication(memory)
                    if memory.space == AddressSpace::Local(0)
                        && (FLOOR..sp).contains(&memory.base))),
                "{file} outgoing writes before the checked allocation"
            );
        }
    }
}

#[test]
#[ignore = "scripts/test_v1_control.py provides the verified scheduling-mode executables"]
fn compiled_v1_control_modes() {
    use strata64::v1::{Bank, decode::Descriptor, metadata::parse_json};

    let manifest = std::env::var_os("STRATA_V1_CONTROL_FIXTURES").unwrap();
    let cases = parse_json(&std::fs::read(manifest).unwrap()).unwrap();
    let profile = MachineProfile::reference();
    for case in cases.array().unwrap() {
        let name = case.get("name").unwrap().string().unwrap();
        let mode = case.get("mode").unwrap().string().unwrap();
        let expected = case.get("result").unwrap().number().unwrap();
        let path = case.get("image").unwrap().string().unwrap();
        let data = case.get("data_offset").unwrap().number().unwrap() as usize;
        let image = InspectedImage::parse(&std::fs::read(path).unwrap(), &profile).unwrap();
        let approval = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap();
        let run = differential::run(approval, vec![], vec![], 2000, |_, _, _| {});
        assert_eq!(run.stop, ExecutionStop::Halted, "{name}");
        assert_eq!(
            run.snapshot.contexts[0].bank.registers.scalar[8], expected,
            "{name}"
        );
        let memory = &run
            .snapshot
            .memory
            .iter()
            .find(|bytes| bytes.space == AddressSpace::Local(0))
            .unwrap()
            .bytes;
        assert_eq!(memory[data..data + 8], expected.to_le_bytes(), "{name}");

        let mut target = None;
        let mut prepares = [None; 8];
        let mut branches = [0; 8];
        let mut predicates = [false; 16];
        predicates[0] = true;
        let mut low_sp = 496 * 1024;
        let mut scalar = [0u64; 64];
        let mut lc = 0;
        let mut fast = [0; 3];
        let mut counted_issues = 0;
        let mut backedges = 0;
        let mut counter_saves = 0;
        let mut counter_restores = 0;
        let mut saving = None;
        let mut reloaded = None;
        let mut saved_counters = std::collections::BTreeMap::new();
        let mut slots = 0;
        let mut data_bytes = 0;
        let mut counted_sites = std::collections::BTreeSet::new();
        for record in &run.trace {
            match &record.event {
                TraceKind::Writeback(w) => match w.destination.bank {
                    Bank::Branch => branches[w.destination.index as usize] = w.value[0],
                    Bank::Predicate => predicates[w.destination.index as usize] = w.value[0] != 0,
                    Bank::Lc => lc = w.value[0],
                    Bank::Scalar => {
                        scalar[w.destination.index as usize] = w.value[0];
                        if w.destination.index == 7 {
                            low_sp = low_sp.min(w.value[0]);
                        }
                    }
                    _ => {}
                },
                TraceKind::Issue { pc } => {
                    if let Some((next, cycle)) = target.take() {
                        assert_eq!((*pc, record.cycle), (next, cycle), "{name}");
                    }
                    let bundle = &image.structure().bundles()[pc];
                    slots += bundle.instructions.len();
                    for inst in &bundle.instructions {
                        if !predicates[inst.guard as usize] {
                            if matches!(inst.opcode, Opcode::BrReg | Opcode::Br) {
                                target = Some((bundle.end, record.cycle + 1));
                            }
                            continue;
                        }
                        if matches!(inst.descriptor, Descriptor::Memory(_)) {
                            data_bytes += inst.opcode.spec().width as usize;
                        }
                        match inst.opcode {
                            Opcode::Bprep => {
                                assert!(matches!(mode, "prepared" | "all"));
                                prepares[inst.rd as usize] =
                                    Some((inst.target(bundle.end).unwrap(), record.cycle + 4));
                            }
                            Opcode::Bset => prepares[inst.rd as usize] = None,
                            Opcode::BrReg => {
                                let (next, ready) = prepares[inst.rd as usize].unwrap();
                                assert_eq!(branches[inst.rd as usize], next as u64);
                                assert!(
                                    ready <= record.cycle,
                                    "{name} compiler selected a cold branch"
                                );
                                fast[0] += 1;
                                target = Some((next, record.cycle + 1));
                            }
                            Opcode::BrCall | Opcode::BrRet => {
                                let call = inst.opcode == Opcode::BrCall;
                                let next = if call {
                                    inst.target(bundle.end).unwrap()
                                } else {
                                    branches[0] as usize
                                };
                                let ready = prepares
                                    .iter()
                                    .flatten()
                                    .any(|(pc, cycle)| *pc == next && *cycle <= record.cycle);
                                fast[if call { 1 } else { 2 }] += usize::from(ready);
                                target = Some((next, record.cycle + if ready { 1 } else { 3 }));
                                if call {
                                    prepares[0] = None;
                                }
                            }
                            Opcode::BrCloop => {
                                assert!(matches!(mode, "counted" | "all"));
                                counted_sites.insert(*pc);
                                counted_issues += 1;
                                backedges += usize::from(lc != 0);
                                target = Some((
                                    if lc == 0 {
                                        bundle.end
                                    } else {
                                        inst.target(bundle.end).unwrap()
                                    },
                                    record.cycle + 1,
                                ));
                            }
                            Opcode::Br => {
                                target = Some((inst.target(bundle.end).unwrap(), record.cycle + 3));
                            }
                            // r25 holds LC in the backend's explicit save/restore
                            // sequence. Follow actual issue-time slot addresses.
                            Opcode::LcGet if inst.rd == 25 => {
                                assert!(saving.replace(lc).is_none(), "{name}");
                            }
                            Opcode::StLsd if inst.rd == 25 && saving.is_some() => {
                                let value = saving.take().unwrap();
                                assert_eq!(scalar[25], value);
                                assert!(
                                    saved_counters
                                        .insert(scalar[inst.ra as usize], value)
                                        .is_none()
                                );
                                counter_saves += 1;
                            }
                            Opcode::LdLsd if inst.rd == 25 => {
                                reloaded = Some(scalar[inst.ra as usize]);
                            }
                            Opcode::LcSet if inst.ra == 25 => {
                                let value =
                                    saved_counters.remove(&reloaded.take().unwrap()).unwrap();
                                assert_eq!(scalar[25], value, "{name} counter restore");
                                counter_restores += 1;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        assert!(saving.is_none() && saved_counters.is_empty(), "{name}");
        let core = &run.snapshot.cores[0];
        let code_bytes: usize = image
            .regions()
            .iter()
            .filter(|segment| segment.executable)
            .map(|segment| segment.bytes.len())
            .sum();
        let [primary, preparation, hits] = core.fetch_counts;
        println!(
            "V1_CONTROL {name} {{\"cycles\":{},\"code_bytes\":{code_bytes},\"peak_frame_bytes\":{},\"data_bytes\":{data_bytes},\"slot_utilization\":{},\"primary_fetches\":{primary},\"preparation_fetches\":{preparation},\"loop_hits\":{hits},\"fast_branches\":{},\"fast_calls\":{},\"fast_returns\":{},\"counted_sites\":{},\"counted_issues\":{counted_issues},\"taken_backedges\":{backedges},\"counter_saves\":{counter_saves},\"counter_restores\":{counter_restores}}}",
            core.cycle,
            496 * 1024 - low_sp,
            slots as f64 / (8.0 * core.cycle as f64),
            fast[0],
            fast[1],
            fast[2],
            counted_sites.len()
        );
    }
}

#[test]
#[ignore = "scripts/test_v1_binary32.py compiles the C and Rust dot products"]
fn compiled_ordinary_binary32_dot_preserves_order_and_tails() {
    use strata64::v1::execution::MemoryBytes;

    let directory = std::env::var_os("STRATA_V1_DOT_FIXTURES").unwrap();
    let profile = MachineProfile::reference();
    let canonical = |value: f32| {
        if value.is_nan() {
            0x7fc00000
        } else {
            value.to_bits()
        }
    };
    let nominal = [
        [
            16_777_216.0,
            1.0,
            -16_777_216.0,
            -2.0,
            1.5,
            0.125,
            -3.0,
            0.5,
            1.25,
            -1.75,
            2.5,
        ],
        [1.0, 1.0, 1.0, -3.0, 2.0, -0.5, 0.5, 7.0, 2.0, 2.0, -1.0],
    ];
    let edge = [
        [
            f32::from_bits(1),
            -0.0,
            5.0,
            7.0,
            f32::INFINITY,
            2.0,
            3.0,
            0.0,
            f32::NAN,
            2.0,
            3.0,
        ],
        [2.0, 4.0, -0.0, 2.0, 0.0, 2.0, 1.0, 2.0, 5.0, 3.0, 4.0],
    ];
    let words = |values: &[f32]| {
        let mut bytes: Vec<_> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        bytes.resize(64, 0);
        bytes
    };
    for language in ["c", "rs"] {
        let path = std::path::Path::new(&directory).join(format!("dot-{language}.elf"));
        let bytes = std::fs::read(path).unwrap();
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        let approval = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap();
        for [a, b] in [nominal, edge] {
            for n in [0usize, 1, 3, 8, 9, 11] {
                let seed = |base, bytes| MemoryBytes {
                    space: AddressSpace::Local(0),
                    base,
                    bytes,
                };
                let expected = (0..n).fold(0.0, |sum, i| sum + a[i] * b[i]);
                let run = differential::run(
                    approval.clone(),
                    vec![
                        seed(0x4000, (n as u64).to_le_bytes().to_vec()),
                        seed(0x4100, words(&a)),
                        seed(0x4200, words(&b)),
                        seed(0x4300, vec![0xa5; 64]),
                    ],
                    vec![],
                    5000,
                    |_, _, _| {},
                );
                assert_eq!(run.stop, ExecutionStop::Halted);
                assert_eq!(
                    run.snapshot.contexts[0].bank.registers.scalar[8],
                    u64::from(canonical(expected)),
                    "{language} n={n}"
                );
                let vectors = run
                    .trace
                    .iter()
                    .filter_map(|item| match item.event {
                        TraceKind::Issue { pc } => image.structure().bundles().get(&pc),
                        _ => None,
                    })
                    .flat_map(|bundle| &bundle.instructions)
                    .filter(|i| i.opcode == Opcode::Vmul)
                    .count();
                assert_eq!(
                    vectors,
                    usize::from(n >= 8),
                    "{language} n={n} vector multiply"
                );
            }
        }
    }
}
