#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{build_bench, build_bench_in, compare, executable, local};
use strata64::v1::{
    Bank,
    diagnostic::Cause,
    execution::TraceKind,
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{FetchProfile, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

const ROTATING: FetchProfile = FetchProfile::Rotating;

#[test]
fn rotating_hardware_counts_epilogue_and_injects_new_logical_stage_zero() {
    let (work, bench) = build_bench(ROTATING);
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 8,0,2}
        {loop.set 0,8,2}
        body:
        {(p8) addi 11,11,1; (p9) addi 12,12,1; br.ctop @body}
        {mov.sr 13,4,0; mov.sr 14,3,0}
        {halt 0,0,0}
        ",
        &profile,
    );
    let run = compare(
        (&work, &bench, ROTATING),
        "short-rotating-loop",
        &bytes,
        None,
        vec![],
    );
    let regs = &run.snapshot.contexts[0].bank.registers;
    assert_eq!((regs.lc, regs.ec, regs.rrb), (0, 1, 61));
    assert_eq!(regs.scalar[11..15], [3, 3, 61, 1]);
    assert_eq!(
        regs.predicate,
        std::array::from_fn(|p| [0, 8, 14, 15].contains(&p))
    );

    let wrap = executable(
        "
        {movi 8,0,0 [1]}
        {loop.set 0,8,0}
        body:
        {(p8) addi 11,11,1; (p15) addi 12,12,1; br.ctop @body}
        {halt 0,0,0}
        ",
        &profile,
    );
    let run = compare(
        (&work, &bench, ROTATING),
        "rotation-wraps-at-sixty-four",
        &wrap,
        None,
        vec![],
    );
    let regs = &run.snapshot.contexts[0].bank.registers;
    assert_eq!((regs.lc, regs.ec, regs.rrb), (0, 0, 0));
    assert_eq!(regs.scalar[11..13], [65, 58]);
    assert_eq!(run.snapshot.cores[0].cycle, 69);
    println!("V1_ROTATE_COUNTERS rotation_modulus=64 epilogue=true stage_predicates=8");
}

#[test]
fn rotating_hardware_binds_all_pipeline_destinations_before_rotating() {
    let (work, bench) = build_bench_in(ROTATING, "-pipelines");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 8,0,1; movi 9,0,3}
        {movi 10,0,0 [1]; movi 11,0,0 [16777216]}
        {movi 35,0,0 [16777216]; movi 34,0,0 [16842752]}
        {movi 40,0,0 [1]; movi 39,0,32 [1]}
        {vbcast 1,11,0 [1]}
        {loop.set 0,8,1}
        body:
        {vld 16,40,0; vgather 26,40,0; mul 32,9,9; fmul 38,35,11 [1]; vrcp 20,1,0 [1]; crc32c 45,0,9; br.ctop @body}
        {nop.n 0,0,5}
        {vext 49,16,0 [3]}
        {halt 0,0,0}
        ", &profile,
    );
    let run = compare(
        (&work, &bench, ROTATING),
        "delayed-writes-across-rotation",
        &bytes,
        None,
        vec![local(
            64,
            &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
        )],
    );
    let regs = &run.snapshot.contexts[0].bank.registers;
    assert_eq!(regs.rrb, 63);
    assert_eq!([regs.scalar[32], regs.scalar[63]], [9, 9]);
    assert_eq!([regs.scalar[38], regs.scalar[37]], [0x40800000, 0x40c00000]);
    assert_eq!([regs.scalar[45], regs.scalar[44]], [0xdb44_8769; 2]);
    assert_eq!(regs.scalar[48], 9);
    assert_eq!(
        regs.vector[16],
        [
            0x0000_0002_0000_0001,
            0x0000_0004_0000_0003,
            0x0000_0006_0000_0005,
            0x0000_0008_0000_0007
        ]
    );
    assert_eq!(regs.vector[26], [0x0000_0001_0000_0001; 4]);
    assert_eq!(regs.vector[25], [0x0000_0009_0000_0009; 4]);
    assert_eq!(regs.vector[20], [0x3f00_0000_3f00_0000; 4]);
    assert_eq!(regs.vector[19], [0x3f00_0000_3f00_0000; 4]);
    let latency_checks = [
        (Bank::Scalar, 32, 10),
        (Bank::Scalar, 38, 11),
        (Bank::Vector, 26, 12),
        (Bank::Vector, 20, 13),
        (Bank::Vector, 19, 14),
    ];
    for (bank, index, cycle) in latency_checks {
        assert!(
            run.trace
                .iter()
                .any(|e| matches!(&e.event, TraceKind::Writeback(w)
            if w.destination.bank==bank && w.destination.index==index && w.ready_cycle==cycle))
        );
    }
    println!("V1_ROTATE_PIPELINES delayed_memory_integer_float_x=true latencies=4");
}

