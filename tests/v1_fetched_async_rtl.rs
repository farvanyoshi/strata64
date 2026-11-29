#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{
    ReadResponse, build_bench, build_bench_in, compare, compare_events, executable,
    executable_mode, local,
};
use strata64::v1::{
    diagnostic::Cause,
    execution::{AddressSpace, MemoryBytes, RequestOutcome, TraceKind},
    profile::MachineProfile,
    rtl_scalar::FetchProfile,
};

const FETCH: FetchProfile = FetchProfile::AsyncMemory;

fn response(cycle: u128, tag: u8, generation: u128, sequence: u128, value: u64) -> ReadResponse {
    ReadResponse {
        cycle,
        epoch: 1,
        tag,
        generation,
        sequence,
        value,
        error: false,
        accepted: true,
    }
}

fn global(space: AddressSpace, words: &[u64]) -> MemoryBytes {
    MemoryBytes {
        space,
        base: 0,
        bytes: words.iter().flat_map(|word| word.to_le_bytes()).collect(),
    }
}

#[test]
fn async_response_is_eligible_on_final_drain_boundary_only_once() {
    let (work, bench) = build_bench_in(FETCH, "-fault-boundary");
    let profile = MachineProfile::reference();
    for (name, earlier_write, ready) in [
        ("fault-without-drain", "", 3),
        ("fault-after-drain", "; vrcp 1,0,0 [1]", 8),
    ] {
        let bytes = executable(
            &format!(
                "{{movi 4,0,1}}
                 {{ldg.async 0,0,0; ldg.async 1,0,0{earlier_write}}}
                 {{vld 5,4,0}}
                 {{ldg.wait 8,0,0}}
                 {{ldg.wait 9,1,0}}
                 {{halt 0,0,0}}"
            ),
            &profile,
        );
        let out = compare_events(
            (&work, &bench, FETCH),
            name,
            &bytes,
            Some(Cause::Data),
            vec![global(AddressSpace::Dram, &[77])],
            &[
                response(ready, 0, 1, 1, 77),
                ReadResponse {
                    accepted: false,
                    ..response(ready, 1, 1, 2, 77)
                },
            ],
        );
        let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
        assert_eq!(
            (saved.fault.detected_cycle, saved.fault.ready_cycle),
            (3, ready)
        );
        assert_eq!(
            saved.bank.requests[0].outcome,
            Some(RequestOutcome::Success(77_u64.to_le_bytes().to_vec()))
        );
        assert_eq!(saved.bank.requests[1].outcome, None);
    }
}

#[test]
fn async_waits_bypass_on_the_publication_boundary_and_preserve_fence_tags() {
    let (work, bench) = build_bench(FETCH);
    let profile = MachineProfile::reference();
    let bytes = executable(
        "{movi 3,0,8; movi 4,0,16}
         {ldg.async 0,0,0; ldg.async 1,3,0}
         {mul 12,3,3}
         {fence 0,0,0}
         {ldg.wait 8,0,0}
         {add 10,8,12}
         {ldg.wait 9,1,0}
         {and 9,9,4}
         {ldg.async 0,9,0}
         {ldg.wait 11,0,0}
         {st.lsd 11,0,0}
         {halt 0,0,0}",
        &profile,
    );
    let early = [
        response(3, 0, 1, 1, 37),
        response(4, 1, 1, 2, 16),
        response(12, 0, 2, 3, 91),
    ];
    let late = [
        ReadResponse {
            accepted: false,
            ..response(3, 1, 1, 2, 999)
        },
        response(4, 0, 1, 1, 37),
        ReadResponse {
            epoch: 2,
            accepted: false,
            ..response(5, 1, 1, 2, 999)
        },
        response(8, 1, 1, 2, 16),
        ReadResponse {
            accepted: false,
            ..response(13, 0, 1, 1, 999)
        },
        response(16, 0, 2, 3, 91),
    ];
    for (name, events, expected) in [
        ("early-responses", early.as_slice(), [5, 6, 8, 12]),
        ("late-with-stale-responses", late.as_slice(), [8, 9, 11, 16]),
    ] {
        let out = compare_events(
            (&work, &bench, FETCH),
            name,
            &bytes,
            None,
            vec![global(AddressSpace::Dram, &[37, 16, 91])],
            events,
        );
        let bank = &out.snapshot.contexts[0].bank;
        assert_eq!(&bank.registers.scalar[8..13], &[37, 16, 101, 91, 64]);
        assert!(bank.requests.is_empty());
        let waits: Vec<_> = out
            .trace
            .iter()
            .filter_map(|r| matches!(r.event, TraceKind::WaitPublication { .. }).then_some(r.cycle))
            .collect();
        assert_eq!(waits, expected);
        let memory = out
            .snapshot
            .memory
            .iter()
            .find(|m| m.space == AddressSpace::Local(0))
            .unwrap();
        assert_eq!(&memory.bytes[..8], &91_u64.to_le_bytes());
    }
    println!(
        "V1_ASYNC_WAIT dual_submit=true fence_retains_tags=true same_boundary_bypass=true stale_responses_held=true"
    );
}

