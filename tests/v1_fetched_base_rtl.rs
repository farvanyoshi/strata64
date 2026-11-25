#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{build_bench, build_bench_in, compare, executable, local};
use strata64::v1::{
    Bank, assembly,
    diagnostic::Cause,
    execution::{AddressSpace, TraceKind},
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{FetchProfile, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

const BASE: FetchProfile = FetchProfile::BaseInteger;

#[test]
fn fetched_extended_integer_and_predicates_read_the_preissue_bank() {
    let (work, bench) = build_bench(BASE);
    let profile = MachineProfile::reference();
    let source = "
        {movi 1,0,1; movi 2,0,9}
        {shli 1,1,63; movi 3,0,63 [0]}
        {shli 8,2,1; shri 9,1,63}
        {srai 10,1,63; roti 11,2,1}
        {rot 12,2,3; andn 13,3,2}
        {min 14,1,2; max 15,1,2}
        {minu 16,1,2; maxu 17,1,2}
        {extr 18,1,0 [63]; extr 19,2,0 [4032]}
        {movi 20,0,63 [0]}
        {dep 20,0,2 [193]; dep 21,0,1 [4032]}
        {cmp.ne 2,1,2; cmp.le 4,1,2}
        {cmp.gt 6,2,1; cmp.ge 8,1,2}
        {cmp.leu 10,1,2; cmp.gtu 12,1,2}
        {cmp.geu 14,1,2; tbit 2,1,63}
        {cmp.eq 4,1,1 [3]; cmp.eq 4,1,2 [3]}
        {cmp.eq 6,1,2 [2]; cmp.eq 6,1,1 [2]}
        {(p8) cmp.eq 10,1,1 [1]; pand 1,2,4}
        {por 7,8,9; sel 22,1,2 [7]}
        {pnot 13,2,0; sel 23,1,2 [7]}
        {cmp.eq 2,1,2; (p2) mov 24,2,0}
        {(p2) cmp.eq 14,1,2 [3]}
        {halt 0,0,0}
    ";
    let bytes = executable(source, &profile);
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert!(
        ScalarFetchImage::from_verified_for(&approval, FetchProfile::CompleteF)
            .err()
            .unwrap()
            .contains("shli")
    );
    let run = compare(
        (&work, &bench, BASE),
        "integer-and-predicates",
        &bytes,
        None,
        vec![],
    );
    let regs = &run.snapshot.contexts[0].bank.registers;
    let sign = 1_u64 << 63;
    assert_eq!(
        regs.scalar[8..25],
        [
            18,
            1,
            u64::MAX,
            9_u64.rotate_right(1),
            18,
            54,
            sign,
            9,
            9,
            sign,
            1,
            9,
            (63 & !30) | 18,
            sign,
            9,
            sign,
            9
        ]
    );
    let live = [0, 1, 3, 4, 5, 7, 9, 12, 14];
    assert_eq!(regs.predicate, std::array::from_fn(|p| live.contains(&p)));
    assert_eq!(
        run.trace
            .iter()
            .filter(|record| matches!(&record.event,
            TraceKind::Writeback(w) if w.destination.bank == Bank::Predicate))
            .count(),
        27
    );
    println!("V1_BASE_INTEGER class_opcodes=50 compare_modes=4");
}

#[test]
fn fetched_local_scalar_addresses_split_post_and_load_writeback() {
    let (work, bench) = build_bench_in(BASE, "-memory");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "
        {movi 1,0,0 [1]; movi 2,0,8}
        {movi 3,0,13}
        {ld.lsh 8,1,1; ld.lsb 9,2,0}
        {ld.lsh.u 10,1,63; ld.lsb.u 11,2,0}
        {ld.lsw 12,1,0 [0,268435452]; ld.lsw.u 13,1,0 [0,4]}
        {st.lsh 3,1,0 [65544]}
        {ld.lsd 14,1,0 [131064]}
        {ld.lsh 15,1,0 [65536]}
        {nop.n 0,0,3}
        {halt 0,0,0}
        ",
        &profile,
    );
    let pattern = [
        0x1122_3344,
        0x80ff_ddcc,
        0xaa01_80fe,
        0x9977_6655,
        0x0403_0201,
        0x0807_0605,
    ];
    let run = compare(
        (&work, &bench, BASE),
        "scalar-local-addresses",
        &bytes,
        None,
        vec![local(8, &[0x1234_56f2, 0x6543_2100]), local(56, &pattern)],
    );
    let regs = &run.snapshot.contexts[0].bank.registers.scalar;
    assert_eq!(regs[1], 64);
    assert_eq!(
        regs[8..16],
        [
            0xffff_ffff_ffff_80fe,
            0xffff_ffff_ffff_fff2,
            0xaa01,
            0xf2,
            0xffff_ffff_80ff_ddcc,
            0x9977_6655,
            0x0807_0605_0403_0201,
            13
        ]
    );
    let memory = run
        .snapshot
        .memory
        .iter()
        .find(|memory| memory.space == AddressSpace::Local(0))
        .unwrap();
    let mut expected: Vec<_> = pattern.into_iter().flat_map(u32::to_le_bytes).collect();
    expected[8..10].copy_from_slice(&13_u16.to_le_bytes());
    assert_eq!(memory.bytes[56..80], expected);
    let writes: Vec<_> = run
        .trace
        .iter()
        .filter_map(|r| match &r.event {
            TraceKind::Writeback(w)
                if w.destination.bank == Bank::Scalar
                    && (w.destination.index == 1 || w.destination.index == 8) =>
            {
                Some((w.ready_cycle, w.destination.index, w.value[0]))
            }
            _ => None,
        })
        .collect();
    assert!(writes.contains(&(4, 1, 66)));
    assert!(writes.contains(&(6, 8, 0xffff_ffff_ffff_80fe)));

    let fault = executable(
        "{movi 1,0,1; movi 2,0,16}\n{ld.lsh 8,1,1; st.lsh 2,2,0; addi 3,0,1}\n{halt 0,0,0}",
        &profile,
    );
    let result = compare(
        (&work, &bench, BASE),
        "misaligned-halfword-cancels-bundle",
        &fault,
        Some(Cause::Data),
        vec![local(16, &[0xdead_beef, 0xdeaf_cafe])],
    );
    let saved = result.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(saved.bank.registers.scalar[1], 1);
    assert_eq!(saved.bank.registers.scalar[3], 0);
    println!("V1_BASE_MEMORY widths=4 unextended_post=true signed_descriptors=true faults=1");
}

#[test]
fn fetched_dual_gather_has_no_bank_stalls_and_drains_before_fault_service() {
    let (work, bench) = build_bench_in(BASE, "-gather");
    let profile = MachineProfile::reference();
    let offsets = [4, 24, 4, 24, 4, 24, 4, 24];
    let second = [0, 72, 0, 72, 0, 72, 0, 72];
    let data: Vec<u32> = (0..48).map(|i| 0x1357_a100 ^ (i * 0x10203)).collect();
    let memory = vec![local(64, &data)];
    let bytes = executable(
        "
        {movi 1,0,0 [1]; movi 2,0,0 [2]}
        {movi 3,0,4 [0,6]; movi 4,0,0 [0,18]}
        {vbcast 1,3,0 [0]; vbcast 2,4,0 [0]}
        {nop.n 0,0,2}
        {vgather 3,1,1; vgather 4,2,2}
        {vgather 5,1,2; vgather 6,2,1}
        {vld 7,1,0; vld 8,2,0}
        {nop.n 0,0,4}
        {halt 0,0,0}
        ",
        &profile,
    );
    let outcome = compare(
        (&work, &bench, BASE),
        "dual-gather",
        &bytes,
        None,
        memory.clone(),
    );
    let vectors = &outcome.snapshot.contexts[0].bank.registers.vector;
    let pack = |base, offsets: &[u32]| {
        std::array::from_fn(|i| {
            u64::from(data[base + (offsets[2 * i] / 4) as usize])
                | (u64::from(data[base + (offsets[2 * i + 1] / 4) as usize]) << 32)
        })
    };
    assert_eq!(vectors[3], pack(0, &offsets));
    assert_eq!(vectors[4], pack(16, &second));
    assert_eq!(vectors[5], pack(0, &second));
    assert_eq!(vectors[6], pack(16, &offsets));
    assert_eq!(
        outcome
            .trace
            .iter()
            .filter(|e| e.cycle == 11
                && matches!(&e.event,
        TraceKind::Writeback(w) if w.destination.bank==Bank::Vector))
            .count(),
        4
    );

    // A store after issue updates memory but not the earlier gather's snapshot.
    // The faulting gather has invalid lanes and cancels its companion I write.
    let fault = executable(
        "
        {movi 1,0,0 [1]; movi 2,0,9}
        {movi 4,0,3 [0,1]}
        {vbcast 1,4,0 [0]}
        {vgather 4,1,0; st.lsw 2,0,0 [0,24]}
        {st.lsw 2,1,0}
        {vgather 5,1,1; mov 3,2,0}
        {nop.n 0,0,4}
        {halt 0,0,0}
        ",
        &profile,
    );
    let fault_run = compare(
        (&work, &bench, BASE),
        "gather-partial-fault",
        &fault,
        Some(Cause::Data),
        memory,
    );
    let saved = fault_run.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(saved.bank.registers.scalar[3], 0);
    assert_eq!(saved.bank.registers.vector[4], pack(0, &[0; 8]));
    assert_eq!(saved.bank.registers.vector[5], [0; 4]);

    let overflow = executable(
        "{movi 1,0,60; movi 2,0,4}\n{vbcast 1,2,0 [3]}\n{vgather 2,1,1}\n{nop.n 0,0,4}\n{halt 0,0,0}",
        &profile,
    );
    compare(
        (&work, &bench, BASE),
        "gather-add-overflow",
        &overflow,
        Some(Cause::Data),
        vec![],
    );
    println!("V1_BASE_GATHER simultaneous_writebacks=4 gather_slots=2 lanes=8 faults=2");
}

#[test]
fn base_serializer_refuses_reserved_integer_and_address_operands() {
    let profile = MachineProfile::reference();
    for line in [
        "tbit 1,2,63",
        "cmp.ge 2,3,4 [8]",
        "sel 1,2,3 [16]",
        "extr 1,2,0 [127]",
        "dep 1,2,3 [0]",
        "pnot 1,2,3",
        "ld.lsh 1,1,1",
        "ld.lsb 1,2,1 [0]",
        "st.lsh 1,2,0 [65536,1]",
        "vgather 32,3,2",
        "vgather 1,3,32",
        "vgather 1,3,2 [0]",
    ] {
        assert!(
            assembly::assemble(&format!("{{{line}}}"), profile.bundle_limits()).is_err(),
            "{line}"
        );
    }
}
