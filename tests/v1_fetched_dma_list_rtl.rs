#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{
    build_bench, build_bench_in, compare, compare_dma, executable, executable_mode, local,
};
use strata64::v1::{
    deployment::ContextId,
    diagnostic::{Cause, ProgressUnit, TagIdentity, TagKind},
    execution::{AddressSpace, EventKind, ExternalEvent, MemoryBytes, RequestKey, RequestOutcome},
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::FetchProfile,
    verify::{inputs::AnalysisInputs, verify_v1},
};

const FETCH: FetchProfile = FetchProfile::ListDma;

fn key(index: u8, generation: u128, sequence: u128) -> RequestKey {
    RequestKey {
        context: ContextId { core: 0, thread: 0 },
        tag: TagIdentity {
            bank: TagKind::Dma,
            index,
            generation,
        },
        sequence,
    }
}

fn dma_response(cycle: u128, request: RequestKey, outcome: RequestOutcome) -> ExternalEvent {
    ExternalEvent {
        cycle,
        kind: EventKind::Response { request, outcome },
    }
}

fn response(cycle: u128) -> ExternalEvent {
    dma_response(cycle, key(0, 1, 1), RequestOutcome::Success(vec![]))
}

fn progress(cycle: u128, request: RequestKey, confirmed: u64) -> ExternalEvent {
    ExternalEvent {
        cycle,
        kind: EventKind::Progress { request, confirmed },
    }
}

fn seed(space: AddressSpace, bytes: Vec<u8>) -> MemoryBytes {
    MemoryBytes {
        space,
        base: 0,
        bytes,
    }
}

