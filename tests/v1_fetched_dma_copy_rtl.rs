#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{
    build_bench, build_bench_in, compare, compare_dma, executable, executable_mode, local,
};
use strata64::v1::{
    deployment::ContextId,
    diagnostic::{Cause, ProgressUnit, TagIdentity, TagKind},
    execution::{AddressSpace, EventKind, ExternalEvent, MemoryBytes, RequestKey, RequestOutcome},
    profile::MachineProfile,
    rtl_scalar::FetchProfile,
};

const FETCH: FetchProfile = FetchProfile::CopyDma;

fn tag(index: u8, sequence: u128) -> RequestKey {
    RequestKey {
        context: ContextId { core: 0, thread: 0 },
        tag: TagIdentity {
            bank: TagKind::Dma,
            index,
            generation: 1,
        },
        sequence,
    }
}

fn progress(cycle: u128, request: RequestKey, confirmed: u64) -> ExternalEvent {
    ExternalEvent {
        cycle,
        kind: EventKind::Progress { request, confirmed },
    }
}

fn answer(cycle: u128, request: RequestKey, error: Option<u64>) -> ExternalEvent {
    ExternalEvent {
        cycle,
        kind: EventKind::Response {
            request,
            outcome: error.map_or_else(
                || RequestOutcome::Success(vec![]),
                |confirmed| RequestOutcome::Error { confirmed },
            ),
        },
    }
}

fn memory(space: AddressSpace, bytes: Vec<u8>) -> MemoryBytes {
    MemoryBytes {
        space,
        base: 0,
        bytes,
    }
}

#[test]
fn global_copy_snapshots_overlap_and_preserves_its_failed_prefix() {
    let (work, bench) = build_bench(FETCH);
    let target = (&*work, &*bench, FETCH);
    let machine = MachineProfile::reference();
    let request = tag(0, 1);
    let initial: Vec<_> = (0..88).map(|byte| (13 + 19 * byte) as u8).collect();
    let shared = vec![0x66; 88];
    for (name, source, destination, to_shared, timed_error) in [
        ("forward overlap", 0, 8, false, false),
        ("backward overlap", 8, 0, false, false),
        ("disjoint cross-region copy", 0, 8, true, false),
        (
            "timed failure preserves only confirmed bytes",
            0,
            8,
            false,
            true,
        ),
    ] {
        let target_expression = if to_shared {
            format!("{destination} [0,67108864]")
        } else {
            destination.to_string()
        };
        let program = format!(
            "{{movi 1,0,{target_expression}; movi 2,0,{source}}}
             {{movi 3,0,1 [1]}}
             {{dma.copy 1,2,3 [0]; st.lsb 0,0,0}}
             {{dma.wait 0,0,0}}
             {{halt 0,0,0}}"
        );
        let image = executable_mode(&program, &machine, u8::from(timed_error), [64, 3, 64, 64]);
        let (count, wire, replay) = if timed_error {
            (
                32,
                "4 1 0 1 2 20 0 0 0 1 0\n5 1 0 1 2 3f 0 0 0 0 0\n6 1 0 1 0 0 20 1 1 0 1\n",
                vec![progress(4, request, 32), answer(6, request, Some(32))],
            )
        } else {
            (
                65,
                "4 1 0 1 2 20 0 0 0 1 0\n5 1 0 1 2 40 0 0 0 1 0\n6 1 0 1 0 0 0 1 0 0 1\n",
                vec![
                    progress(4, request, 32),
                    progress(5, request, 64),
                    answer(6, request, None),
                ],
            )
        };
        let out = compare_dma(
            target,
            name,
            &image,
            timed_error.then_some(Cause::External),
            vec![
                memory(AddressSpace::Dram, initial.clone()),
                memory(AddressSpace::Shared, shared.clone()),
                local(0, &[0xabababab, 0]),
            ],
            (wire, replay),
        );
        let (space, mut expected) = if to_shared {
            (AddressSpace::Shared, shared.clone())
        } else {
            (AddressSpace::Dram, initial.clone())
        };
        expected[destination..destination + count]
            .copy_from_slice(&initial[source..source + count]);
        let result = out
            .snapshot
            .memory
            .iter()
            .find(|item| item.space == space)
            .unwrap();
        assert_eq!(&result.bytes[..expected.len()], &expected, "{name}");
        if timed_error {
            let fault = out.snapshot.contexts[0].suspended.as_ref().unwrap();
            assert!(fault.bank.requests[0].leases.is_empty());
            let progress = fault.fault.external.unwrap();
            assert_eq!(
                (progress.completed, progress.unit, progress.irreversible),
                (32, ProgressUnit::Bytes, true)
            );
        }
    }
    let zero = executable(
        "{movi 1,0,63}\n{dma.copy 1,1,0 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
        &machine,
    );
    compare(target, "empty global copy", &zero, None, vec![]);
    let bad = executable(
        "{movi 1,0,0 [16777216]; movi 2,0,8}\n{dma.copy 0,1,2 [0]; movi 8,0,7}\n{halt 0,0,0}",
        &machine,
    );
    let out = compare(
        target,
        "global source endpoint fault",
        &bad,
        Some(Cause::Data),
        vec![],
    );
    let fault = out.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(fault.fault.bad_address, Some(1 << 30));
    assert!(fault.bank.requests.is_empty());
    assert_eq!(fault.bank.registers.scalar[8], 0);
    let high = executable(
        "{movi 1,0,0 [16384]; movi 2,0,8 [16384]}\n{movi 3,0,8}\n{dma.copy 2,1,3 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
        &machine,
    );
    let high_seed = MemoryBytes {
        space: AddressSpace::Dram,
        base: 1 << 20,
        bytes: (0..16).collect(),
    };
    let high_out = compare_dma(
        target,
        "global addresses beyond the local aperture",
        &high,
        None,
        vec![high_seed],
        ("4 1 0 1 0 0 0 1 0 0 1\n", vec![answer(4, request, None)]),
    );
    assert!(high_out.trace.iter().any(|entry| matches!(&entry.event,
        strata64::v1::execution::TraceKind::Publication(publication)
            if publication.base == (1<<20)+8 && publication.bytes == (0..8).collect::<Vec<_>>())));
    println!("V1_DMA_COPY overlap_snapshot=true endpoint_fault=true exact_error_prefix=true");
}

