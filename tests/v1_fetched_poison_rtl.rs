#[path = "support/v1_fetched.rs"]
mod fetched;

use std::{fs, process::Command};

use fetched::{build_bench, build_bench_in, compare, executable, local};
use strata64::v1::{
    Bank, assembly,
    execution::TraceKind,
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{CODE_WORDS, FetchProfile, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

const POISON: FetchProfile = FetchProfile::Poison;

#[test]
fn poison_flows_through_latency_paths_without_numeric_faults() {
    let (work, bench) = build_bench(POISON);
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 1,0,1}
        {ld.s 8,1,0; ld.s 9,0,0}
        {nop.n 0,0,2}
        {cmp.eq 2,0,0; cmp.eq 4,0,0}
        {cmp.ne 2,8,0 [3]; cmp.eq 2,0,0 [3]; vbcast 1,8,0 [1]; varint.d 19,8,8}
        {sel 10,8,9 [2]; sel 11,8,9 [4]}
        {mulhu 12,9,8; varint.len 13,8,8; fmul 14,8,9 [1]; aesenc 3,1,0}
        {vrcp 2,1,0 [1]; vext 15,1,0 [1]; varint.e 16,8,0}
        {mul 18,8,9; mov 17,11,0; sha256r 4,1,0}
        {vmatchlen 20,1,0}
        {nop.n 0,0,3}
        {ld.s 8,0,0}
        {nop.n 0,0,2}
        {halt 0,0,0}
        ",
        &profile,
    );
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let Err(error) = ScalarFetchImage::from_verified_for(&approval, FetchProfile::StoreBuffer)
    else {
        panic!("store-only profile admitted a speculative load");
    };
    assert!(error.contains("ld.s"));
    let run = compare(
        (&work, &bench, POISON),
        "poison-mixed-latencies",
        &bytes,
        None,
        vec![local(0, &[0x4000_0000, 0])],
    );
    let regs = &run.snapshot.contexts[0].bank.registers;
    assert_eq!(regs.scalar[8..11], [0x4000_0000; 3]);
    assert!(!regs.predicate[2] && !regs.predicate[3] && regs.predicate[4]);
    assert_eq!(
        regs.scalar_poison,
        std::array::from_fn(|r| (11..=20).contains(&r))
    );
    assert_eq!(
        regs.vector_poison,
        std::array::from_fn(|v| (1..=4).contains(&v))
    );
    assert!(regs.scalar[11..=20].iter().all(|&v| v == 0));
    assert_eq!(regs.vector[1..=4], [[0; 4]; 4]);
    assert!(run.trace.iter().any(|event| matches!(&event.event,
        TraceKind::Writeback(w) if w.destination.bank==Bank::Scalar
            && w.destination.index==8 && w.ready_cycle==5 && w.poisoned)));
    println!("V1_POISON_ARITHMETIC scalar_outputs=10 vector_outputs=4 varints=3");
}

#[test]
fn speculative_check_selects_precise_recovery_without_consuming_origin() {
    let (work, bench) = build_bench_in(POISON, "-check");
    let profile = MachineProfile::reference();
    for (base, expected, cycles) in [(0, 23, 7), (1, 19, 9)] {
        let bytes = executable(
            &format!(
                "{{movi 1,0,{base}}}\n{{ld.s 8,1,0}}\n{{nop.n 0,0,2}}\n\
                 {{(p1) chk.s 8,@slow}}\n{{chk.s 8,@slow}}\n\
                 {{movi 9,0,23}}\n{{halt 0,0,0}}\n\
                 slow:\n{{movi 9,0,19}}\n{{halt 0,0,0}}"
            ),
            &profile,
        );
        let run = compare(
            (&work, &bench, POISON),
            if base == 0 {
                "clean-check"
            } else {
                "taken-poison-check"
            },
            &bytes,
            None,
            vec![local(0, &[37, 0])],
        );
        let regs = &run.snapshot.contexts[0].bank.registers;
        assert_eq!(regs.scalar[9], expected);
        assert_eq!(regs.scalar_poison[8], base != 0);
        assert!(run.trace.iter().any(
            |record| record.cycle == cycles && matches!(&record.event, TraceKind::Issue { .. })
        ));
    }
    println!("V1_POISON_CHECK clean_taken_false_guard=true");
}

#[test]
fn failed_speculative_loads_bind_poison_to_preissue_physical_destinations() {
    let (work, bench) = build_bench_in(POISON, "-rotating");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 8,0,1}
        {loop.set 0,8,1}
        body:
        {ld.s 32,8,0; br.ctop @body}
        {nop.n 0,0,2}
        {mov 9,32,0; mov 10,33,0}
        {halt 0,0,0}
        ",
        &profile,
    );
    let run = compare(
        (&work, &bench, POISON),
        "poison-rotating-m-load",
        &bytes,
        None,
        vec![],
    );
    let regs = &run.snapshot.contexts[0].bank.registers;
    assert_eq!(regs.rrb, 63);
    assert_eq!(
        regs.scalar_poison,
        std::array::from_fn(|r| [9, 10, 32, 63].contains(&r))
    );
    println!("V1_POISON_ROTATION delayed_physical_destinations=2");
}

#[test]
fn poisoned_address_fault_takes_precedence_over_later_invalid_subaccess() {
    let (work, bench) = build_bench_in(POISON, "-fault");
    let profile = MachineProfile::reference();
    // The production verifier prevents unchecked dependent memory operations.
    // Direct testbench input challenges hardware cancellation and fault priority.
    for (bundle, cause) in [
        ("ld.s 9,8,0; ld.lsd 10,1,0; addi 11,0,5", 3),
        ("ld.lsd 10,1,0; ld.s 9,8,0; addi 11,0,5", 1),
    ] {
        let code = format!(
            "{{movi 1,0,1}}\n{{ld.s 8,1,0}}\n{{nop.n 0,0,2}}\n{{{bundle}}}\n{{nop.n 0,0,2}}\n{{halt 0,0,0}}"
        );
        let bytes = executable(&code, &profile);
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        let Err(error) = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        ) else {
            panic!("unchecked dependent address received approval");
        };
        assert!(error.to_string().contains("speculative dependency"));
        let words = assembly::assemble(&code, profile.bundle_limits()).unwrap();
        let text: String = words.iter().map(|word| format!("{word:08x}\n")).collect();
        fs::write(work.join("build/core.hex"), text).unwrap();
        fs::write(
            work.join("build/core.targets.hex"),
            "00000000\n".repeat(CODE_WORDS / 32),
        )
        .unwrap();
        let output = Command::new("vvp")
            .current_dir(&work)
            .arg(&bench)
            .args(["+native", "+fault"])
            .output()
            .unwrap();
        let log = String::from_utf8(output.stdout).unwrap();
        assert!(output.status.success(), "{log}");
        assert!(
            log.lines()
                .any(|line| line == format!("FAULT_CONTEXT 3 5 5 {cause}")),
            "{log}"
        );
        assert!(log.lines().any(|line| line == "POISON_REG 0 8"));
        assert!(log.lines().all(|line| line != "POISON_REG 0 9"));
        assert!(log.lines().any(|line| line == "REG 11 0"));
    }
    println!("V1_POISON_FAULT both_m_slot_orders=true");
}