fn payload_beat(bytes: &[u8]) -> String {
    let mut line = [0; 32];
    line[..bytes.len()].copy_from_slice(bytes);
    line.iter()
        .rev()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn gather_program(final_descriptor: u8) -> String {
    format!(
        "{{movi 1,0,0 [2]; movi 2,0,9}}
         {{movi 3,0,3; movi 4,0,8}}
         {{st.lsd 4,1,0; st.lsd 0,1,0 [0,8]; movi 5,0,0 [16777216]}}
         {{st.lsd {final_descriptor},1,0 [0,16]}}
         {{dma.gather 0,1,3 [16]}}
         {{dma.wait 0,0,0}}
         {{ld.lsb.u 8,0,0}}
         {{nop.n 0,0,2}}
         {{halt 0,0,0}}"
    )
}

#[test]
fn gathered_descriptors_validate_before_atomic_publication() {
    let (work, bench) = build_bench(FETCH);
    let target = (&*work, &*bench, FETCH);
    let machine = MachineProfile::reference();
    let dram: Vec<_> = (0..32).map(|byte| 33 + byte as u8 * 7).collect();
    let packed = [&dram[8..17], &dram[..9], &dram[8..17]].concat();
    let beat = payload_beat(&packed);
    let initial = vec![seed(AddressSpace::Dram, dram), local(0, &[0xabababab; 8])];

    for (name, timing, invalid) in [
        ("gather rejects premature success", None, false),
        ("gather delays architectural publication", Some(4), false),
        ("invalid descriptor reaches its consuming wait", None, true),
    ] {
        let program = gather_program(if invalid { 5 } else { 4 });
        let bytes = executable_mode(
            &program,
            &machine,
            u8::from(timing.is_some()),
            [64, timing.unwrap_or(64), 64, 64],
        );
        let wire = if invalid {
            "8 1 0 1 0 0 0 1 0 0 1\n".to_string()
        } else {
            format!("6 1 0 1 1 0 {beat} 1 0 1 0\n8 1 0 1 0 0 0 1 0 0 1\n")
        };
        let out = compare_dma(
            target,
            name,
            &bytes,
            invalid.then_some(Cause::External),
            initial.clone(),
            (&wire, vec![response(8)]),
        );
        let ram = out
            .snapshot
            .memory
            .iter()
            .find(|m| m.space == AddressSpace::Local(0))
            .unwrap();
        if invalid {
            assert_eq!(&ram.bytes[..32], &[0xab; 32], "{name}");
            let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
            let progress = saved.fault.external.unwrap();
            assert_eq!(
                (progress.unit, progress.completed, progress.irreversible),
                (ProgressUnit::Blocks, 0, false)
            );
        } else {
            assert_eq!(&ram.bytes[..27], &packed, "{name}");
            assert_eq!(&ram.bytes[27..32], &[0xab; 5], "{name}");
            assert_eq!(
                out.snapshot.contexts[0].bank.registers.scalar[8],
                u64::from(packed[0])
            );
        }
    }

    let empty = executable(
        "{movi 1,0,63}\n{dma.gather 1,1,1 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
        &machine,
    );
    let result = compare(target, "zero-sized gather", &empty, None, vec![]);
    assert!(result.snapshot.contexts[0].bank.requests.is_empty());
    let mutated = gather_program(4).replace("{dma.wait 0,0,0}", "{st.lsd 0,1,0}\n{dma.wait 0,0,0}");
    let bytes = executable(&mutated, &machine);
    let image = InspectedImage::parse(&bytes, &machine).unwrap();
    assert!(
        verify_v1(
            &AnalysisInputs::new(&image, &machine).unwrap(),
            &Default::default()
        )
        .is_err()
    );
    println!(
        "V1_DMA_GATHER descriptor_order=true leased_list=true invalid_entry=true atomic_publication=true"
    );
}

fn scatter_program(width: u64, last_descriptor: u8) -> String {
    format!(
        "{{movi 1,0,0 [2]; movi 2,0,{width} [0]}}
         {{movi 4,0,7; movi 5,0,0 [16777216]}}
         {{st.lsd 4,1,0; st.lsd {last_descriptor},1,0 [0,8]; movi 3,0,2; movi 6,0,13}}
         {{dma.scatter 6,1,3 [17]}}
         {{dma.wait 1,0,0}}
         {{halt 0,0,0}}"
    )
}

#[test]
fn scatter_preserves_row_order_and_counts_only_complete_blocks() {
    let (work, bench) = build_bench_in(FETCH, "-scatter");
    let target = (&*work, &*bench, FETCH);
    let machine = MachineProfile::reference();
    let source: Vec<_> = (0..88).map(|byte| (11 + 41 * byte) as u8).collect();
    let request = key(1, 1, 1);
    let success = |cycle| dma_response(cycle, request, RequestOutcome::Success(vec![]));
    for (name, width, invalid, timing, fault, count, wire, events) in [
        (
            "duplicate destinations commit in list order",
            35,
            false,
            None,
            None,
            70,
            "5 1 1 1 2 20 0 0 0 1 0\n6 1 1 1 2 23 0 0 0 1 0\n7 1 1 1 2 43 0 0 0 1 0\n8 1 1 1 0 0 0 1 0 0 1\n",
            vec![
                progress(5, request, 32),
                progress(6, request, 35),
                progress(7, request, 67),
                success(8),
            ],
        ),
        (
            "partial second block and forged progress",
            35,
            false,
            Some(5),
            Some(Cause::External),
            67,
            "5 1 1 1 2 20 0 0 0 1 0\n6 1 1 1 2 40 0 0 0 0 0\n7 1 1 1 2 23 0 0 0 1 0\n8 1 1 1 2 43 0 0 0 1 0\n9 1 1 1 0 0 1 1 1 0 0\na 1 1 1 0 0 43 1 1 0 1\n",
            vec![
                progress(5, request, 32),
                progress(7, request, 35),
                progress(8, request, 67),
                dma_response(10, request, RequestOutcome::Error { confirmed: 67 }),
            ],
        ),
        (
            "invalid final target reports a late tag failure",
            8,
            true,
            None,
            Some(Cause::External),
            8,
            "5 1 1 1 2 8 0 0 0 1 0\n6 1 1 1 0 0 0 1 0 0 1\n",
            vec![progress(5, request, 8), success(6)],
        ),
        (
            "deadline retains a partial first block",
            35,
            false,
            Some(2),
            Some(Cause::Deadline),
            32,
            "5 1 1 1 2 20 0 0 0 1 0\n",
            vec![progress(5, request, 32)],
        ),
    ] {
        let program = scatter_program(width, if invalid { 5 } else { 4 });
        let bytes = executable_mode(
            &program,
            &machine,
            u8::from(timing.is_some()),
            [64, timing.unwrap_or(64), 64, 64],
        );
        let out = compare_dma(
            target,
            name,
            &bytes,
            fault,
            vec![
                seed(AddressSpace::Local(0), source.clone()),
                seed(AddressSpace::Dram, vec![0xca; 64]),
            ],
            (wire, events),
        );
        let dram = out
            .snapshot
            .memory
            .iter()
            .find(|m| m.space == AddressSpace::Dram)
            .unwrap();
        let mut expected = [0xca; 64];
        for byte in 0..count {
            expected[7 + byte % width as usize] = source[13 + byte];
        }
        assert_eq!(&dram.bytes[..64], &expected, "{name}");
        if let Some(saved) = &out.snapshot.contexts[0].suspended {
            let r = &saved.bank.requests[0];
            assert_eq!(
                (r.progress.completed, r.progress.unit),
                (count as u64 / width, ProgressUnit::Blocks)
            );
            assert!(r.progress.irreversible);
            assert_eq!(r.leases.len(), 2);
            assert!(r.leases.iter().all(|lease| !lease.write));
            if fault == Some(Cause::External) {
                assert_eq!(saved.fault.external, Some(r.progress));
            }
        }
    }
    let zero = executable(
        "{movi 1,0,63}\n{dma.scatter 1,1,1 [1]}\n{dma.wait 1,0,0}\n{halt 0,0,0}",
        &machine,
    );
    let out = compare(target, "zero-sized scatter", &zero, None, vec![]);
    assert!(out.snapshot.contexts[0].bank.requests.is_empty());
    println!(
        "V1_DMA_SCATTER duplicate_order=true block_tails=true confirmed_bytes_and_blocks=true"
    );
}

#[test]
fn gather_and_scatter_share_a_live_descriptor_read_lease() {
    let (work, bench) = build_bench_in(FETCH, "-pair");
    let target = (&*work, &*bench, FETCH);
    let machine = MachineProfile::reference();
    let image = executable(
        "{movi 1,0,0 [2]; movi 2,0,9}
         {movi 3,0,2; movi 4,0,8}
         {st.lsd 4,1,0; st.lsd 0,1,0 [0,8]; movi 5,0,0 [1]}
         {dma.gather 0,1,3 [16]}
         {dma.scatter 5,1,3 [17]}
         {dma.wait 0,0,0}
         {ld.lsd 8,0,0}
         {dma.wait 1,0,0}
         {nop.n 0,0,2}
         {halt 0,0,0}",
        &machine,
    );
    let dram: Vec<_> = (0..24).map(|byte| 29 + byte as u8).collect();
    let payload: Vec<_> = (0..88).map(|byte| (3 + 17 * byte) as u8).collect();
    let packed = [&dram[8..17], &dram[..9]].concat();
    let beat = payload_beat(&packed);
    let wire =
        format!("6 1 0 1 1 0 {beat} 1 0 1 1\n7 1 1 1 2 9 0 0 0 1 0\n8 1 1 1 0 0 0 1 0 0 1\n");
    let scatter = key(1, 1, 2);
    let out = compare_dma(
        target,
        "ordered gather and scatter on one descriptor list",
        &image,
        None,
        vec![
            seed(AddressSpace::Dram, dram.clone()),
            seed(AddressSpace::Local(0), payload.clone()),
        ],
        (
            &wire,
            vec![
                response(6),
                progress(7, scatter, 9),
                dma_response(8, scatter, RequestOutcome::Success(vec![])),
            ],
        ),
    );
    let local = out
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(&local.bytes[..18], &packed);
    let global = out
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Dram)
        .unwrap();
    let mut expected = dram;
    expected[8..17].copy_from_slice(&payload[64..73]);
    expected[..9].copy_from_slice(&payload[73..82]);
    assert_eq!(&global.bytes[..24], &expected);
    println!(
        "V1_DMA_LIST_PAIR shared_read_lease=true same_cycle_service=true ordered_handoff=true"
    );
}
