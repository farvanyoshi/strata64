#[path = "support/v1_differential.rs"]
mod differential;

use std::{fmt::Write, fs, path::Path, process::Command};
use strata64::v1::{
    Bank, assembly,
    deployment::{Deployment, ProofInputs},
    diagnostic::Cause,
    execution::{AddressSpace, ExecutionStop, TraceKind},
    image::InspectedImage,
    image_writer::{ImageSegment, ImageSpec, SegmentContents},
    profile::MachineProfile,
    rtl_scalar::{CODE_WORDS, LOCAL_BYTES, ScalarFetchImage},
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

#[test]
fn fetched_scalar_hardware_runs_verified_v1_bytes_and_faults() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("build/v1-fetched-rtl");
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
            "-o",
        ])
        .arg(&bench)
        .args([
            "rtl/strata_scalar_issue.sv",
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
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        let approval = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap();
        let payload = ScalarFetchImage::from_verified(&approval).unwrap();
        assert_eq!(payload.image_identity(), image.digest());
        assert_eq!(payload.return_permissions().len(), CODE_WORDS / 32);
        fs::write(inputs.join("core.hex"), hex(payload.words())).unwrap();
        fs::write(
            inputs.join("core.targets.hex"),
            hex(payload.return_permissions()),
        )
        .unwrap();
        let mut hw = Command::new("vvp");
        hw.current_dir(&work)
            .arg(&bench)
            .args(["+native", "+all_memory"]);
        if expected_fault.is_some() {
            hw.arg("+fault");
        }
        let output = hw.output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            output.status.success(),
            "{name}: {}",
            text.lines().rev().take(6).collect::<Vec<_>>().join("\n")
        );

        let sw = differential::run(approval, vec![], vec![], 5000, |_, _, _| {});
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
                        other => panic!("unsupported RTL trace bank {other:?}"),
                    };
                    expected_writes.push((
                        result.ready_cycle,
                        kind,
                        u128::from(result.destination.index),
                        u128::from(result.value[0]),
                    ));
                }
                TraceKind::Publication(data) => {
                    assert_eq!(data.space, AddressSpace::Local(0));
                    let mut word = [0; 8];
                    word[..data.bytes.len()].copy_from_slice(&data.bytes);
                    expected_stores.push((
                        record.cycle,
                        u128::from(data.base),
                        data.bytes.len() as u128,
                        u128::from(u64::from_le_bytes(word)),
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
        let mut counter = None;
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
                Some("LC") => counter = Some(number(1) as u64),
                Some("MEM") => {
                    let offset = number(1) as usize * 8;
                    memory[offset..offset + 8].copy_from_slice(&(number(2) as u64).to_le_bytes());
                }
                Some("CYCLES") => cycles = Some(number(1)),
                Some("WB") => hw_writes.push((number(1), number(2), number(3), number(4))),
                Some("STORE") => hw_stores.push((
                    number(1),
                    number(2),
                    number(3),
                    number(4) & (u128::from(u64::MAX) >> (64 - number(3) * 8)),
                )),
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
        assert_eq!(hw_stores, expected_stores, "{name} store publications");
        assert_eq!(cycles, Some(sw.snapshot.cores[0].cycle), "{name} cycles");
        let context = &sw.snapshot.contexts[0];
        let bank = context
            .suspended
            .as_ref()
            .map_or(&context.bank, |saved| &saved.bank);
        assert_eq!(registers, bank.registers.scalar, "{name} registers");
        assert_eq!(branches, bank.registers.branch, "{name} branch registers");
        assert_eq!(counter, Some(bank.registers.lc), "{name} loop counter");
        let local = sw
            .snapshot
            .memory
            .iter()
            .find(|m| m.space == AddressSpace::Local(0))
            .unwrap();
        assert_eq!(memory, local.bytes, "{name} local memory");
    }
}