#[test]
fn async_read_failure_saves_tag_identity_without_consumption_and_drains() {
    let (work, bench) = build_bench_in(FETCH, "-error");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "{movi 8,0,9}
         {ldg.async 3,0,0}
         {mul 12,8,8}
         {ldg.wait 8,3,0}
         {nop.n 0,0,2}
         {halt 0,0,0}",
        &profile,
    );
    let out = compare_events(
        (&work, &bench, FETCH),
        "async-failure",
        &bytes,
        Some(Cause::External),
        vec![local(0, &[11, 0])],
        &[ReadResponse {
            error: true,
            ..response(5, 3, 1, 1, 0)
        }],
    );
    let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(
        (saved.fault.detected_cycle, saved.fault.ready_cycle),
        (5, 6)
    );
    assert_eq!(
        (
            saved.bank.registers.scalar[8],
            saved.bank.registers.scalar[12]
        ),
        (9, 81)
    );
    assert_eq!(saved.bank.requests.len(), 1);
    assert_eq!(saved.wait.as_ref().unwrap().requests[0].tag.index, 3);
    assert!(!saved.fault.external.unwrap().irreversible);
    println!(
        "V1_ASYNC_FAILURE terminal_tag_retained=true failed_wait_unpublished=true exact_drain=true"
    );
}

#[test]
fn global_address_fault_cancels_the_other_memory_slot_and_integer_result() {
    let (work, bench) = build_bench_in(FETCH, "-address");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "{movi 3,0,1}
         {ldg.async 0,0,0; ldg.async 1,3,0; movi 8,0,7}
         {ldg.wait 10,0,0}
         {ldg.wait 11,1,0}
         {halt 0,0,0}",
        &profile,
    );
    let out = compare(
        (&work, &bench, FETCH),
        "unaligned-request",
        &bytes,
        Some(Cause::Data),
        vec![],
    );
    let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert!(saved.bank.requests.is_empty());
    assert_eq!(saved.bank.registers.scalar[8], 0);
    assert_eq!(saved.fault.bad_address, Some(1));
}

