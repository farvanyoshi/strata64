#[path = "support/v1_differential.rs"]
mod differential;

use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use strata64::v1::{
    Bank, Opcode, assembly,
    deployment::{Deployment, ProofInputs},
    diagnostic::Cause,
    execution::{AddressSpace, ExecutionStop, MemoryBytes, TraceKind},
    image::InspectedImage,
    image_writer::{ImageSegment, ImageSpec, SegmentContents},
    profile::MachineProfile,
    rtl_scalar::{CODE_WORDS, FetchProfile, LOCAL_BYTES, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

fn executable(source: &str, profile: &MachineProfile) -> Vec<u8> {
    let deployment = Deployment::parse(
        br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":65536,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":65536,"core":0,"kind":"arena","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[64,64,64,64]}"#,
        profile,
    )
    .unwrap();
    ImageSpec {
        entry: 0,
        core: None,
        segments: &[ImageSegment {
            id: 0,
            base: 0,
            supervisor: false,
            contents: SegmentContents::Code(
                assembly::assemble(source, profile.bundle_limits()).unwrap(),
            ),
        }],
        handlers: &[],
        overlays: &[],
        deployment: &deployment,
        proofs: &ProofInputs::parse(b"[]", profile).unwrap(),
    }
    .emit(profile)
    .unwrap()
}

fn hex(words: &[u32]) -> String {
    words.iter().fold(String::new(), |mut text, word| {
        writeln!(text, "{word:08x}").unwrap();
        text
    })
}

fn build_bench(profile: FetchProfile) -> (PathBuf, PathBuf) {
    build_bench_in(profile, "")
}

fn build_bench_in(profile: FetchProfile, suffix: &str) -> (PathBuf, PathBuf) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root
        .join("build")
        .join(format!("{}{suffix}", profile.name()));
    let inputs = work.join("build");
    fs::create_dir_all(&inputs).unwrap();
    let bench = work.join("core.vvp");
    let output = Command::new("iverilog")
        .current_dir(root)
        .args([
            "-g2012",
            "-Irtl",
            "-s",
            "tb_scalar_core",
            "-Ptb_scalar_core.CODE_WORDS=32768",
            "-Ptb_scalar_core.LOCAL_BYTES=524288",
            "-Ptb_scalar_core.V1_ENCODING=1",
        ])
        .args(match profile {
            FetchProfile::Scalar => &[][..],
            FetchProfile::Binary32 => &["-Ptb_scalar_core.V1_VECTOR=1"],
            FetchProfile::Crypto => &[
                "-Ptb_scalar_core.V1_VECTOR=1",
                "-Ptb_scalar_core.V1_CRYPTO=1",
            ],
        })
        .arg("-o")
        .arg(&bench)
        .args([
            "rtl/strata_scalar_issue.sv",
            "rtl/strata_binary32.sv",
            "rtl/strata_crc32c.sv",
            "rtl/strata_aes_round.sv",
            "rtl/strata_scalar_core.sv",
            "rtl/tb_scalar_core.sv",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (work, bench)
}

#[test]
fn fetched_scalar_hardware_runs_verified_v1_bytes_and_faults() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (work, bench) = build_bench(FetchProfile::Scalar);
    let profile = MachineProfile::reference();
    let ir = work.join("caller.ll");
    fs::write(
        &ir,
        r#"
define i64 @entry() {
    store volatile i32 -1, ptr inttoptr (i64 32 to ptr), align 4
    %v = call i64 @callee(ptr inttoptr (i64 32 to ptr))
    ret i64 %v
}
define i64 @callee(ptr %p) {
    %word = load volatile i32, ptr %p, align 4
    %result = zext i32 %word to i64
    ret i64 %result
}
"#,
    )
    .unwrap();
    let elf = work.join("caller.elf");
    let output = Command::new(env!("CARGO_BIN_EXE_strata"))
        .current_dir(root)
        .arg("compile-v1")
        .arg(ir)
        .arg("entry")
        .arg(&elf)
        .args([
            "--native-calls",
            "--v1-backend",
            "machine",
            "--control-flow",
            "all",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cases = [
        ("compiled-native", fs::read(elf).unwrap(), None),
        (
            "scalar-bundle",
            executable(
                "{movi 2,0,63}
{st.lsw 2,0,0}
{ld.lsw.u 8,0,0}
{nop.n 0,0,2}
{halt 0,0,0}",
                &profile,
            ),
            None,
        ),
        (
            "zero-count-nop",
            executable("{nop.n 0,0,0}\n{halt 0,0,0}", &profile),
            None,
        ),
        (
            "counted-loop",
            executable(
                "{movi 1,0,3}\n{lc.set 0,1,0}\nloop:\n{addi 8,8,1}\n{br.cloop @loop}\n{halt 0,0,0}",
                &profile,
            ),
            None,
        ),
        (
            "alignment-fault",
            executable(
                "{movi 2,0,1}
{ld.lsd 8,2,0}
{nop.n 0,0,2}
{halt 0,0,0}",
                &profile,
            ),
            Some(Cause::Data),
        ),
        (
            "drain-and-cancel",
            executable(
                "{movi 1,0,1; movi 3,0,9}\n{mul 6,3,3}\n{ld.lsd 8,1,0; addi 7,0,4}\n{nop.n 0,0,2}\n{halt 0,0,0}",
                &profile,
            ),
            Some(Cause::Data),
        ),
    ];
    let unsupported = executable("{vld 1,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}", &profile);
    let image = InspectedImage::parse(&unsupported, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert!(
        matches!(ScalarFetchImage::from_verified(&approval), Err(message) if message.contains("vld at syllable 0"))
    );
    for (name, bytes, expected_fault) in cases {
        compare(
            (&work, &bench, FetchProfile::Scalar),
            name,
            &bytes,
            expected_fault,
            vec![],
        );
    }
}

fn hex_vector(field: &str) -> [u64; 4] {
    assert_eq!(field.len(), 64);
    std::array::from_fn(|lane| {
        u64::from_str_radix(&field[48 - lane * 16..64 - lane * 16], 16).unwrap()
    })
}

fn compare(
    (work, bench, fetch): (&Path, &Path, FetchProfile),
    name: &str,
    bytes: &[u8],
    expected_fault: Option<Cause>,
    initial_memory: Vec<MemoryBytes>,
) -> differential::Outcome {
    let profile = MachineProfile::reference();
    let inputs = work.join("build");
    let image = InspectedImage::parse(bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let payload = ScalarFetchImage::from_verified_for(&approval, fetch)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    assert_eq!(payload.profile(), fetch);
    assert_eq!(payload.image_identity(), image.digest());
    assert_eq!(payload.return_permissions().len(), CODE_WORDS / 32);
    fs::write(inputs.join("core.hex"), hex(payload.words())).unwrap();
    fs::write(
        inputs.join("core.targets.hex"),
        hex(payload.return_permissions()),
    )
    .unwrap();
    let mut hw = Command::new("vvp");
    hw.current_dir(work)
        .arg(bench)
        .args(["+native", "+all_memory"]);
    if expected_fault.is_some() {
        hw.arg("+fault");
    }
    if !initial_memory.is_empty() {
        let mut local = String::new();
        for bytes in &initial_memory {
            assert_eq!(bytes.space, AddressSpace::Local(0));
            assert_eq!(bytes.base % 8, 0);
            assert_eq!(bytes.bytes.len() % 8, 0);
            for (i, word) in bytes.bytes.as_chunks::<8>().0.iter().enumerate() {
                writeln!(
                    local,
                    "{:x} {:016x}",
                    bytes.base / 8 + i as u64,
                    u64::from_le_bytes(*word)
                )
                .unwrap();
            }
        }
        fs::write(inputs.join("core.local.hex"), local).unwrap();
        hw.arg("+seed_memory");
    }
    let output = hw.output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{name}: {}",
        text.lines().rev().take(6).collect::<Vec<_>>().join("\n")
    );

    let sw = differential::run(approval, initial_memory, vec![], 5000, |_, _, _| {});
    let expected_issue: Vec<_> = sw
        .trace
        .iter()
        .filter_map(|r| match r.event {
            TraceKind::Issue { pc } => Some((r.cycle, pc)),
            _ => None,
        })
        .collect();
    let mut expected_writes = vec![];
    let mut expected_stores = vec![];
    for record in &sw.trace {
        match &record.event {
            TraceKind::Writeback(result) => {
                let kind = match result.destination.bank {
                    Bank::Scalar => 0,
                    Bank::Predicate => 1,
                    Bank::Branch => 2,
                    Bank::Lc => 3,
                    Bank::Vector => 4,
                    other => panic!("unsupported RTL trace bank {other:?}"),
                };
                expected_writes.push((
                    result.ready_cycle,
                    kind,
                    u128::from(result.destination.index),
                    result.value,
                ));
            }
            TraceKind::Publication(data) => {
                assert_eq!(data.space, AddressSpace::Local(0));
                let mut word = [0; 32];
                word[..data.bytes.len()].copy_from_slice(&data.bytes);
                expected_stores.push((
                    record.cycle,
                    u128::from(data.base),
                    data.bytes.len() as u128,
                    std::array::from_fn(|i| {
                        u64::from_le_bytes(word[i * 8..i * 8 + 8].try_into().unwrap())
                    }),
                ));
            }
            _ => {}
        }
    }
    let mut hw_issue = vec![];
    let mut hw_writes = vec![];
    let mut hw_stores = vec![];
    let mut registers = [0u64; 64];
    let mut branches = [0u64; 8];
    let mut vectors = [[0u64; 4]; 32];
    let mut counter = None;
    let mut predicates = 1;
    let mut memory = vec![0u8; LOCAL_BYTES as usize];
    let mut fault = None;
    let mut cycles = None;
    for line in text.lines() {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let number = |n: usize| fields[n].parse::<u128>().unwrap();
        match fields.first().copied() {
            Some("ISSUE") => hw_issue.push((number(1), number(2) as usize)),
            Some("REG") => registers[number(1) as usize] = number(2) as u64,
            Some("BREG") => branches[number(1) as usize] = number(2) as u64,
            Some("VREG") => vectors[number(1) as usize] = hex_vector(fields[2]),
            Some("LC") => counter = Some(number(1) as u64),
            Some("MEM") => {
                let offset = number(1) as usize * 8;
                memory[offset..offset + 8].copy_from_slice(&(number(2) as u64).to_le_bytes());
            }
            Some("PRED") => predicates = number(1) as u16,
            Some("CYCLES") => cycles = Some(number(1)),
            Some("WB") => {
                hw_writes.push((number(1), number(2), number(3), [number(4) as u64, 0, 0, 0]))
            }
            Some("VWB") => hw_writes.push((number(1), 4, number(2), hex_vector(fields[3]))),
            Some("STORE") => hw_stores.push((
                number(1),
                number(2),
                number(3),
                [
                    number(4) as u64 & (u64::MAX >> (64 - number(3) * 8)),
                    0,
                    0,
                    0,
                ],
            )),
            Some("VSTORE") => hw_stores.push((number(1), number(2), 32, hex_vector(fields[3]))),
            Some("FAULT_CONTEXT") => fault = Some((number(1), number(2), number(3), number(4))),
            _ => {}
        }
    }
    match (&sw.stop, expected_fault) {
        (ExecutionStop::Halted, None) => assert_eq!(fault, None),
        (ExecutionStop::Architectural(saved), Some(cause)) => {
            assert_eq!(saved.cause, cause);
            let (pc, issued, ready, code) = fault.unwrap();
            assert_eq!(
                (pc, issued, code),
                (saved.pc as u128, saved.detected_cycle, cause as u128)
            );
            assert_eq!(Some(ready), cycles);
            assert_eq!(ready, saved.ready_cycle);
        }
        other => panic!("{name}: {other:?}"),
    }
    assert_eq!(hw_issue, expected_issue, "{name} issue order");
    expected_writes.sort_unstable();
    hw_writes.sort_unstable();
    assert_eq!(hw_writes, expected_writes, "{name} writebacks");
    // Disjoint stores visible at the same boundary have no architectural order.
    expected_stores.sort_unstable();
    hw_stores.sort_unstable();
    assert_eq!(hw_stores, expected_stores, "{name} store publications");
    assert_eq!(cycles, Some(sw.snapshot.cores[0].cycle), "{name} cycles");
    let context = &sw.snapshot.contexts[0];
    let bank = context
        .suspended
        .as_ref()
        .map_or(&context.bank, |saved| &saved.bank);
    assert_eq!(registers, bank.registers.scalar, "{name} registers");
    assert_eq!(branches, bank.registers.branch, "{name} branch registers");
    assert_eq!(vectors, bank.registers.vector, "{name} vector registers");
    assert_eq!(
        std::array::from_fn(|i| predicates & (1 << i) != 0),
        bank.registers.predicate,
        "{name} predicates"
    );
    assert_eq!(counter, Some(bank.registers.lc), "{name} loop counter");
    let local = sw
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(memory, local.bytes, "{name} local memory");
    sw
}

fn local(base: u64, words: &[u32]) -> MemoryBytes {
    MemoryBytes {
        space: AddressSpace::Local(0),
        base,
        bytes: words.iter().flat_map(|word| word.to_le_bytes()).collect(),
    }
}

fn binary32(op: u32, a: u32, b: u32, c: u32) -> u32 {
    let (a, b, c) = (f32::from_bits(a), f32::from_bits(b), f32::from_bits(c));
    let value = match op {
        0 => a + b,
        1 => a - b,
        2 => a * b,
        3 => a.mul_add(b, c),
        _ => unreachable!(),
    };
    if value.is_nan() {
        0x7fc0_0000
    } else {
        value.to_bits()
    }
}

#[test]
fn fetched_vector_hardware_matches_both_engines() {
    let profile = MachineProfile::reference();
    let (work, bench) = build_bench(FetchProfile::Binary32);
    let fetch = (&*work, &*bench, FetchProfile::Binary32);
    let a = [
        0x3f80_0000,
        0x8000_0000,
        1,
        0x7f80_0000,
        0x7f80_0001,
        0x3f80_0001,
        0x7f7f_ffff,
        0x8000_0000,
    ];
    let b = [
        0x3380_0000,
        0x8000_0000,
        0x3f00_0000,
        0,
        0x7f80_0000,
        0x3f7f_fffe,
        0x4000_0000,
        0x3f80_0000,
    ];
    let c = [
        0x8000_0000,
        0x8000_0000,
        1,
        0xff80_0000,
        0,
        0xbf80_0000,
        0xff7f_ffff,
        0x8000_0000,
    ];

    let source = "
{movi 1,0,0; movi 2,0,0 [1]; vfma 9,0,0}
{vld 0,1,1; vld 1,2,0 [0,268435424]; movi 10,0,1; movi 11,0,20; vbcast 2,0,0 [1]; nop.n 0,0,1}
{vld 3,2,0 [65568]; cmp.eq 2,0,0; movi 16,0,32 [2]}
{vld 4,2,63; fadd 12,0,0 [1]}
{vadd 5,0,1 [1]}
{vsub 6,0,1 [1]}
{vmul 7,0,1 [1]}
{vfma 8,0,1 [1051649]}
{vfma 2,0,1}
{vst 5,2,0 [0,64]; vst 6,16,0; fsub 13,0,0 [1]}
{vst 7,2,0 [0,128]; (p3) vst 0,16,0; fmul 14,0,0 [1]}
{vst 8,2,0 [0,160]; fma 15,0,0 [1]}
{vst 2,2,0 [0,192]; vext 8,8,0 [81]}
{vext 18,0,0 [81]}
{vext 19,1,0 [81]}
{vext 20,3,0 [81]}
{fma 21,18,19 [1069057]}
{nop.n 0,0,3}
{ld.lsd 0,0,0; fadd 0,0,0 [1]}
{br.call @leaf}
{halt 0,0,0}
leaf:
{br.ret 0,0,0}";
    let run = compare(
        fetch,
        "binary32 and dual M lanes",
        &executable(source, &profile),
        None,
        vec![local(0, &a), local(32, &b), local(64, &c)],
    );
    let memory = &run
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap()
        .bytes;
    for op in 0..4 {
        for lane in 0..8 {
            let start = 128 + op * 32 + lane * 4;
            assert_eq!(
                u32::from_le_bytes(memory[start..start + 4].try_into().unwrap()),
                binary32(op as u32, a[lane], b[lane], c[lane]),
                "op {op} lane {lane}",
            );
        }
    }
    assert_eq!(
        run.snapshot.contexts[0].bank.registers.scalar[8],
        0xa880_0000
    );

    for source in [
        "{movi 1,0,1}\n{vadd 2,0,0 [1]}\n{vld 3,1,1; addi 8,0,7; vbcast 4,0,0 [1]}\n{nop.n 0,0,3}\n{halt 0,0,0}",
        "{movi 1,0,8}\n{vld 0,0,0}\n{nop.n 0,0,2}\n{vst 0,0,1; ld.lsd 8,1,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
    ] {
        compare(
            fetch,
            "vector fault cancels bundle",
            &executable(source, &profile),
            Some(Cause::Data),
            vec![local(0, &a)],
        );
    }

    for (source, diagnostic) in [
        (
            "{vadd 1,0,0 [3]}\n{nop.n 0,0,4}\n{halt 0,0,0}",
            "cannot issue vadd",
        ),
        (
            "{fadd 1,0,0 [1]; fadd 2,0,0 [1]}\n{nop.n 0,0,4}\n{halt 0,0,0}",
            "slot capacity",
        ),
    ] {
        let bytes = executable(source, &profile);
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        let approval = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap();
        assert!(
            matches!(ScalarFetchImage::from_verified_for(&approval, FetchProfile::Binary32),
            Err(message) if message.contains(diagnostic))
        );
    }

    let kernel = "map_mul";
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = work.join("map_mul-c.elf");
    let result = Command::new(env!("CARGO_BIN_EXE_strata"))
        .current_dir(root)
        .arg("compile-v1")
        .arg("examples/v1-loop-opt/vector.c")
        .arg(kernel)
        .arg(&output)
        .args(["--regalloc", "global", "--v1-loop-opt", "vector"])
        .output()
        .unwrap();
    let diagnostics = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{diagnostics}");
    assert!(
        diagnostics.contains(&format!("V1 vector selected {kernel}")),
        "{diagnostics}"
    );
    let bytes = fs::read(output).unwrap();
    for n in [0, 8, 9] {
        check_compiled_vector(fetch, "map_mul-c", kernel, &bytes, n);
    }
}

#[test]
#[ignore = "scripts/test_v1_loop_opt.py supplies compiled native frontend images"]
fn fetched_vector_hardware_matches_native_frontends() {
    let fixtures = PathBuf::from(std::env::var_os("STRATA_V1_LOOP_FIXTURES").unwrap());
    let (work, bench) = build_bench(FetchProfile::Binary32);
    let fetch = (&*work, &*bench, FetchProfile::Binary32);
    for (language, kernel) in [("c", "map_mul"), ("rs", "dot")] {
        let bytes = fs::read(fixtures.join(format!("{kernel}-{language}-vector.elf"))).unwrap();
        let label = format!("{kernel}-{language}-native");
        for n in [0, 8, 9] {
            check_compiled_vector(fetch, &label, kernel, &bytes, n);
        }
    }
}

fn check_compiled_vector(
    fetch: (&Path, &Path, FetchProfile),
    label: &str,
    kernel: &str,
    bytes: &[u8],
    n: u32,
) {
    let profile = MachineProfile::reference();
    let lhs = [
        16_777_216.0f32,
        1.0,
        -16_777_216.0,
        -2.0,
        1.5,
        0.125,
        4.0,
        -3.0,
    ];
    let lhs: Vec<_> = lhs.iter().cycle().take(16).map(|x| x.to_bits()).collect();
    let rhs = [1.0f32.to_bits(); 16];
    let canary = [0xdead_beef; 16];
    let run = compare(
        fetch,
        kernel,
        bytes,
        None,
        vec![
            local(0x4000, &[n, 0]),
            local(0x4100, &lhs),
            local(0x4200, &rhs),
            local(0x4400, &canary),
        ],
    );
    let image = InspectedImage::parse(bytes, &profile).unwrap();
    let ops = run
        .trace
        .iter()
        .filter_map(|record| match record.event {
            TraceKind::Issue { pc } => image.structure().bundles().get(&pc),
            _ => None,
        })
        .flat_map(|bundle| bundle.instructions.iter().map(|inst| inst.opcode));
    let executed: Vec<_> = ops.collect();
    assert_eq!(
        executed.iter().filter(|&&op| op == Opcode::Vmul).count(),
        (n / 8) as usize
    );
    assert_eq!(
        executed.iter().filter(|&&op| op == Opcode::Fmul).count(),
        (n % 8) as usize
    );
    let n = n as usize;
    let mut sum = 0.0f32;
    let mut result = canary;
    for i in 0..n {
        let product = binary32(2, lhs[i], rhs[i], 0);
        sum += f32::from_bits(product);
        if kernel == "map_mul" {
            result[i] = product;
        }
    }
    assert_eq!(
        run.snapshot.contexts[0].bank.registers.scalar[8],
        if kernel == "dot" {
            u64::from(sum.to_bits())
        } else {
            n as u64
        },
    );
    let mem = &run
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap()
        .bytes;
    assert_eq!(&mem[0x4400..0x4440], local(0, &result).bytes);
    println!(
        "V1_VECTOR_RTL {label} n={n} cycles={}",
        run.snapshot.cores[0].cycle
    );
}

#[test]
fn binary32_pipeline_matches_independent_ieee_arithmetic() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("build/rtl-binary32-oracle");
    fs::create_dir_all(&work).unwrap();
    let bench = work.join("binary32.vvp");
    let build = Command::new("iverilog")
        .current_dir(root)
        .args(["-g2012", "-s", "tb_strata_binary32", "-o"])
        .arg(&bench)
        .args(["rtl/strata_binary32.sv", "rtl/tb_strata_binary32.sv"])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let mut data = String::new();
    let mut count = 0;
    let mut append = |op, a, b, c| {
        writeln!(
            data,
            "{op:x} {a:08x} {b:08x} {c:08x} {:08x}",
            binary32(op, a, b, c)
        )
        .unwrap();
        count += 1;
    };
    let edges = [
        0,
        0x8000_0000,
        1,
        0x8000_0001,
        0x007f_ffff,
        0x0080_0000,
        0x3380_0000,
        0x3f00_0000,
        0x3f7f_fffe,
        0x3f80_0000,
        0x3f80_0001,
        0xbf80_0000,
        0x7f7f_ffff,
        0xff7f_ffff,
        0x7f80_0000,
        0xff80_0000,
        0x7f80_0001,
        0xffc0_0012,
    ];
    for a in edges {
        for b in edges {
            for op in 0..3 {
                append(op, a, b, 0);
            }
            for c in edges {
                append(3, a, b, c);
            }
        }
    }
    let mut seed = 0xd2f9_627au32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for i in 0..12000 {
        let a = next();
        let b = next();
        let ab = f32::from_bits(a) * f32::from_bits(b);
        // Mix unrelated exponents with fused near-cancellation across the
        // exponent domain, including products rounding to zero or infinity.
        let c = if i % 2 == 0 { next() } else { (-ab).to_bits() };
        append(i % 4, a, b, c);
        append(3, a, b, c);
    }
    fs::write(work.join("vectors.hex"), data).unwrap();
    let result = Command::new("vvp")
        .current_dir(&work)
        .arg(bench)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success(), "{stdout}");
    assert!(stdout.contains(&format!("CHECKED {count}")), "{stdout}");
    println!("V1_BINARY32_RTL {count} comparisons");
}

#[path = "support/v1_crypto_answers.rs"]
mod crypto_answers;

fn local_bytes(base: u64, bytes: Vec<u8>) -> MemoryBytes {
    MemoryBytes {
        space: AddressSpace::Local(0),
        base,
        bytes,
    }
}

fn aes_field_mul(a: u8, b: u8) -> u8 {
    let mut polynomial = (0..8)
        .filter(|i| (b >> i) & 1 != 0)
        .fold(0u16, |sum, i| sum ^ (u16::from(a) << i));
    for i in (8..15).rev() {
        if (polynomial >> i) & 1 != 0 {
            polynomial ^= 0x11b << (i - 8);
        }
    }
    polynomial as u8
}

fn aes_mix_reference(state: &[u8], inverse: bool) -> Vec<u8> {
    let coefficients = if inverse {
        [14, 11, 13, 9]
    } else {
        [2, 3, 1, 1]
    };
    let (columns, remainder) = state.as_chunks::<4>();
    assert!(remainder.is_empty());
    columns
        .iter()
        .flat_map(|column| {
            (0..4).map(move |row| {
                coefficients
                    .iter()
                    .enumerate()
                    .fold(0, |acc, (i, &coefficient)| {
                        acc ^ aes_field_mul(coefficient, column[(row + i) % 4])
                    })
            })
        })
        .collect()
}

fn aes_round_reference(state: &[u8], key: &[u8], inverse: bool, last: bool) -> Vec<u8> {
    // Compute the substitution algebraically without using the RTL lookup
    // table or inverse-affine factorization.
    let mut sbox = [0; 256];
    let mut inverse_sbox = [0; 256];
    for value in 0..=u8::MAX {
        let mut reciprocal = 1;
        for _ in 0..254 {
            reciprocal = aes_field_mul(reciprocal, value);
        }
        let substituted = reciprocal
            ^ reciprocal.rotate_left(1)
            ^ reciprocal.rotate_left(2)
            ^ reciprocal.rotate_left(3)
            ^ reciprocal.rotate_left(4)
            ^ 0x63;
        sbox[value as usize] = substituted;
        inverse_sbox[substituted as usize] = value;
    }
    let table = if inverse { &inverse_sbox } else { &sbox };
    let mut shifted = Vec::with_capacity(32);
    let (blocks, remainder) = state.as_chunks::<16>();
    assert!(remainder.is_empty());
    for block in blocks {
        for i in 0..16 {
            let row = i % 4;
            let column = i / 4;
            let column = if inverse {
                (column + 4 - row) % 4
            } else {
                (column + row) % 4
            };
            shifted.push(table[block[4 * column + row] as usize]);
        }
    }
    let mixed = if last {
        shifted
    } else {
        aes_mix_reference(&shifted, inverse)
    };
    mixed.iter().zip(key).map(|(a, b)| a ^ b).collect()
}

#[test]
fn fetched_crypto_pipeline_matches_polynomial_and_round_oracles() {
    let (work, bench) = build_bench(FetchProfile::Crypto);
    let fetch = (&*work, &*bench, FetchProfile::Crypto);
    let profile = MachineProfile::reference();
    let mut code = String::from(
        "{movi 4,0,0 [2]; movi 5,0,8 [2]}\n\
         {ld.lsd 2,4,0; ld.lsd 3,5,0; cmp.eq 2,0,0}\n\
         {vld 1,0,0; vld 2,0,0 [0,32]}\n\
         {(p3) crc32c 13,0,0}\n\
         {vadd 3,0,0 [1]}\n\
         {vld 26,0,0; vld 27,0,0 [0,32]; movi 10,0,17; movi 11,0,18; vbcast 21,0,0 [1]; aesenc 6,1,2; nop.n 0,0,1}\n\
         {crc32c 12,2,3}\n\
         {aesenclast 7,1,2}\n\
         {aesdec 8,1,2}\n\
         {aesdeclast 9,1,2}\n\
         {(p3) aesenc 14,1,2}\n\
         {nop.n 0,0,1}\n\
         {crc32c 0,2,3}\n\
         {br.call @store}\n\
         {halt 0,0,0}\nstore:\n",
    );
    // Check simultaneous AES/M writeback and a post-increment immediately
    // consumed by the next M operation. Store the first four results.
    code.push_str("{movi 6,0,0 [8]}\n");
    let mut seed = 0xc3a5_f96du32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as u8
    };
    let mut initial = vec![0u8; 7680];
    let mut expected = vec![];
    for group in 0..16 {
        let base = if group == 0 {
            0
        } else {
            4096 + (group - 1) * 64
        };
        if group != 0 {
            writeln!(
                code,
                "{{vld 1,0,0 [0,{base}]; vld 2,0,0 [0,{}]}}",
                base + 32,
            )
            .unwrap();
            code.push_str("{nop.n 0,0,2}\n{aesenc 6,1,2}\n{aesenclast 7,1,2}\n{aesdec 8,1,2}\n{aesdeclast 9,1,2}\n{nop.n 0,0,2}\n");
        }
        for i in 0..32 {
            initial[base + i] = if i < 16 {
                (16 * group + i) as u8
            } else {
                random()
            };
            initial[base + 32 + i] = random();
        }
        for (mode, rd) in (6..=9).enumerate() {
            expected.extend(aes_round_reference(
                &initial[base..base + 32],
                &initial[base + 32..base + 64],
                mode >= 2,
                mode % 2 == 1,
            ));
            writeln!(code, "{{vst {rd},6,1}}").unwrap();
        }
    }
    // Exercise every linear input bit of the CRC mapping, including its seed.
    for bit in 0..96 {
        let (seed, data) = if bit < 32 {
            (1u32 << bit, 0)
        } else {
            (0, 1u64 << (bit - 32))
        };
        let input = 6144 + bit * 16;
        initial[input..input + 8].copy_from_slice(&u64::from(seed).to_le_bytes());
        initial[input + 8..input + 16].copy_from_slice(&data.to_le_bytes());
        writeln!(
            code,
            "{{movi 4,0,0 [{}]; movi 5,0,8 [{}]}}",
            input / 64,
            input / 64
        )
        .unwrap();
        // The low six bits of the two load addresses vary within the line.
        writeln!(
            code,
            "{{addi 4,4,{} [0]; addi 5,5,{} [0]}}",
            input % 64,
            input % 64
        )
        .unwrap();
        code.push_str("{ld.lsd 2,4,0; ld.lsd 3,5,0}\n{nop.n 0,0,2}\n{crc32c 15,2,3}\n{nop.n 0,0,1}\n{st.lsd 15,6,0; addi 6,6,8}\n");
        expected.extend(
            u64::from(crypto_answers::crc32c_update(seed, &data.to_le_bytes())).to_le_bytes(),
        );
    }
    code.push_str("{br.ret 0,0,0}");
    let state = 0xdead_beef_1234_5678u64;
    let data = 0xf01e_23d4_5b6c_79a8u64;
    initial[128..136].copy_from_slice(&state.to_le_bytes());
    initial[136..144].copy_from_slice(&data.to_le_bytes());
    let run = compare(
        fetch,
        "mixed X/F/M pipeline",
        &executable(&code, &profile),
        None,
        vec![local_bytes(0, initial)],
    );
    let bank = &run.snapshot.contexts[0].bank.registers;
    assert_eq!(
        bank.scalar[12],
        u64::from(crypto_answers::crc32c_update(
            state as u32,
            &data.to_le_bytes()
        ))
    );
    assert_eq!(bank.scalar[13], 0);
    assert_eq!(bank.vector[14], [0; 4]);
    let local = run
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(&local.bytes[512..512 + expected.len()], expected.as_slice());
    let readiness = |bank, index| {
        run.trace
            .iter()
            .find_map(|r| match &r.event {
                TraceKind::Writeback(result)
                    if result.destination.bank == bank && result.destination.index == index =>
                {
                    Some(result.ready_cycle)
                }
                _ => None,
            })
            .unwrap()
    };
    // Four older vector writes and one CRC publish at cycle nine. The two M
    // lanes and X yield three of those vector writes, and F yields the fourth.
    for rd in [3, 6, 26, 27] {
        assert_eq!(readiness(Bank::Vector, rd), 9);
    }
    assert_eq!(readiness(Bank::Scalar, 12), 9);
    println!("V1_CRYPTO_RTL rounds=64 crc_basis=96");
}

#[test]
fn fetched_crypto_runs_standard_round_trips_and_precise_faults() {
    // Keep separate scratch directories because these full-capacity tests
    // can run concurrently under the ordinary Rust test runner.
    let (work, bench) = build_bench_in(FetchProfile::Crypto, "-faults");
    let fetch = (&*work, &*bench, FetchProfile::Crypto);
    let profile = MachineProfile::reference();
    let (plain, cipher, keys) = crypto_answers::aes_known_answer();
    let xor = |data: &[u8], key: &[u8]| data.iter().zip(key).map(|(a, b)| a ^ b).collect();
    let mut code = String::from("{vld 0,0,0; vld 1,0,0 [0,32]}\n{nop.n 0,0,2}\n");
    for step in 1..=10 {
        let (enc, dec) = if step == 10 {
            ("aesenclast", "aesdeclast")
        } else {
            ("aesenc", "aesdec")
        };
        let key = (step - 1) * 64 + 128;
        writeln!(code, "{{vld 2,0,0 [0,{key}]; vld 3,0,0 [0,{}]}}", key + 32).unwrap();
        writeln!(code, "{{nop.n 0,0,2}}\n{{{enc} 0,0,2}}\n{{{dec} 1,1,3}}").unwrap();
    }
    code.push_str("{nop.n 0,0,2}\n{vst 0,0,0 [0,1024]; vst 1,0,0 [0,1056]}\n{halt 0,0,0}");
    let mut round_keys = vec![];
    for step in 1..=10 {
        round_keys.extend(&keys[32 * step..32 * (step + 1)]);
        let reverse = 10 - step;
        let key = &keys[32 * reverse..32 * (reverse + 1)];
        if step == 10 {
            round_keys.extend(key);
        } else {
            round_keys.extend(aes_mix_reference(key, true));
        }
    }
    let run = compare(
        fetch,
        "AES-128 two-block known answer and inverse cipher",
        &executable(&code, &profile),
        None,
        vec![
            local_bytes(0, xor(&plain, &keys[..32])),
            local_bytes(32, xor(&cipher, &keys[320..])),
            local_bytes(128, round_keys),
        ],
    );
    let local = run
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(&local.bytes[1024..1056], cipher);
    assert_eq!(&local.bytes[1056..1088], plain);

    for op in ["crc32c", "aesdeclast"] {
        let src = format!(
            "{{movi 4,0,1}}\n{{aesenc 1,0,0}}\n{{crc32c 7,4,4}}\n\
             {{vld 5,4,0; addi 8,0,1; {op} 2,0,0}}\n\
             {{nop.n 0,0,2}}\n{{halt 0,0,0}}"
        );
        let run = compare(
            fetch,
            "cancel X and drain older results",
            &executable(&src, &profile),
            Some(Cause::Data),
            vec![],
        );
        let saved = run.snapshot.contexts[0].suspended.as_ref().unwrap();
        let registers = &saved.bank.registers;
        assert_eq!(registers.vector[1], [0x6363_6363_6363_6363; 4]);
        assert_eq!(
            registers.scalar[7],
            u64::from(crypto_answers::crc32c_update(1, &1u64.to_le_bytes()))
        );
        assert_eq!(registers.vector[2], [0; 4]);
        assert_eq!(registers.scalar[2], 0);
        assert_eq!(registers.scalar[8], 0);
        assert_eq!(saved.fault.detected_cycle, 4);
        assert_eq!(saved.fault.ready_cycle, 5);
    }

    let approve = |source| {
        let bytes = executable(source, &profile);
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap()
    };
    let approval = approve("{aesenc 1,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}");
    for profile in [FetchProfile::Scalar, FetchProfile::Binary32] {
        assert!(
            matches!(ScalarFetchImage::from_verified_for(&approval, profile),
            Err(message) if message.contains("cannot issue aesenc"))
        );
    }
    let approval = approve("{sha256r 1,0,0}\n{nop.n 0,0,8}\n{halt 0,0,0}");
    assert!(
        matches!(ScalarFetchImage::from_verified_for(&approval, FetchProfile::Crypto),
        Err(message) if message.contains("cannot issue sha256r"))
    );
}

#[test]
#[ignore = "scripts/test_v1_workload_compiler.py supplies verified workload images"]
fn fetched_crypto_matches_compiled_c_and_rust_workloads() {
    let fixtures = PathBuf::from(std::env::var_os("STRATA_V1_WORKLOAD_DIR").unwrap());
    let (work, bench) = build_bench_in(FetchProfile::Crypto, "-compiled");
    let fetch = (&*work, &*bench, FetchProfile::Crypto);
    let crc_input = b"123456789abcdef!";
    let (plain, cipher, keys) = crypto_answers::aes_known_answer();
    for lang in ["c", "rs"] {
        let label = format!("crc-{lang}");
        let image = fs::read(fixtures.join(format!("{label}.elf"))).unwrap();
        for bytes in [0, 7, 8, 9, 15] {
            let run = compare(
                fetch,
                &label,
                &image,
                None,
                vec![
                    local(0x7000, &[bytes as u32, 0]),
                    local_bytes(0x7100, crc_input.to_vec()),
                ],
            );
            assert_eq!(
                run.snapshot.contexts[0].bank.registers.scalar[8],
                u64::from(crypto_answers::crc32c_expected(&crc_input[..bytes])),
            );
            println!(
                "V1_CRYPTO_WORKLOAD {label} n={bytes} cycles={}",
                run.snapshot.cores[0].cycle
            );
        }
        let label = format!("aes-{lang}");
        let image = fs::read(fixtures.join(format!("{label}.elf"))).unwrap();
        for blocks in [0, 1, 2] {
            let run = compare(
                fetch,
                &label,
                &image,
                None,
                vec![
                    local(0x7200, &[blocks as u32, 0]),
                    local_bytes(0x7300, plain.clone()),
                    local_bytes(0x7500, keys.clone()),
                    local_bytes(0x7800, vec![0xa5; 40]),
                ],
            );
            let size = blocks * 16;
            assert_eq!(
                run.snapshot.contexts[0].bank.registers.scalar[8],
                blocks as u64
            );
            let local = run
                .snapshot
                .memory
                .iter()
                .find(|m| m.space == AddressSpace::Local(0))
                .unwrap();
            assert_eq!(&local.bytes[0x7800..0x7800 + size], &cipher[..size]);
            assert_eq!(&local.bytes[0x7800 + size..0x7828], &vec![0xa5; 40 - size]);
            println!(
                "V1_CRYPTO_WORKLOAD {label} n={blocks} cycles={}",
                run.snapshot.cores[0].cycle
            );
        }
    }
}
