#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{build_bench, compare, compare_dma, executable, executable_mode, local};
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
