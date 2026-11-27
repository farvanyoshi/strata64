#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{
    build_bench, build_bench_in, compare, compare_dma, executable, executable_mode, local,
};
use std::fmt::Write;
use strata64::v1::{
    deployment::ContextId,
    diagnostic::{Cause, TagIdentity, TagKind},
    execution::{
        AddressSpace, EventKind, ExternalEvent, MemoryBytes, RequestKey, RequestOutcome, TraceKind,
    },
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{CODE_WORDS, FetchProfile, ScalarFetchImage},
    verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
};

const FETCH: FetchProfile = FetchProfile::InstructionStaging;
const STAGING: AddressSpace = AddressSpace::InstructionStaging(0);
const PROGRAM: &str = "{movi 1,0,4 [4]; movi 2,0,4 [1]}
    {ifetch 1,0,2 [0]}
    {nop.n 0,0,3}
    {dma.wait 0,0,0}
    {ld.lsb.u 8,1,0}
    {nop.n 0,0,2}
    {halt 0,0,0}";

fn tag(index: u8, generation: u128, sequence: u128) -> RequestKey {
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

fn seed(space: AddressSpace, base: u64, bytes: Vec<u8>) -> MemoryBytes {
    MemoryBytes { space, base, bytes }
}

#[derive(Default)]
struct DmaEvents {
    wire: String,
    replay: Vec<ExternalEvent>,
}

impl DmaEvents {
    fn beat(&mut self, cycle: u128, key: RequestKey, offset: usize, data: &[u8], last: bool) {
        let mut payload = [0; 32];
        payload[..data.len()].copy_from_slice(data);
        let payload: String = payload
            .iter()
            .rev()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let reply = u8::from(last);
        writeln!(
            self.wire,
            "{cycle:x} 1 {:x} {:x} 1 {offset:x} {payload} {reply} 0 1 {reply}",
            key.tag.index, key.tag.generation
        )
        .unwrap();
        if last {
            self.response(cycle, key, RequestOutcome::Success(vec![]));
        }
    }

    fn complete(&mut self, first: u128, key: RequestKey, data: &[u8]) {
        let packets = data.len().div_ceil(32);
        for (index, packet) in data.chunks(32).enumerate() {
            self.beat(
                first + index as u128,
                key,
                32 * index,
                packet,
                index + 1 == packets,
            );
        }
    }

    fn fail(&mut self, cycle: u128, key: RequestKey) {
        writeln!(
            self.wire,
            "{cycle:x} 1 {:x} {:x} 0 0 0 1 1 0 1",
            key.tag.index, key.tag.generation
        )
        .unwrap();
        self.response(cycle, key, RequestOutcome::Error { confirmed: 0 });
    }

    fn reject(&mut self, cycle: u128, epoch: u128, key: RequestKey) {
        writeln!(
            self.wire,
            "{cycle:x} {epoch:x} {:x} {:x} 1 0 0 1 0 0 0",
            key.tag.index, key.tag.generation
        )
        .unwrap();
    }

    fn response(&mut self, cycle: u128, request: RequestKey, outcome: RequestOutcome) {
        self.replay.push(ExternalEvent {
            cycle,
            kind: EventKind::Response { request, outcome },
        });
    }

    fn replay(&self) -> (&str, Vec<ExternalEvent>) {
        (&self.wire, self.replay.clone())
    }
}

#[test]
fn the_fetched_instruction_staging_profile_requires_independent_approval() {
    let profile = MachineProfile::reference();
    let checked = |source| -> VerifiedDeployment {
        let bytes = executable(source, &profile);
        let image = InspectedImage::parse(&bytes, &profile).unwrap();
        verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap()
    };
    let approval = checked(PROGRAM);
    let payload = ScalarFetchImage::from_verified_for(&approval, FETCH).unwrap();
    let image = approval.images()[0].image();
    assert_eq!(payload.profile().name(), "rtl-v1-ifetch-fetch");
    assert_eq!(payload.image_identity(), image.digest());
    assert!(payload.words().len() * 4 <= 260);
    assert!(payload.return_permissions().iter().all(|&word| word == 0));
    assert!(ScalarFetchImage::from_verified_for(&approval, FetchProfile::CopyDma).is_err());

    let unsupported_tag = checked(
        &PROGRAM
            .replace("ifetch 1,0,2 [0]", "ifetch 1,0,2 [2]")
            .replace("dma.wait 0,0,0", "dma.wait 2,0,0"),
    );
    assert!(ScalarFetchImage::from_verified_for(&unsupported_tag, FETCH).is_err());

    let resident = executable(
        "{movi 2,0,4}\n{ifetch 0,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
        &profile,
    );
    let image = InspectedImage::parse(&resident, &profile).unwrap();
    let failure = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .expect_err("verification must reject staging over installed code");
    assert!(
        failure
            .to_string()
            .contains("overlaps installed executable bytes"),
        "{failure}"
    );
}

#[test]
fn fetched_instruction_staging_is_private_through_wait_success_or_failure() {
    let (work, bench) = build_bench(FETCH);
    let target = (&*work, &*bench, FETCH);
    let profile = MachineProfile::reference();
    let source: Vec<u8> = (0..72).map(|byte| (37 * byte + 17) as u8).collect();
    let allocation = tag(0, 1, 1);
    for (name, arrival, timeout, external_error, expected_cycle, cause) in [
        ("already ready", 3, None, false, 9, None),
        ("late functional", 9, None, false, 13, None),
        (
            "publication exactly at deadline",
            9,
            Some(7),
            false,
            13,
            None,
        ),
        (
            "early success hidden by timed wait",
            3,
            Some(7),
            false,
            13,
            None,
        ),
        (
            "incomplete publication at deadline",
            7,
            Some(4),
            false,
            10,
            Some(Cause::Deadline),
        ),
        (
            "external error after one packet",
            3,
            None,
            true,
            7,
            Some(Cause::External),
        ),
    ] {
        let bytes = executable_mode(
            PROGRAM,
            &profile,
            u8::from(timeout.is_some()),
            [64, timeout.unwrap_or(64), 64, 64],
        );
        let mut events = DmaEvents::default();
        if external_error {
            events.beat(arrival, allocation, 0, &source[..32], false);
            events.fail(arrival + 1, allocation);
        } else {
            events.complete(arrival, allocation, &source[..68]);
        }
        let out = compare_dma(
            target,
            name,
            &bytes,
            cause,
            vec![
                seed(AddressSpace::Dram, 0, source.clone()),
                seed(AddressSpace::Local(0), 256, vec![0xbc; 80]),
            ],
            events.replay(),
        );
        let published = out.trace.iter().find_map(|entry| match &entry.event {
            TraceKind::Publication(memory) if memory.space == STAGING => {
                Some((entry.cycle, memory))
            }
            _ => None,
        });
        let staged = out
            .snapshot
            .memory
            .iter()
            .find(|memory| memory.space == STAGING);
        if let Some(cause) = cause {
            assert!(published.is_none() && staged.is_none(), "{name}");
            let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
            assert_eq!(
                (saved.fault.cause, saved.fault.detected_cycle),
                (cause, expected_cycle)
            );
            let request = &saved.bank.requests[0];
            assert_eq!(request.key, allocation);
            let lease = &request.leases[0];
            assert_eq!(
                (lease.space, lease.base, lease.bytes, lease.write),
                (STAGING, 260, 68, true)
            );
        } else {
            let (cycle, memory) = published.expect("successful wait publishes staged bytes");
            assert_eq!(
                (cycle, memory.base, memory.bytes.as_slice()),
                (expected_cycle, 260, &source[..68])
            );
            assert_eq!(staged, Some(memory), "{name}");
            assert_eq!(
                out.snapshot.contexts[0].bank.registers.scalar[8], 0xbc,
                "{name}"
            );
        }
    }
    println!("V1_IFETCH_PRIVATE early=true late=true timed=true deadline=true error=true");
}

#[test]
fn fetched_instruction_staging_keeps_leases_and_generations_separate_from_local_dma() {
    let (work, bench) = build_bench_in(FETCH, "-tags");
    let target = (&*work, &*bench, FETCH);
    let profile = MachineProfile::reference();
    let bytes = executable(
        "{movi 1,0,4 [1]; movi 2,0,4}
         {ifetch 1,0,2 [0]; movi 3,0,4}
         {dma.get 1,0,2 [1]}
         {dma.wait 1,0,0}
         {dma.wait 0,0,0}
         {ifetch 1,3,2 [0]}
         {dma.wait 0,0,0}
         {br.call @worker}
         {halt 0,0,0}
         worker:
         {movi 8,0,17}
         {br.ret 0,0,0}",
        &profile,
    );
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let load = ScalarFetchImage::from_verified_for(&approval, FETCH).unwrap();
    // The raw start probe adds one syllable to the prefix limit. Place the
    // staged word immediately after the resident image to exercise that word.
    assert_eq!(load.words().len() * 4, 68);
    let (first, remaining) = load.return_permissions().split_first().unwrap();
    assert_eq!(*first, 1 << 14);
    assert!(remaining.iter().all(|&word| word == 0));

    let source = vec![0x12, 0x34, 0x56, 0x78, 0xba, 0xdc, 0xfe, 0x90];
    let old = tag(0, 1, 1);
    let local_request = tag(1, 1, 2);
    let replacement = tag(0, 2, 3);
    let mut events = DmaEvents::default();
    events.complete(4, old, &source[..4]);
    events.complete(5, local_request, &source[..4]);
    events.reject(7, 1, old);
    events.reject(8, 0, replacement);
    events.complete(9, replacement, &source[4..]);
    let out = compare_dma(
        target,
        "tag reuse after staging wait",
        &bytes,
        None,
        vec![
            seed(AddressSpace::Dram, 0, source.clone()),
            local(64, &[0xc7c7c7c7; 2]),
        ],
        events.replay(),
    );
    let staged = out
        .snapshot
        .memory
        .iter()
        .filter(|memory| memory.space == STAGING)
        .collect::<Vec<_>>();
    assert_eq!(staged, [&seed(STAGING, 68, source[4..].to_vec())]);
    let memory = out
        .snapshot
        .memory
        .iter()
        .find(|memory| memory.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(&memory.bytes[64..68], &[0xc7; 4]);
    assert_eq!(&memory.bytes[68..72], &source[..4]);
    assert_eq!(&out.snapshot.contexts[0].tag_generations[16..18], &[2, 1]);
    let bank = &out.snapshot.contexts[0].bank;
    assert_eq!(bank.registers.scalar[8], 17);
    assert_eq!(bank.registers.branch[0], 14);
    let issues = out
        .trace
        .iter()
        .filter_map(|entry| match entry.event {
            TraceKind::Issue { pc } => Some((entry.cycle, pc)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(issues.ends_with(&[(9, 13), (12, 15), (13, 16), (16, 14)]));
    println!("V1_IFETCH_TAGS coexist_local=true reallocation=true stale_epoch=true");
    println!("V1_IFETCH_GUARD raw_start_held=true native_return=true");
}

#[test]
fn fetched_instruction_staging_checks_byte_extents_and_handles_zero() {
    let (work, bench) = build_bench_in(FETCH, "-bounds");
    let target = (&*work, &*bench, FETCH);
    let profile = MachineProfile::reference();
    let top = (CODE_WORDS * 4 - 4) as u64;
    let top_image = executable(
        "{movi 1,0,60 [2047]; movi 2,0,4}
         {movi 3,0,4 [0,67108864]}
         {ifetch 1,3,2 [1]}
         {dma.wait 1,0,0}
         {halt 0,0,0}",
        &profile,
    );
    let mut events = DmaEvents::default();
    let data = [0x27, 0x63, 0xaa, 0xff];
    events.complete(4, tag(1, 1, 1), &data);
    let top_out = compare_dma(
        target,
        "highest instruction word from shared memory",
        &top_image,
        None,
        vec![seed(AddressSpace::Shared, 0, [[0; 4], data].concat())],
        events.replay(),
    );
    assert!(
        top_out
            .snapshot
            .memory
            .contains(&seed(STAGING, top, data.to_vec()))
    );

    let empty = executable(
        "{movi 1,0,3; movi 3,0,0 [0,16777216]}
         {ifetch 1,3,0 [0]}
         {dma.wait 0,0,0}
         {halt 0,0,0}",
        &profile,
    );
    let empty = compare(target, "zero instruction DMA", &empty, None, vec![]);
    assert!(
        !empty
            .snapshot
            .memory
            .iter()
            .any(|memory| memory.space == STAGING)
    );
    assert_eq!(empty.snapshot.contexts[0].tag_generations[16], 1);

    for (name, destination, count, bad_address) in [
        ("unaligned instruction destination", "1 [4]", 4, 257),
        ("unaligned instruction byte count", "0 [4]", 6, 256),
        ("instruction-store endpoint", "60 [2047]", 8, top),
    ] {
        let bytes = executable(
            &format!(
                "{{movi 1,0,{destination}; movi 2,0,{count}}}
                 {{ifetch 1,0,2 [0]; movi 8,0,7}}
                 {{dma.wait 0,0,0}}
                 {{halt 0,0,0}}"
            ),
            &profile,
        );
        let out = compare(target, name, &bytes, Some(Cause::Data), vec![]);
        let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
        assert_eq!(saved.fault.bad_address, Some(bad_address));
        assert!(saved.bank.requests.is_empty());
        assert_eq!(saved.bank.registers.scalar[8], 0);
    }
    println!("V1_IFETCH_BOUNDS full_capacity_end=true empty=true cancelled_bundle=true");
}