#[test]
fn overlapping_copy_samples_after_older_put_and_uses_no_local_service() {
    let (work, bench) = build_bench_in(FETCH, "-peer");
    let target = (&*work, &*bench, FETCH);
    let machine = MachineProfile::reference();
    let image = executable(
        "{movi 2,0,32 [0]; movi 3,0,8}
         {dma.put 0,0,2 [0]; movi 4,0,1 [1]}
         {dma.copy 3,0,4 [1]}
         {dma.wait 0,0,0}
         {nop.n 0,0,0}
         {dma.wait 1,0,0}
         {halt 0,0,0}",
        &machine,
    );
    let put = tag(0, 1);
    let copy = tag(1, 2);
    let original: Vec<_> = (0..144).map(|byte| (1 + 3 * byte) as u8).collect();
    let payload = vec![0xdd; 32];
    let out = compare_dma(
        target,
        "copy after older put",
        &image,
        None,
        vec![
            memory(AddressSpace::Local(0), payload.clone()),
            memory(AddressSpace::Dram, original.clone()),
        ],
        (
            "4 1 1 1 2 20 0 0 0 0 0\n5 1 0 1 0 0 0 1 0 0 1\n6 1 1 1 2 20 0 0 0 1 0\n7 1 1 1 2 40 0 0 0 1 0\n8 1 1 1 0 0 0 1 0 0 1\n",
            vec![
                answer(5, put, None),
                progress(6, copy, 32),
                progress(7, copy, 64),
                answer(8, copy, None),
            ],
        ),
    );
    let mut source = original.clone();
    source[..32].copy_from_slice(&payload);
    let mut expected = source.clone();
    expected[8..73].copy_from_slice(&source[..65]);
    let dram = out
        .snapshot
        .memory
        .iter()
        .find(|item| item.space == AddressSpace::Dram)
        .unwrap();
    assert_eq!(&dram.bytes[..144], &expected);

    let image = executable(
        "{movi 2,0,32 [0]; movi 3,0,0 [1]}
         {dma.get 0,0,2 [0]; movi 4,0,1 [1]}
         {dma.copy 3,0,4 [1]}
         {dma.wait 0,0,0}
         {ld.lsd 8,0,0}
         {dma.wait 1,0,0}
         {nop.n 0,0,2}
         {halt 0,0,0}",
        &machine,
    );
    let beat: String = original[..32]
        .iter()
        .rev()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let wire = format!(
        "3 1 0 1 1 0 {beat} 1 0 1 1\n5 1 1 1 2 20 0 0 0 1 0\n6 1 1 1 2 40 0 0 0 1 0\n7 1 1 1 0 0 0 1 0 0 1\n"
    );
    let out = compare_dma(
        target,
        "copy alongside inbound publication",
        &image,
        None,
        vec![memory(AddressSpace::Dram, original.clone())],
        (
            &wire,
            vec![
                answer(3, put, None),
                progress(5, copy, 32),
                progress(6, copy, 64),
                answer(7, copy, None),
            ],
        ),
    );
    let local = out
        .snapshot
        .memory
        .iter()
        .find(|item| item.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(&local.bytes[..32], &original[..32]);
    println!(
        "V1_DMA_COPY_SHARED tagged_order=true snapshot_at_first_beat=true independent_local_service=true"
    );
}