#[test]
fn rotating_hardware_checks_user_special_aliases_and_wrapped_predicate_pairs() {
    let (work, bench) = build_bench_in(ROTATING, "-special");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 10,0,1; movi 11,0,7}
        {mov.rs 4,10,0}
        {movi 32,0,5; movi 33,0,10}
        {cmp.eq 14,0,0 [3]; cmp.ne 14,0,0 [3]}
        {pnot 9,15,0; sel 13,33,32 [15]}
        {mov.rs 3,11,0}
        {mov.rs 2,10,0}
        {bprep 1,@end}
        {mov.rs 9,11,0}
        {mov.sr 14,9,0; mov.sr 15,2,0}
        {nop.n 0,0,4}
        {mov.sr 16,0,0; mov.sr 17,5,0}
        {mov.sr 18,30,0; mov.sr 19,23,0}
        {mov.sr 20,1,0; mov.sr 21,4,0}
        {mov.sr 22,6,0; mov.sr 23,7,0}
        {mov.rs 4,0,0}
        end:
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
    let Err(error) = ScalarFetchImage::from_verified_for(&approval, FetchProfile::BaseInteger)
    else {
        panic!("base loader unexpectedly admitted rotation");
    };
    assert!(error.contains("mov.rs"));
    let run = compare(
        (&work, &bench, ROTATING),
        "user-csr-and-wrapped-pair",
        &bytes,
        None,
        vec![],
    );
    let regs = &run.snapshot.contexts[0].bank.registers;
    assert_eq!(regs.scalar[13..16], [10, 7, 1]);
    assert_eq!(regs.scalar[16], regs.scalar[17] + 4);
    assert_eq!(
        regs.scalar[18],
        u64::from_le_bytes(profile.hash()[..8].try_into().unwrap())
    );
    assert_eq!(regs.scalar[19..24], [1, 0, 1, 0, 0]);
    assert_eq!((regs.lc, regs.ec, regs.rrb), (1, 7, 0));
    assert_eq!(
        regs.predicate,
        std::array::from_fn(|p| [0, 8, 15].contains(&p))
    );
    println!("V1_ROTATE_SPECIAL branch_alias=true wrapped_predicate_pair=true");
}

#[test]
fn cancelled_rotating_branch_retains_mapping_until_prior_writes_drain() {
    let (work, bench) = build_bench_in(ROTATING, "-fault");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 8,0,1; movi 9,0,3}
        {loop.set 0,8,3}
        {mov.rs 4,8,0}
        {mul 32,9,9}
        body:
        {ld.lsd 40,9,0; br.ctop @body}
        {nop.n 0,0,2}
        {halt 0,0,0}
        ",
        &profile,
    );
    let run = compare(
        (&work, &bench, ROTATING),
        "rotating-branch-cancellation",
        &bytes,
        Some(Cause::Data),
        vec![],
    );
    let actual = &run.snapshot.contexts[0]
        .suspended
        .as_ref()
        .unwrap()
        .bank
        .registers;
    assert_eq!(
        (actual.lc, actual.ec, actual.rrb, actual.scalar[33]),
        (1, 3, 1, 9)
    );
    assert_eq!(actual.scalar[41], 0);
    assert_eq!(run.snapshot.cores[0].cycle, 7);
    println!("V1_ROTATE_CANCEL cause=data pending_physical_write=true");
}
