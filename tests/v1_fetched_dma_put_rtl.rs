#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{
    build_bench, build_bench_in, compare, compare_dma, executable, executable_mode, local,
};
use strata64::v1::{
    deployment::ContextId,
    diagnostic::{Cause, TagIdentity, TagKind},
    execution::{AddressSpace, EventKind, ExternalEvent, MemoryBytes, RequestKey, RequestOutcome},
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::FetchProfile,
    verify::{inputs::AnalysisInputs, verify_v1},
};

const FETCH: FetchProfile = FetchProfile::OutboundDma;
const PROGRAM: &str = "{movi 1,0,13; movi 2,0,13 [1]}
{movi 3,0,1 [1]}
{dma.put 2,1,3 [0]; ld.lsb.u 8,1,0}
{dma.wait 0,0,0}
{st.lsb 0,1,0}
{halt 0,0,0}";

fn phase(cycle: u128, kind: EventKind) -> ExternalEvent {
    ExternalEvent { cycle, kind }
}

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

fn progress(cycle: u128, request: RequestKey, confirmed: u64) -> ExternalEvent {
    phase(cycle, EventKind::Progress { request, confirmed })
}

fn response(cycle: u128, request: RequestKey, error: Option<u64>) -> ExternalEvent {
    phase(
        cycle,
        EventKind::Response {
            request,
            outcome: error.map_or_else(
                || RequestOutcome::Success(vec![]),
                |confirmed| RequestOutcome::Error { confirmed },
            ),
        },
    )
}

fn seed(space: AddressSpace, bytes: Vec<u8>) -> MemoryBytes {
    MemoryBytes {
        space,
        base: 0,
        bytes,
    }
}

#[test]
fn outbound_dma_accepts_before_fault_service_and_closes_on_stop() {
    let (work, bench) = build_bench_in(FETCH, "-fault-boundary");
    let target = (&*work, &*bench, FETCH);
    let machine = MachineProfile::reference();
    let request = key(0, 1, 1);
    let source: Vec<_> = (1u8..=40).collect();
    for (name, earlier_write, ready) in [
        ("fault without drain", "", 4),
        ("fault on final drain boundary", "; vrcp 1,0,0 [1]", 9),
    ] {
        let image = executable(
            &format!(
                "{{movi 2,0,8; movi 3,0,33 [0]}}
                 {{movi 4,0,1}}
                 {{dma.put 2,0,3 [0]{earlier_write}}}
                 {{vld 5,4,0}}
                 {{dma.wait 0,0,0}}
                 {{nop.n 0,0,6}}
                 {{halt 0,0,0}}"
            ),
            &machine,
        );
        // A pending last byte keeps the offer live until the fault stop.
        let wire = format!("{ready:x} 1 0 1 2 20 0 0 0 1 0\n");
        let out = compare_dma(
            target,
            name,
            &image,
            Some(Cause::Data),
            vec![seed(AddressSpace::Local(0), source.clone())],
            (&wire, vec![progress(ready, request, 32)]),
        );
        let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
        assert_eq!(
            (saved.fault.detected_cycle, saved.fault.ready_cycle),
            (4, ready)
        );
        assert_eq!(saved.bank.requests[0].outcome, None);
        assert_eq!(saved.bank.requests[0].progress.completed, 32);
        let dram = out
            .snapshot
            .memory
            .iter()
            .find(|m| m.space == AddressSpace::Dram)
            .unwrap();
        assert_eq!(&dram.bytes[8..40], &source[..32]);
        assert_eq!(dram.bytes[40], 0);
    }
}

