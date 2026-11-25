#[path = "support/v1_fetched.rs"]
mod fetched;

use std::fmt::Write;

use fetched::{build_bench, build_bench_in, compare, executable, local};
use strata64::v1::{
    diagnostic::Cause,
    execution::{AddressSpace, TraceKind},
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{FetchProfile, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

const STORE: FetchProfile = FetchProfile::StoreBuffer;

fn publications(run: &fetched::Outcome) -> Vec<(u128, u64, u64)> {
    run.trace
        .iter()
        .filter_map(|record| match &record.event {
            TraceKind::Publication(data) => Some((
                record.cycle,
                data.base,
                u64::from_le_bytes(data.bytes.as_slice().try_into().unwrap()),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn store_buffer_forwards_scalar_vector_and_gather_snapshots() {
    let (work, bench) = build_bench(STORE);
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 1,0,0 [1]; movi 2,0,0 [0,3]}
        {movi 3,0,21; movi 4,0,54 [0]}
        {st.s 3,1,0; st.s 4,1,0 [0,8]}
        {ld.lsb.u 8,1,0; st.s 2,1,0 [0,8]}
        {ld.lsd 9,1,0 [0,8]; vld 16,1,0}
        {vgather 17,1,0}
        {scommit 0,0,0}
        {addi 10,0,20}
        {nop.n 0,0,14}
        {ld.lsd 11,1,0 [0,8]}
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
    let Err(error) = ScalarFetchImage::from_verified_for(&approval, FetchProfile::Rotating) else {
        panic!("rotating loader unexpectedly admitted a store epoch");
    };
    assert!(error.contains("st.s"));
    let run = compare(
        (&work, &bench, STORE),
        "epoch-forwarding",
        &bytes,
        None,
        vec![local(64, &[1, 2, 3, 4, 5, 6, 7, 8])],
    );
    let regs = &run.snapshot.contexts[0].bank.registers;
    let last = 3_u64 << 34;
    assert_eq!(regs.scalar[8..12], [21, last, 20, last]);
    assert_eq!(regs.vector[16], [21, last, (6 << 32) | 5, (8 << 32) | 7]);
    assert_eq!(regs.vector[17], [(21 << 32) | 21; 4]);
    assert_eq!(
        publications(&run),
        [(23, 64, 21), (23, 72, 54), (23, 72, last)]
    );
    println!("V1_SSB_FORWARD scalar_vector_gather=true ordered_publications=3 latency=16");
}

#[test]
fn store_buffer_reserves_sixteen_services_for_full_and_empty_commits() {
    let (work, bench) = build_bench_in(STORE, "-capacity");
    let profile = MachineProfile::reference();
    let mut program = "{movi 1,0,0 [1]}\n".to_string();
    for i in 1..=8 {
        // 64 and 96 occupy the same SRAM bank and use all 16 services.
        writeln!(program, "{{movi 2,0,{i}; movi 3,0,{}}}", i + 16).unwrap();
        writeln!(program, "{{st.s 2,1,0; st.s 3,1,0 [0,32]}}").unwrap();
    }
    program
        .push_str("{scommit 0,0,0}\n{nop.n 0,0,15}\n{scommit 0,0,0}\n{nop.n 0,0,15}\n{halt 0,0,0}");
    let full = executable(&program, &profile);
    let run = compare(
        (&work, &bench, STORE),
        "full-and-empty-commit",
        &full,
        None,
        vec![],
    );
    let expected: Vec<_> = (1..=8)
        .flat_map(|i| [(34, 64, i), (34, 96, i + 16)])
        .collect();
    assert_eq!(publications(&run), expected);
    assert_eq!(run.snapshot.cores[0].cycle, 51);
    let mem = run
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(mem.bytes[64], 8);
    assert_eq!(mem.bytes[96], 24);

    for (case, commit) in [("abort", false), ("commit", true)] {
        let tail = if commit { "{nop.n 0,0,15}\n" } else { "" };
        let rhs = usize::from(commit);
        let pair = executable(
            &format!(
                "{{movi 1,0,13; movi 2,0,1}}\n{{st.s 1,0,0}}\n{{ld.lsd 7,0,0}}\n{{cmp.eq 2,0,{rhs}}}\n\
                 {{(p2) sabort 0,0,0; (p3) scommit 0,0,0}}\n{tail}\
                 {{ld.lsd 8,0,0}}\n{{nop.n 0,0,2}}\n{{halt 0,0,0}}"
            ),
            &profile,
        );
        let out = compare(
            (&work, &bench, STORE),
            case,
            &pair,
            None,
            vec![local(0, &[2, 0])],
        );
        let expected = if commit { vec![(21, 0, 13)] } else { vec![] };
        assert_eq!(publications(&out), expected);
        assert_eq!(out.snapshot.contexts[0].bank.registers.scalar[7], 13);
        assert_eq!(
            out.snapshot.contexts[0].bank.registers.scalar[8],
            if commit { 13 } else { 2 }
        );
    }
    println!("V1_SSB_CAPACITY entries=16 empty_commit=true guarded_pair_outcomes=2");
}

#[test]
fn store_buffer_cancels_faulted_appends_and_drains_earlier_commits() {
    let (work, bench) = build_bench_in(STORE, "-fault");
    let profile = MachineProfile::reference();
    let cancelled = executable(
        "
        {movi 1,0,1; movi 2,0,21}
        {st.s 2,0,0}
        {st.s 2,0,0 [0,8]; ld.lsd 8,1,0}
        {sabort 0,0,0}
        {nop.n 0,0,2}
        {halt 0,0,0}
        ",
        &profile,
    );
    let run = compare(
        (&work, &bench, STORE),
        "cancel-append-but-retain-epoch",
        &cancelled,
        Some(Cause::Data),
        vec![local(0, &[5, 0])],
    );
    let saved = run.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(
        saved.bank.store_epoch.as_deref().unwrap()[0].bytes,
        21_u64.to_le_bytes()
    );
    assert!(publications(&run).is_empty());

    let drain = executable(
        "
        {movi 2,0,10; movi 3,0,63}
        {st.s 2,0,0}
        {scommit 0,0,0}
        {varint.e 8,3,0}
        {nop.n 0,0,14}
        {halt 0,0,0}
        ",
        &profile,
    );
    let out = compare(
        (&work, &bench, STORE),
        "prior-commit-survives-varint-fault",
        &drain,
        Some(Cause::Varint),
        vec![local(0, &[5, 0])],
    );
    let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(
        (saved.fault.detected_cycle, saved.fault.ready_cycle),
        (4, 19)
    );
    assert_eq!(publications(&out), [(19, 0, 10)]);
    let overlap = executable(
        "{movi 2,0,7}\n{st.s 2,0,0; ld.lsd 8,0,0}\n{sabort 0,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        &profile,
    );
    let collision = compare(
        (&work, &bench, STORE),
        "same-bundle-speculative-store-overlap",
        &overlap,
        Some(Cause::Data),
        vec![local(0, &[5, 0])],
    );
    let saved = collision.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert!(saved.bank.store_epoch.is_none());
    assert!(publications(&collision).is_empty());
    println!("V1_SSB_FAULT retained_epoch=true commit_drain=true");
}

#[test]
fn verifier_rejects_store_epoch_resource_conflicts_before_rtl_loading() {
    let profile = MachineProfile::reference();
    for (body, obligation) in [
        ("{st.s 0,0,0}\n{st.lsd 0,0,0 [0,8]}", "speculative"),
        ("{scommit 0,0,0}\n{ld.lsd 1,0,0}", "commit"),
    ] {
        let bytes = executable(
            &format!("{body}\n{{nop.n 0,0,16}}\n{{halt 0,0,0}}"),
            &profile,
        );
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        let Err(error) = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        ) else {
            panic!("incorrect approval for {body}");
        };
        assert!(error.to_string().contains(obligation), "{error}");
    }
    let full = executable(
        &("{st.s 0,0,0}\n".repeat(17) + "{sabort 0,0,0}\n{halt 0,0,0}"),
        &profile,
    );
    let image = InspectedImage::parse(&full, &profile).unwrap();
    let Err(error) = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    ) else {
        panic!("incorrect approval for capacity overflow");
    };
    assert!(error.to_string().contains("SSB"), "{error}");
}