#[test]
fn full_async_table_reclaims_a_tag_on_its_wait_publication_cycle() {
    use std::fmt::Write;

    let (work, bench) = build_bench_in(FETCH, "-capacity");
    let profile = MachineProfile::reference();
    let mut source = "{movi 1,0,0 [0,67108864]}\n".to_string(); // 1 << 60, shared region.
    for even in (0..16).step_by(2) {
        writeln!(
            source,
            "{{ldg.async {even},1,0; ldg.async {},1,0}}",
            even + 1
        )
        .unwrap();
    }
    source.push_str("{fence 0,0,0}\n{ldg.wait 8,0,0}\n{ldg.async 0,1,0}\n");
    for tag in 1..16 {
        writeln!(source, "{{ldg.wait 0,{tag},0}}").unwrap();
    }
    source.push_str("{ldg.wait 9,0,0}\n{halt 0,0,0}");
    let bytes = executable(&source, &profile);
    let value = 0x7654_3210_fedc_ba98;
    let mut external: Vec<_> = (0..16)
        .map(|tag| response(11 + u128::from(tag), tag, 1, u128::from(tag) + 1, value))
        .collect();
    external.push(response(30, 0, 2, 17, value));
    let out = compare_events(
        (&work, &bench, FETCH),
        "full-shared-request-table",
        &bytes,
        None,
        vec![global(AddressSpace::Shared, &[value])],
        &external,
    );
    let bank = &out.snapshot.contexts[0].bank;
    assert!(bank.requests.is_empty());
    assert_eq!(
        (bank.registers.scalar[8], bank.registers.scalar[9]),
        (value, value)
    );
    assert!(out.trace.iter().any(|record| {
        record.cycle == 27 && matches!(record.event, TraceKind::WaitPublication { sequence: 2 })
    }));
    println!("V1_ASYNC_CAPACITY tags=16 shared_region=true same_cycle_tag_reuse=true");
}

#[test]
fn timed_waits_publish_at_fixed_deadlines_even_when_already_ready() {
    let (work, bench) = build_bench_in(FETCH, "-timed");
    let profile = MachineProfile::reference();
    let bytes = executable_mode(
        "{ldg.async 0,0,0}
         {nop.n 0,0,2}
         {ldg.wait 8,0,0}
         {ldg.async 1,0,0}
         {fence 0,0,0}
         {ldg.wait 9,1,0}
         {add 10,8,9}
         {halt 0,0,0}",
        &profile,
        1,
        [4, 64, 64, 2],
    );
    let schedules = [
        ("already-ready", [2, 9]),
        ("available-during-wait", [6, 10]),
        ("on-both-deadlines", [8, 11]),
    ];
    let mut traces = vec![];
    for (name, cycles) in schedules {
        let out = compare_events(
            (&work, &bench, FETCH),
            name,
            &bytes,
            None,
            vec![global(AddressSpace::Dram, &[21])],
            &[
                response(cycles[0], 0, 1, 1, 21),
                response(cycles[1], 1, 1, 2, 21),
            ],
        );
        assert_eq!(out.snapshot.contexts[0].bank.registers.scalar[10], 42);
        let waits: Vec<_> = out
            .trace
            .iter()
            .filter_map(|r| matches!(r.event, TraceKind::WaitPublication { .. }).then_some(r.cycle))
            .collect();
        assert_eq!(waits, [8, 11, 15]);
        traces.push(
            out.trace
                .into_iter()
                .filter(|r| !matches!(r.event, TraceKind::External(_)))
                .collect::<Vec<_>>(),
        );
    }
    assert!(traces.windows(2).all(|p| p[0] == p[1]));
    println!("V1_ASYNC_TIMED schedules=3 wait_cycles=[8,11,15] data_hidden=true");
}

#[test]
fn timed_wait_distinguishes_missing_response_from_an_early_terminal_error() {
    let (work, bench) = build_bench_in(FETCH, "-timed-fault");
    let profile = MachineProfile::reference();
    let bytes = executable_mode(
        "{movi 8,0,17}
         {ldg.async 2,0,0}
         {ldg.wait 8,2,0}
         {halt 0,0,0}",
        &profile,
        1,
        [4, 64, 64, 2],
    );
    let terminal = [ReadResponse {
        error: true,
        ..response(3, 2, 1, 1, 0)
    }];
    for (name, cause, external) in [
        ("missed-deadline", Cause::Deadline, &[][..]),
        ("known-error-withheld", Cause::External, &terminal[..]),
    ] {
        let out = compare_events(
            (&work, &bench, FETCH),
            name,
            &bytes,
            Some(cause),
            vec![],
            external,
        );
        let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
        assert_eq!(
            (saved.fault.detected_cycle, saved.fault.ready_cycle),
            (7, 7)
        );
        assert_eq!(saved.bank.registers.scalar[8], 17);
        assert_eq!(saved.bank.requests.len(), 1);
        assert_eq!(saved.wait.as_ref().unwrap().deadline, Some(7));
    }
    println!("V1_ASYNC_TIMED_FAULT deadline_cycle=7 retained_pending_and_terminal_tags=true");
}