#[test]
fn outbound_dma_publishes_exact_chunks_and_fault_prefixes() {
    let (work, bench) = build_bench(FETCH);
    let target = (&*work, &*bench, FETCH);
    let machine = MachineProfile::reference();
    let tag = key(0, 1, 1);
    let source: Vec<_> = (0..88).map(|n| (17 + 73 * n) as u8).collect();
    for (name, timing, fault, count, wire, schedule) in [
        (
            "consecutive chunks",
            None,
            None,
            65,
            "4 1 0 1 2 20 0 0 0 1 0\n5 1 0 1 2 40 0 0 0 1 0\n6 1 0 1 0 0 0 1 0 0 1\n",
            vec![
                progress(4, tag, 32),
                progress(5, tag, 64),
                response(6, tag, None),
            ],
        ),
        (
            "forged prefix and stale epoch",
            None,
            Some(Cause::External),
            32,
            "4 2 0 1 2 20 0 0 0 0 0\n5 1 0 1 2 20 0 0 0 1 0\n6 1 0 1 0 0 1f 1 1 0 0\n7 1 0 1 0 0 20 1 1 0 1\n",
            vec![progress(5, tag, 32), response(7, tag, Some(32))],
        ),
        (
            "success at deadline",
            Some(2),
            None,
            65,
            "4 1 0 1 2 20 0 0 0 1 0\n5 1 0 1 2 40 0 0 0 1 0\n6 1 0 1 0 0 0 1 0 0 1\n",
            vec![
                progress(4, tag, 32),
                progress(5, tag, 64),
                response(6, tag, None),
            ],
        ),
        (
            "early success waits for Mode T publication",
            Some(4),
            None,
            65,
            "4 1 0 1 2 20 0 0 0 1 0\n5 1 0 1 2 40 0 0 0 1 0\n6 1 0 1 0 0 0 1 0 0 1\n",
            vec![
                progress(4, tag, 32),
                progress(5, tag, 64),
                response(6, tag, None),
            ],
        ),
        (
            "deadline with irreversible prefix",
            Some(2),
            Some(Cause::Deadline),
            32,
            "5 1 0 1 2 20 0 0 0 1 0\n",
            vec![progress(5, tag, 32)],
        ),
    ] {
        let bytes = executable_mode(
            PROGRAM,
            &machine,
            u8::from(timing.is_some()),
            [64, timing.unwrap_or(64), 64, 64],
        );
        let out = compare_dma(
            target,
            name,
            &bytes,
            fault,
            vec![seed(AddressSpace::Local(0), source.clone())],
            (wire, schedule),
        );
        let dram = out
            .snapshot
            .memory
            .iter()
            .find(|m| m.space == AddressSpace::Dram)
            .unwrap();
        assert_eq!(
            &dram.bytes[77..77 + count],
            &source[13..13 + count],
            "{name}"
        );
        assert_eq!(&dram.bytes[77 + count..143], &vec![0; 66 - count], "{name}");
        if let Some(saved) = &out.snapshot.contexts[0].suspended {
            let request = &saved.bank.requests[0];
            assert_eq!(request.progress.completed, count as u64);
            assert!(request.progress.irreversible);
            assert!(!request.leases[0].write);
            assert_eq!((request.leases[0].base, request.leases[0].bytes), (13, 65));
            if fault == Some(Cause::External) {
                assert_eq!(saved.fault.external, Some(request.progress));
            }
        }
    }
    let empty = executable(
        "{movi 1,0,63}\n{dma.put 1,1,0 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
        &machine,
    );
    let out = compare(
        target,
        "zero outbound bytes",
        &empty,
        None,
        vec![local(0, &[31, 7])],
    );
    assert!(out.snapshot.contexts[0].bank.requests.is_empty());
    for (program, name) in [
        (
            PROGRAM.replace("{dma.wait 0,0,0}", "{st.lsb 0,1,0}\n{dma.wait 0,0,0}"),
            "live source",
        ),
        (
            PROGRAM.replace("ld.lsb.u 8,1,0", "st.lsb 0,1,0"),
            "allocating source",
        ),
    ] {
        let bytes = executable(&program, &machine);
        let image = InspectedImage::parse(&bytes, &machine).unwrap();
        let result = verify_v1(
            &AnalysisInputs::new(&image, &machine).unwrap(),
            &Default::default(),
        );
        assert!(result.is_err(), "overlapping store accepted for {name}");
    }
    println!("V1_DMA_PUT signed_alignment=true exact_prefix=true timed_deadline=true");
}

#[test]
fn inbound_wait_shares_capacity_and_forwards_its_final_write_to_put() {
    let (work, bench) = build_bench_in(FETCH, "-mixed");
    let target = (&*work, &*bench, FETCH);
    let machine = MachineProfile::reference();
    let dram: Vec<_> = (0..32).map(|byte| 61 + byte as u8).collect();
    let input = [
        seed(AddressSpace::Dram, dram.clone()),
        seed(
            AddressSpace::Local(0),
            (0..24).map(|byte| 15 + byte as u8).collect(),
        ),
    ];
    let payload: String = dram
        .iter()
        .rev()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let get = key(0, 1, 1);
    let put = key(1, 1, 2);
    for (size, accepted) in [(27, true), (32, false)] {
        let older_get = executable(
            &format!(
                "{{movi 1,0,13; movi 2,0,{size} [0]}}
         {{movi 4,0,0 [2]; movi 5,0,5}}
         {{dma.get 4,0,2 [0]; movi 6,0,0 [4]}}
         {{dma.put 6,1,5 [1]}}
         {{dma.wait 0,0,0}}
         {{ld.lsd 8,4,0}}
         {{dma.wait 1,0,0}}
         {{nop.n 0,0,2}}
         {{halt 0,0,0}}"
            ),
            &machine,
        );
        let wire = format!(
            "4 1 0 1 1 0 {payload} 1 0 1 1\n6 1 1 1 2 5 0 0 0 {} 0\n7 1 1 1 0 0 0 1 0 0 1\n",
            u8::from(accepted)
        );
        let mut events = vec![response(4, get, None)];
        if accepted {
            events.push(progress(6, put, 5));
        }
        events.push(response(7, put, None));
        let out = compare_dma(
            target,
            "shared DMA service capacity",
            &older_get,
            None,
            input.to_vec(),
            (&wire, events),
        );
        assert!(out.trace.iter().any(|record| record.cycle == 6
            && matches!(
                record.event,
                strata64::v1::execution::TraceKind::WaitPublication { sequence: 1 }
            )));
    }

    let reusing_put = executable(
        "{movi 1,0,13; movi 2,0,32 [0]}
         {movi 3,0,0 [4]}
         {dma.get 1,0,2 [0]}
         {dma.wait 0,0,0}
         {dma.put 3,1,2 [0]}
         {dma.wait 0,0,0}
         {halt 0,0,0}",
        &machine,
    );
    let out = compare_dma(
        target,
        "same-boundary get to put",
        &reusing_put,
        None,
        input.to_vec(),
        (
            &format!("5 1 0 1 1 0 {payload} 1 0 1 1\n6 1 0 2 0 0 0 1 0 0 1\n"),
            vec![response(5, get, None), response(6, key(0, 2, 2), None)],
        ),
    );
    let image = out
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Dram)
        .unwrap();
    assert_eq!(&image.bytes[256..288], &dram);
    println!("V1_DMA_DUPLEX shared_cycle_capacity=true same_boundary_read_forwarding=true");
}
