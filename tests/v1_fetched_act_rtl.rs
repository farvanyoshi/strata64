#[path = "support/v1_fetched.rs"]
mod fetched;

use std::fmt::Write;

use fetched::{build_bench, build_bench_in, compare, executable, local};
use strata64::v1::{
    Bank,
    diagnostic::Cause,
    execution::{ActState, TraceKind},
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{FetchProfile, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

const ACT: FetchProfile = FetchProfile::AliasCapture;

fn record(scalar: u8, generation: u128, base: u64, valid: bool) -> ActState {
    ActState {
        scalar,
        generation,
        base,
        width: 8,
        valid,
    }
}

#[test]
fn alias_capture_matches_address_and_reloads_on_partial_overlap() {
    let (work, bench) = build_bench(ACT);
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 1,0,1; movi 2,0,17}
        {movi 3,0,16}
        {ld.a 8,0,0; ld.sa 9,1,0}
        {nop.n 0,0,2}
        {ld.c 8,0,0}
        {nop.n 0,0,2}
        {cmp.ltu 2,0,3; movi 9,0,0}
        {chk.a 8,@bad}
        {st.lsb 2,0,0 [0,7]}
        {chk.a 8,@reload}
        bad:
        {movi 10,0,31; br @done}
        reload:
        {ld.c 8,0,0}
        {nop.n 0,0,2}
        {mov 11,8,0}
        {ld.c 8,0,0 [0,8]}
        {nop.n 0,0,2}
        {chk.a 8,@bad}
        {movi 10,0,19}
        done:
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
    let Err(error) = ScalarFetchImage::from_verified_for(&approval, FetchProfile::Poison) else {
        panic!("poison-only profile admitted ld.a");
    };
    assert!(error.contains("ld.a"));
    let run = compare(
        (&work, &bench, ACT),
        "act-matching-and-reload",
        &bytes,
        None,
        vec![local(
            0,
            &[0x4433_2211, 0x8877_6655, 0x1234_5678, 0xdead_beef],
        )],
    );
    let bank = &run.snapshot.contexts[0].bank;
    assert_eq!(bank.act, [record(8, 3, 8, true)]);
    assert_eq!(bank.registers.scalar[8], 0xdead_beef_1234_5678);
    assert_eq!(bank.registers.scalar[10..12], [19, 0x1177_6655_4433_2211]);
    assert!(
        run.trace
            .iter()
            .any(|r| matches!(&r.event, TraceKind::Writeback(w)
        if w.destination.bank==Bank::Scalar && w.destination.index==9 && w.poisoned))
    );
    assert!(!bank.registers.scalar_poison[9]);
    println!("V1_ACT_RELOAD retained=true partial_overlap=true changed_address=true");
}

#[test]
fn alias_capture_evicts_oldest_in_m_slot_order_and_replaces_the_same_owner() {
    let (work, bench) = build_bench_in(ACT, "-capacity");
    let profile = MachineProfile::reference();
    let mut fill = String::new();
    for dest in (1..=33).step_by(2) {
        writeln!(fill, "{{ld.a {dest},0,0; ld.a {},0,0}}", dest + 1).unwrap();
    }
    fill.push_str("{nop.n 0,0,2}\n");
    for (name, tail) in [
        ("act-full", "{halt 0,0,0}"),
        (
            "act-replacement",
            "{ld.a 3,0,0; movi 4,0,7}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        ),
    ] {
        let bytes = executable(&format!("{fill}{tail}"), &profile);
        let run = compare((&work, &bench, ACT), name, &bytes, None, vec![]);
        let expected: Vec<_> = if name == "act-full" {
            (3..=34)
                .map(|n| record(n, u128::from(n), 0, true))
                .collect()
        } else {
            (5..=34)
                .map(|n| record(n, u128::from(n), 0, true))
                .chain([record(3, 35, 0, true)])
                .collect()
        };
        assert_eq!(run.snapshot.contexts[0].bank.act, expected);
    }
    println!("V1_ACT_CAPACITY records=32 evictions=2 two_slots=true");
}

#[test]
fn alias_capture_observes_store_append_abort_and_commit_boundaries() {
    let (work, bench) = build_bench_in(ACT, "-epochs");
    let profile = MachineProfile::reference();
    let abort = executable(
        "
        {movi 1,0,7; movi 2,0,16}
        {ld.a 8,0,0}
        {nop.n 0,0,2}
        {cmp.ltu 2,0,2}
        {chk.a 8,@unexpected}
        {st.s 1,0,0}
        {sabort 0,0,0}
        {chk.a 8,@invalid}
        unexpected:
        {halt 0,0,0}
        invalid:
        {movi 11,0,19}
        {halt 0,0,0}
        ",
        &profile,
    );
    let out = compare(
        (&work, &bench, ACT),
        "act-abort-retains-invalidation",
        &abort,
        None,
        vec![local(0, &[3, 0])],
    );
    let bank = &out.snapshot.contexts[0].bank;
    assert_eq!(bank.act, [record(8, 1, 0, false)]);
    assert_eq!(bank.registers.scalar[8], 3);
    assert_eq!(bank.registers.scalar[11], 19);
    let commit = executable(
        "
        {movi 1,0,7; movi 2,0,16}
        {st.s 1,0,0}
        {ld.a 10,0,0}
        {nop.n 0,0,2}
        {cmp.ltu 2,0,2}
        {chk.a 10,@early_failure}
        {scommit 0,0,0}
        {nop.n 0,0,15}
        {chk.a 10,@invalid}
        {halt 0,0,0}
        invalid:
        {movi 11,0,19}
        {halt 0,0,0}
        early_failure:
        {sabort 0,0,0}
        {halt 0,0,0}
        ",
        &profile,
    );
    let out = compare(
        (&work, &bench, ACT),
        "act-commit-invalidates-later-load",
        &commit,
        None,
        vec![local(0, &[3, 0])],
    );
    let bank = &out.snapshot.contexts[0].bank;
    assert_eq!(bank.act, [record(10, 1, 0, false)]);
    assert_eq!(bank.registers.scalar[10..12], [7, 19]);
    println!(
        "V1_ACT_EPOCH buffered_invalidation=true abort_retained=true commit_invalidation=true"
    );
}

#[test]
fn alias_capture_removes_only_physical_writers_from_accepted_bundles() {
    let (work, bench) = build_bench_in(ACT, "-rotation");
    let profile = MachineProfile::reference();
    let template = "
        {movi 1,0,1}
        {loop.set 0,1,1}
        body:
        {ld.a 32,0,0; ld.a 40,0,0 [0,8]; br.ctop @body}
        {nop.n 0,0,2}
    ";
    let full = [
        record(32, 1, 0, true),
        record(40, 2, 8, true),
        record(63, 3, 0, true),
        record(39, 4, 8, true),
    ];
    for (name, tail, fault) in [
        (
            "rotated-act-writers",
            "{vext 33,0,0 [3]; vmatchlen 40,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
            None,
        ),
        (
            "cancelled-act-write",
            "{ld.lsd 7,1,0; movi 33,0,17}\n{nop.n 0,0,2}\n{halt 0,0,0}",
            Some(Cause::Data),
        ),
    ] {
        let bytes = executable(&format!("{template}{tail}"), &profile);
        let run = compare(
            (&work, &bench, ACT),
            name,
            &bytes,
            fault,
            vec![local(0, &[7, 0, 11, 0])],
        );
        let context = &run.snapshot.contexts[0];
        let bank = context
            .suspended
            .as_ref()
            .map_or(&context.bank, |saved| &saved.bank);
        assert_eq!(
            bank.act,
            if fault.is_some() {
                full.to_vec()
            } else {
                vec![full[1].clone(), full[2].clone()]
            }
        );
    }
    println!("V1_ACT_PHYSICAL rotates=true f_x_removal=true cancelled_write_preserves=true");
}
