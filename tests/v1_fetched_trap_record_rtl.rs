#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{build_bench, build_bench_in, compare, executable, local};
use strata64::v1::{
    diagnostic::Cause,
    execution::TraceKind,
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{FetchProfile, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

const TRAP: FetchProfile = FetchProfile::TrapRecord;

#[test]
fn architectural_trap_stops_precisely_and_preserves_the_suspended_epoch() {
    let (work, bench) = build_bench(TRAP);
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 1,0,16; movi 2,0,27}
        {ld.a 8,0,0}
        {nop.n 0,0,2}
        {cmp.ltu 2,0,1}
        {chk.a 8,@bad}
        {st.s 2,0,0 [0,8]}
        {mul 9,2,2; bprep 1,@bad}
        {trap 0,0,0}
        bad:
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
    let Err(error) = ScalarFetchImage::from_verified_for(&approval, FetchProfile::AliasCapture)
    else {
        panic!("ACT profile admitted the explicit trap");
    };
    assert!(error.contains("trap"));
    let out = compare(
        (&work, &bench, TRAP),
        "trap-retains-open-epoch",
        &bytes,
        Some(Cause::Trap),
        vec![local(0, &[5, 0, 0, 0, 0, 0])],
    );
    let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(saved.fault.bad_address, None);
    assert_eq!(
        (saved.fault.detected_cycle, saved.fault.ready_cycle),
        (9, 11)
    );
    assert_eq!(saved.bank.registers.scalar[8..11], [5, 729, 0]);
    assert!(saved.bank.act[0].valid);
    let epoch = saved.bank.store_epoch.as_deref().unwrap();
    assert_eq!(epoch.len(), 1);
    assert_eq!(
        (epoch[0].base, epoch[0].bytes.as_slice()),
        (8, &27_u64.to_le_bytes()[..])
    );
    assert!(
        !out.trace
            .iter()
            .any(|r| matches!(&r.event, TraceKind::Publication(_)))
    );
    println!("V1_TRAP_EXPLICIT cause=10 older_fixed_drain=true retained_epoch=true");
}

#[test]
fn architectural_trap_drains_the_earlier_commit_to_its_exact_boundary() {
    let (work, bench) = build_bench_in(TRAP, "-commit");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 1,0,13}
        {st.s 1,0,0}
        {scommit 0,0,0}
        {trap 0,0,0}
        ",
        &profile,
    );
    let out = compare(
        (&work, &bench, TRAP),
        "trap-behind-commit",
        &bytes,
        Some(Cause::Trap),
        vec![],
    );
    let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(
        (saved.fault.detected_cycle, saved.fault.ready_cycle),
        (4, 19)
    );
    assert_eq!(saved.bank.registers.scalar[2], 0);
    let publishes: Vec<_> = out
        .trace
        .iter()
        .filter_map(|r| matches!(&r.event, TraceKind::Publication(_)).then_some(r.cycle))
        .collect();
    assert_eq!(publishes, [19]);
    println!("V1_TRAP_COMMIT publication=19 fault_detected=4");
}

#[test]
fn fault_address_identifies_the_relevant_access_in_slot_and_lane_order() {
    let (work, bench) = build_bench_in(TRAP, "-addresses");
    let profile = MachineProfile::reference();
    for (name, source, cause, address) in [
        (
            "faulting-second-local-access",
            "{st.lsd 0,0,0; ld.lsh 8,0,0 [0,2]}\n{nop.n 0,0,2}\n{halt 0,0,0}",
            Cause::Data,
            Some(2),
        ),
        (
            "negative-local-address",
            "{ld.lsd 8,0,0 [0,268435448]}\n{nop.n 0,0,2}\n{halt 0,0,0}",
            Cause::Data,
            Some(u64::MAX - 7),
        ),
        (
            "gather-first-failing-lane",
            "{movi 1,0,4 [0,8388607]}\n{vbcast 1,1,0 [0]}\n{vgather 2,0,1}\n{nop.n 0,0,4}\n{halt 0,0,0}",
            Cause::Data,
            Some(33_554_428),
        ),
        (
            "return-numerical-zero-is-a-real-address",
            "{br.call @f}\n{halt 0,0,0}\nf:\n{bset 0,0,0}\n{br.ret 0,0,0}",
            Cause::Fetch,
            Some(0),
        ),
        (
            "nonaddress-varint-fault",
            "{movi 1,0,63}\n{varint.e 8,1,0}\n{nop.n 0,0,1}\n{halt 0,0,0}",
            Cause::Varint,
            None,
        ),
        (
            "nonaddress-invalid-rrb",
            "{movi 1,0,0 [1]}\n{mov.rs 4,1,0}\n{halt 0,0,0}",
            Cause::Illegal,
            None,
        ),
    ] {
        let bytes = executable(source, &profile);
        let out = compare((&work, &bench, TRAP), name, &bytes, Some(cause), vec![]);
        assert_eq!(
            out.snapshot.contexts[0]
                .suspended
                .as_ref()
                .unwrap()
                .fault
                .bad_address,
            address
        );
    }
    println!("V1_TRAP_ADDRESS cases=6 lane_priority=true zero_is_valid=true");
}
