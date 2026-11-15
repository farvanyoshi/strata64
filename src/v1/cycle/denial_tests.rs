use super::*;
use crate::v1::{
    execution::{EventKind, ExecutionBackend, ExternalEvent, RequestOutcome, resume},
    install::{InstallationBackend, Installer},
    verify::{inputs::AnalysisInputs, tests::fixture, verify_v1},
};

#[test]
fn refused_receiver_preserves_original_dma_extent_and_cannot_publish() {
    let profile = MachineProfile::reference();
    let source = "{movi 2,0,16}\n{dma.put 3,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let image = fixture::state_model_image(source, 0, false, 5);
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let approval = verify_v1(&inputs, &Default::default()).unwrap();
    let mut loader = Installer::new(CycleSimulator::default()).unwrap();
    let image = loader.activate(approval).unwrap();
    let binding = ExecutionBinding::installed(&image);
    let revision = loader.backend().installation_boundary().revision;
    loader
        .backend_mut()
        .initialize_scenario(binding, revision, &[])
        .unwrap();
    let before = loader.backend().snapshot(&image).unwrap().memory;
    let id = ContextId { core: 0, thread: 0 };
    let backend = loader.backend_mut();
    backend.step(&image).unwrap();
    backend.step(&image).unwrap();
    // Inject a receiver-grant refusal at the fabric boundary. The approved
    // fixture's operand names DRAM. This private probe substitutes a valid
    // remote-local address whose owner has granted no lease.
    let remote = (2u64 << 60) | (1u64 << 48);
    backend
        .machine
        .as_mut()
        .unwrap()
        .contexts
        .get_mut(&id)
        .unwrap()
        .regs
        .scalar[3] = remote;
    backend.step(&image).unwrap();
    backend.step(&image).unwrap();
    let slot = backend.response_slots(binding, 4).unwrap().pop().unwrap();
    assert_eq!((slot.maximum_confirmed, slot.chunk_limit), (0, 0));
    let frozen = backend.snapshot(&image).unwrap();
    let revision = backend.installation_boundary().revision;
    let event = |outcome| ExternalEvent {
        cycle: 4,
        kind: EventKind::Response {
            request: slot.key,
            outcome,
        },
    };
    assert!(
        backend
            .apply_external(
                binding,
                revision,
                4,
                &[event(RequestOutcome::Error { confirmed: 1 })]
            )
            .is_err()
    );
    assert_eq!(backend.snapshot(&image).unwrap(), frozen);
    backend
        .apply_external(
            binding,
            revision,
            4,
            &[event(RequestOutcome::Success(vec![]))],
        )
        .unwrap();
    let stop = backend.run(&image, 10, |_| {}).unwrap();
    let ExecutionStop::Architectural(fault) = stop else {
        panic!("{stop:?}")
    };
    assert_eq!(fault.cause, Cause::External);
    assert!(!fault.retryable);
    let progress = fault.external.unwrap();
    assert_eq!(progress.completed, 0);
    assert!(!progress.irreversible);
    let state = backend.snapshot(&image).unwrap();
    let request = &state.contexts[0].suspended.as_ref().unwrap().bank.requests[0];
    assert_eq!(request.key, slot.key);
    assert_eq!(&request.captured[..3], &[remote, 0, 16]);
    assert!(
        request
            .leases
            .iter()
            .all(|l| l.space == AddressSpace::Local(0))
    );
    assert_eq!(
        request.outcome,
        Some(RequestOutcome::Error { confirmed: 0 })
    );
    assert_eq!(state.memory, before);
    assert!(resume(backend, &image, &inputs, id, None, &Default::default()).is_err());
    assert_eq!(backend.snapshot(&image).unwrap(), state);
}