#[test]
fn global_stores_and_rmw_share_the_ordered_port_and_return_old_words() {
    let (work, bench) = build_bench_in(FETCH, "-rmw");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "{movi 2,0,40 [0]; movi 3,0,1}
         {sub 1,0,3; movi 4,0,9}
         {stg 0,0,2; amo.add 1,0,1}
         {amo.swap 2,0,4; amo.cas 3,0,2 [4]}
         {amo.cas 4,0,4 [4]}
         {fence 0,0,0}
         {ldg.wait 8,0,0}
         {ldg.wait 9,1,0}
         {ldg.wait 10,2,0}
         {ldg.wait 11,3,0}
         {ldg.wait 12,4,0}
         {ldg.async 0,0,0}
         {ldg.wait 13,0,0}
         {halt 0,0,0}",
        &profile,
    );
    let events = [
        response(4, 0, 1, 1, 0),  // store 40
        response(5, 1, 1, 2, 40), // add -1
        response(6, 2, 1, 3, 39), // swap in 9
        response(7, 3, 1, 4, 9),  // matching CAS writes 40
        response(8, 4, 1, 5, 40), // nonmatching CAS
        response(15, 0, 2, 6, 40),
    ];
    let out = compare_events(
        (&work, &bench, FETCH),
        "ordered-global-rmw",
        &bytes,
        None,
        vec![global(AddressSpace::Dram, &[17])],
        &events,
    );
    let bank = &out.snapshot.contexts[0].bank;
    assert_eq!(&bank.registers.scalar[8..14], &[0, 40, 39, 9, 40, 40]);
    let writes: Vec<_> = out
        .trace
        .iter()
        .filter_map(|r| match &r.event {
            TraceKind::Publication(bytes) if bytes.space == AddressSpace::Dram => Some((
                r.cycle,
                u64::from_le_bytes(bytes.bytes.as_slice().try_into().unwrap()),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(writes, [(4, 40), (5, 39), (6, 9), (7, 40)]);
    println!(
        "V1_ASYNC_ATOMICS store=true add=true swap=true cas_match_and_miss=true ordered_publications=4"
    );
}

#[test]
fn global_fence_failure_retains_the_prior_irreversible_write() {
    let (work, bench) = build_bench_in(FETCH, "-write-failure");
    let profile = MachineProfile::reference();
    let bytes = executable(
        "{movi 3,0,17; movi 8,0,23}
         {stg 0,0,3; amo.swap 1,0,8}
         {fence 0,0,0}
         {ldg.wait 12,0,0}
         {ldg.wait 13,1,0}
         {halt 0,0,0}",
        &profile,
    );
    let out = compare_events(
        (&work, &bench, FETCH),
        "fence-write-error",
        &bytes,
        Some(Cause::External),
        vec![global(AddressSpace::Dram, &[5])],
        &[
            response(3, 0, 1, 1, 0),
            ReadResponse {
                error: true,
                ..response(4, 1, 1, 2, 0)
            },
        ],
    );
    let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(saved.fault.detected_cycle, 4);
    assert!(saved.bank.requests[0].progress.irreversible);
    assert!(!saved.bank.requests[1].progress.irreversible);
    let dram = out
        .snapshot
        .memory
        .iter()
        .find(|r| r.space == AddressSpace::Dram && r.base == 0)
        .unwrap();
    assert_eq!(&dram.bytes[..8], &17_u64.to_le_bytes());
    println!("V1_ASYNC_WRITE_ERROR completed_store_preserved=true failed_atomic_unpublished=true");
}
