#[path = "support/v1_image.rs"]
mod fixture;

use std::{cell::RefCell, collections::BTreeMap};
use strata64::{
    Result,
    v1::{
        assembly::assemble,
        deployment::{ContextId, Deployment},
        image::{InspectedImage, Overlay},
        image_writer::{ImageSegment, ImageSpec, SegmentContents},
        install::{ContextStop, Continuations, InstallationBoundary, InstalledIdentity, StageId},
        metadata::{Json, parse_json, sha256},
        profile::MachineProfile,
        rtl_scalar::{
            CODE_WORDS, ScalarFetchImage,
            activation::{
                ActivationTransport, FetchedActivation, FetchedBoundary, StageBeat,
                StageObservation, StageTransfer, StagedAppend,
            },
        },
        verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
    },
};

const ID: ContextId = ContextId { core: 0, thread: 0 };
const BOOT: &str = "{movi 1,0,28; movi 2,0,40 [0]}
    {ifetch 1,0,2 [0]}
    {dma.wait 0,0,0}
    {halt 0,0,0}";
const OVERLAY: &str = "{halt 0,0,0}
    {br.call @leaf}
    {halt 0,0,0}
    leaf:
    {movi 8,0,9}
    {br.ret 0,0,0}
    {halt 0,0,0}
    {halt 0,0,0}
    {halt 0,0,0}
    {halt 0,0,0}
    {halt 0,0,0}";

fn checked(boot: &str, overlay: Option<(usize, u64, &str)>, entry: usize) -> VerifiedDeployment {
    let profile = MachineProfile::reference();
    let template = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let Json::Object(mut manifest) = parse_json(template.deployment().bytes()).unwrap() else {
        panic!("expected a deployment object");
    };
    let Json::Array(entries) = manifest.get_mut("contexts").unwrap() else {
        panic!("expected one context array");
    };
    let Json::Object(context) = &mut entries[0] else {
        panic!("expected a context object");
    };
    context.insert("entry".into(), Json::Number(entry as u64));
    let deployment = Deployment::parse(&Json::Object(manifest).canonical(), &profile).unwrap();
    let mut code = vec![ImageSegment {
        id: 0,
        base: 0,
        supervisor: false,
        contents: SegmentContents::Code(assemble(boot, profile.bundle_limits()).unwrap()),
    }];
    let mut overlays = vec![];
    if let Some((base, source, text)) = overlay {
        let words = assemble(text, profile.bundle_limits()).unwrap();
        let bytes: Vec<_> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        code.push(ImageSegment {
            id: 1,
            base: base as u64,
            supervisor: false,
            contents: SegmentContents::Code(words),
        });
        overlays.push(Overlay {
            region_id: 1,
            global_source: source,
            byte_count: bytes.len() as u64,
            digest: sha256(&bytes),
            entry_targets: [if entry < base { base } else { entry }].into(),
        });
    }
    let file = ImageSpec {
        entry,
        core: None,
        segments: &code,
        handlers: &[],
        overlays: &overlays,
        deployment: &deployment,
        proofs: template.proof_inputs(),
    }
    .emit(&profile)
    .unwrap();
    let image = InspectedImage::parse(&file, &profile).unwrap();
    verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap()
}

fn stopped() -> ContextStop {
    ContextStop {
        context: ID,
        stopped: true,
        pending_writes: false,
        live_requests: false,
        live_leases: false,
        open_store_epoch: false,
        committing: false,
        active_cache_work: false,
        dirty_cache: false,
        suspended_pc: None,
        waiting: false,
        remaining_delay: 0,
        continuations: Continuations::Empty,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Device {
    boundary: FetchedBoundary,
    executable: Vec<u8>,
    returns: Vec<u32>,
    inactive: Vec<u8>,
    consumed: BTreeMap<StageId, StageTransfer>,
    buffered_fetch: bool,
}

struct MockTransport {
    device: RefCell<Device>,
    refuse_commit: bool,
    stale_readback: bool,
}

impl MockTransport {
    fn vacant() -> Self {
        Self {
            device: RefCell::new(Device {
                boundary: FetchedBoundary {
                    installation: InstallationBoundary {
                        revision: 0,
                        last_epoch: 0,
                        current: None,
                        contexts: vec![],
                        shared_work_pending: false,
                    },
                    executable_words: 0,
                    entry_pc: 0,
                    local_reset_ready: true,
                },
                executable: vec![],
                returns: vec![0; CODE_WORDS / 32],
                inactive: vec![0; 4 * CODE_WORDS],
                consumed: BTreeMap::new(),
                buffered_fetch: false,
            }),
            refuse_commit: false,
            stale_readback: false,
        }
    }

    fn device(&mut self) -> &mut Device {
        let device = self.device.get_mut();
        device.boundary.installation.revision += 1;
        device
    }
}

impl Device {
    fn range(transfer: StageTransfer) -> std::ops::Range<usize> {
        let base = transfer.destination as usize;
        base..base + transfer.bytes as usize
    }

    fn activate(&mut self, identity: InstalledIdentity, entry: u32, words: u32, returns: &[u32]) {
        self.boundary.installation.revision += 1;
        self.boundary.installation.last_epoch = identity.epoch;
        self.boundary.installation.current = Some(identity);
        self.boundary.installation.contexts = vec![stopped()];
        self.boundary.entry_pc = entry;
        self.boundary.executable_words = words;
        self.returns.copy_from_slice(returns);
        self.buffered_fetch = false;
        self.consumed.clear();
    }
}

impl ActivationTransport for MockTransport {
    fn boundary(&self) -> FetchedBoundary {
        self.device.borrow().boundary.clone()
    }
    fn read_staged(&self, expected: &FetchedBoundary, transfer: StageTransfer) -> Result<Vec<u8>> {
        let mut device = self.device.borrow_mut();
        if device.boundary != *expected || device.consumed.get(&transfer.id) != Some(&transfer) {
            return Err("mock staging readback has a stale boundary or receipt".into());
        }
        let bytes = device.inactive[Device::range(transfer)].to_vec();
        if self.stale_readback {
            device.boundary.installation.revision += 1;
        }
        Ok(bytes)
    }
    fn boot(
        &mut self,
        expected: &FetchedBoundary,
        next: InstalledIdentity,
        image: &ScalarFetchImage,
    ) -> Result<()> {
        let device = self.device.get_mut();
        if device.boundary != *expected {
            return Err("mock boot boundary changed".into());
        }
        device.executable = image
            .words()
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect();
        device.activate(
            next,
            image.entry() as u32,
            image.words().len() as u32,
            image.return_permissions(),
        );
        Ok(())
    }
    fn append(&mut self, update: &StagedAppend) -> Result<()> {
        let device = self.device.get_mut();
        if self.refuse_commit || &device.boundary != update.expected() {
            return Err("mock rejected compare-and-commit".into());
        }
        let range = Device::range(update.transfer());
        assert_eq!(range.start, device.executable.len());
        assert_eq!(range.end, update.executable_words() as usize * 4);
        assert_eq!(&device.inactive[range], update.bytes());
        assert_eq!(update.return_bitmap().len(), CODE_WORDS / 32);
        assert_eq!(
            update.next().epoch,
            device.boundary.installation.last_epoch + 1
        );
        device.executable.extend_from_slice(update.bytes());
        device.activate(
            update.next(),
            update.entry_pc(),
            update.executable_words(),
            update.return_bitmap(),
        );
        Ok(())
    }
}

fn transfer(epoch: u128, tag: u8, generation: u128, destination: u64, bytes: u64) -> StageTransfer {
    StageTransfer {
        epoch,
        id: StageId {
            owner: ID,
            tag,
            generation,
        },
        global_source: 0,
        destination,
        bytes,
    }
}

fn issue(
    loader: &mut FetchedActivation<MockTransport>,
    cycle: u128,
    transfer: StageTransfer,
) -> Result<()> {
    loader.observe_staging(StageObservation {
        cycle,
        beat: None,
        published: None,
        issued: Some(transfer),
    })
}

fn beat(transfer: StageTransfer, offset: u64, bytes: &[u8]) -> StageBeat<'_> {
    StageBeat {
        transfer,
        destination: transfer.destination + offset,
        bytes,
    }
}

fn deliver(loader: &mut FetchedActivation<MockTransport>, observation: StageObservation<'_>) {
    let device = loader.transport_mut().device();
    if let Some(beat) = &observation.beat {
        let start = beat.destination as usize;
        device.inactive[start..start + beat.bytes.len()].copy_from_slice(beat.bytes);
    }
    if let Some(transfer) = observation.published {
        device.consumed.insert(transfer.id, transfer);
    }
    loader.observe_staging(observation).unwrap();
}

fn complete(loader: &mut FetchedActivation<MockTransport>, transfer: StageTransfer, bytes: &[u8]) {
    issue(loader, 2, transfer).unwrap();
    for (n, chunk) in bytes.chunks(32).enumerate() {
        let offset = n * 32;
        deliver(
            loader,
            StageObservation {
                cycle: 4 + n as u128,
                beat: Some(beat(transfer, offset as u64, chunk)),
                published: (offset + chunk.len() == bytes.len()).then_some(transfer),
                issued: None,
            },
        );
    }
}

#[test]
fn exact_consumed_stage_appends_with_new_entry_and_complete_permissions() {
    let candidate = checked(BOOT, Some((7, 0, OVERLAY)), 8);
    let bytes = &candidate.images()[0].image().regions()[1].bytes;
    let mut loader = FetchedActivation::new(MockTransport::vacant()).unwrap();
    let old = loader.activate(checked(BOOT, None, 0)).unwrap();
    let ready = transfer(old.identity().epoch, 0, 1, 28, bytes.len() as u64);
    assert_eq!(bytes.len(), 40);
    assert_eq!(loader.transport().boundary().executable_words, 7);
    assert!(loader.activate(candidate.clone()).is_err());
    issue(&mut loader, 2, ready).unwrap();
    deliver(
        &mut loader,
        StageObservation {
            cycle: 4,
            beat: Some(beat(ready, 0, &bytes[..32])),
            published: None,
            issued: None,
        },
    );
    let partial = loader.transport().device.borrow().clone();
    assert!(loader.activate_staged(candidate.clone(), ready).is_err());
    assert_eq!(*loader.transport().device.borrow(), partial);
    deliver(
        &mut loader,
        StageObservation {
            cycle: 5,
            beat: Some(beat(ready, 32, &bytes[32..])),
            published: Some(ready),
            issued: None,
        },
    );
    assert_eq!(loader.staged_code(ready.id).unwrap().bytes.as_ref(), bytes);
    loader.transport_mut().device().buffered_fetch = true;
    let next = loader.activate_staged(candidate.clone(), ready).unwrap();
    assert_eq!(next.identity().epoch, old.identity().epoch + 1);
    assert_eq!(next.identity().approval, candidate.digest());
    assert!(old.check_current(Some(next.identity())).is_err());
    assert!(loader.staged_code(ready.id).is_err());
    let device = loader.transport().device.borrow();
    assert_eq!(&device.executable[..28], &partial.executable);
    assert_eq!(&device.executable[28..], bytes);
    assert_eq!(
        (device.boundary.entry_pc, device.boundary.executable_words),
        (8, 17)
    );
    assert_eq!(device.returns[0], 1 << 9);
    assert!(device.returns[1..].iter().all(|word| *word == 0));
    assert!(!device.buffered_fetch);
    assert!(device.consumed.is_empty());
}

#[test]
fn a_verified_staged_suffix_can_preserve_the_resident_entry() {
    let candidate = checked("{halt 0,0,0}", Some((1, 0, "{halt 0,0,0}")), 0);
    let bytes = &candidate.images()[0].image().regions()[1].bytes;
    let mut loader = FetchedActivation::new(MockTransport::vacant()).unwrap();
    let old = loader.activate(checked("{halt 0,0,0}", None, 0)).unwrap();
    let ready = transfer(old.identity().epoch, 0, 1, 4, bytes.len() as u64);
    complete(&mut loader, ready, bytes);
    loader.activate_staged(candidate.clone(), ready).unwrap();
    let boundary = loader.transport().boundary();
    assert_eq!((boundary.entry_pc, boundary.executable_words), (0, 2));
}

#[test]
fn corrupt_evidence_and_compare_failures_leave_activation_retryable() {
    let candidate = checked(BOOT, Some((7, 0, OVERLAY)), 8);
    let (bad_source, bad_code) = (
        checked(BOOT, Some((7, 4, OVERLAY)), 8),
        checked(BOOT, Some((7, 0, &OVERLAY.replace("8,0,9", "8,0,11"))), 8),
    );
    let bytes = &candidate.images()[0].image().regions()[1].bytes;
    let mut loader = FetchedActivation::new(MockTransport::vacant()).unwrap();
    let old = loader.activate(checked(BOOT, None, 0)).unwrap();
    let ready = transfer(old.identity().epoch, 0, 1, 28, bytes.len() as u64);
    complete(&mut loader, ready, bytes);

    for (image, fragment) in [
        (bad_source, "staging source"),
        (bad_code, "verified final bytes"),
    ] {
        let prior = loader.transport().device.borrow().clone();
        let error = loader.activate_staged(image, ready).unwrap_err();
        assert!(error.contains(fragment), "{error}");
        assert_eq!(*loader.transport().device.borrow(), prior);
    }
    assert!(
        loader
            .activate_staged(
                candidate.clone(),
                StageTransfer {
                    id: StageId {
                        generation: 2,
                        ..ready.id
                    },
                    ..ready
                }
            )
            .is_err()
    );

    loader.transport_mut().device().inactive[28] ^= 1;
    let prior = loader.transport().device.borrow().clone();
    let error = loader
        .activate_staged(candidate.clone(), ready)
        .unwrap_err();
    assert!(error.contains("inactive instruction SRAM"), "{error}");
    assert_eq!(*loader.transport().device.borrow(), prior);
    loader.transport_mut().device().inactive[28] ^= 1;

    let wrong_token = StageTransfer {
        global_source: 8,
        ..ready
    };
    loader
        .transport_mut()
        .device()
        .consumed
        .insert(ready.id, wrong_token);
    let prior = loader.transport().device.borrow().clone();
    assert!(loader.activate_staged(candidate.clone(), ready).is_err());
    assert_eq!(*loader.transport().device.borrow(), prior);
    loader
        .transport_mut()
        .device()
        .consumed
        .insert(ready.id, ready);

    loader.transport_mut().refuse_commit = true;
    let prior = loader.transport().device.borrow().clone();
    assert!(loader.activate_staged(candidate.clone(), ready).is_err());
    assert_eq!(*loader.transport().device.borrow(), prior);
    loader.transport_mut().refuse_commit = false;

    loader.transport_mut().stale_readback = true;
    let mut expected = loader.transport().device.borrow().clone();
    expected.boundary.installation.revision += 1;
    assert!(loader.activate_staged(candidate.clone(), ready).is_err());
    assert_eq!(*loader.transport().device.borrow(), expected);
    assert_eq!(loader.current().unwrap().identity(), old.identity());
    assert_eq!(loader.staged_code(ready.id).unwrap().bytes.as_ref(), bytes);
    loader.transport_mut().stale_readback = false;

    loader.activate_staged(candidate, ready).unwrap();
}

#[test]
fn same_tag_generation_in_another_epoch_cannot_reanimate_retired_receipts() {
    let candidate = checked(BOOT, Some((7, 0, OVERLAY)), 8);
    let bytes = &candidate.images()[0].image().regions()[1].bytes;
    let mut loader = FetchedActivation::new(MockTransport::vacant()).unwrap();
    let boot = checked(BOOT, None, 0);
    let first = loader.activate(boot.clone()).unwrap();
    let old = transfer(first.identity().epoch, 0, 1, 28, bytes.len() as u64);
    complete(&mut loader, old, bytes);

    let reboot = loader.activate(boot).unwrap();
    let current = StageTransfer {
        epoch: reboot.identity().epoch,
        ..old
    };
    complete(&mut loader, current, bytes);
    assert_eq!(old.id, current.id);
    let prior = loader.transport().device.borrow().clone();
    let error = loader.activate_staged(candidate.clone(), old).unwrap_err();
    assert!(error.contains("stale epoch"), "{error}");
    assert_eq!(*loader.transport().device.borrow(), prior);
    loader.activate_staged(candidate, current).unwrap();
}

#[test]
fn an_inactive_gap_cannot_be_made_executable_by_a_prefix_update() {
    let candidate = checked(BOOT, Some((8, 0, OVERLAY)), 9);
    let bytes = &candidate.images()[0].image().regions()[1].bytes;
    let mut loader = FetchedActivation::new(MockTransport::vacant()).unwrap();
    let first = loader.activate(checked(BOOT, None, 0)).unwrap();
    let ready = transfer(first.identity().epoch, 0, 1, 32, bytes.len() as u64);
    complete(&mut loader, ready, bytes);
    let prior = loader.transport().device.borrow().clone();
    let error = loader.activate_staged(candidate, ready).unwrap_err();
    assert!(error.contains("installed prefix"), "{error}");
    assert_eq!(*loader.transport().device.borrow(), prior);
}

#[test]
fn activation_requires_closed_resources_known_continuations_and_pristine_local_store() {
    let candidate = checked(BOOT, Some((7, 0, OVERLAY)), 8);
    let bytes = &candidate.images()[0].image().regions()[1].bytes;
    let mut loader = FetchedActivation::new(MockTransport::vacant()).unwrap();
    let old = loader.activate(checked(BOOT, None, 0)).unwrap();
    let ready = transfer(old.identity().epoch, 0, 1, 28, bytes.len() as u64);
    complete(&mut loader, ready, bytes);
    let blockers: &[fn(&mut ContextStop)] = &[
        |state| state.stopped = false,
        |state| state.pending_writes = true,
        |state| state.live_requests = true,
        |state| state.live_leases = true,
        |state| state.open_store_epoch = true,
        |state| state.committing = true,
        |state| state.active_cache_work = true,
        |state| state.dirty_cache = true,
        |state| state.suspended_pc = Some(0),
        |state| state.waiting = true,
        |state| state.remaining_delay = 1,
        |state| state.continuations = Continuations::Unknown,
        |state| state.continuations = Continuations::Retained(vec![0]),
    ];
    for blocker in blockers {
        let stop = &mut loader
            .transport_mut()
            .device()
            .boundary
            .installation
            .contexts[0];
        *stop = stopped();
        blocker(stop);
        let prior = loader.transport().device.borrow().clone();
        assert!(loader.activate_staged(candidate.clone(), ready).is_err());
        assert_eq!(*loader.transport().device.borrow(), prior);
    }
    let device = loader.transport_mut().device();
    device.boundary.installation.contexts = vec![stopped()];
    device.boundary.local_reset_ready = false;
    let prior = loader.transport().device.borrow().clone();
    assert!(loader.activate_staged(candidate.clone(), ready).is_err());
    assert_eq!(*loader.transport().device.borrow(), prior);
    loader.transport_mut().device().boundary.local_reset_ready = true;

    let wrong_identity = &mut loader
        .transport_mut()
        .device()
        .boundary
        .installation
        .current;
    *wrong_identity = Some(InstalledIdentity {
        approval: [0; 32],
        ..old.identity()
    });
    let prior = loader.transport().device.borrow().clone();
    assert!(loader.activate_staged(candidate.clone(), ready).is_err());
    assert_eq!(*loader.transport().device.borrow(), prior);
    assert_eq!(loader.current().unwrap().identity(), old.identity());
    loader
        .transport_mut()
        .device()
        .boundary
        .installation
        .current = Some(old.identity());
    loader.activate_staged(candidate, ready).unwrap();
}

#[test]
fn staging_journal_rejects_partial_and_unordered_events_and_retires_overwrites() {
    let candidate = checked(BOOT, Some((7, 0, OVERLAY)), 8);
    let bytes = &candidate.images()[0].image().regions()[1].bytes;
    let mut loader = FetchedActivation::new(MockTransport::vacant()).unwrap();
    let old = loader.activate(checked(BOOT, None, 0)).unwrap();
    let ready = transfer(old.identity().epoch, 0, 1, 28, bytes.len() as u64);
    assert!(issue(&mut loader, 1, StageTransfer { epoch: 0, ..ready }).is_err());
    assert!(
        issue(
            &mut loader,
            1,
            StageTransfer {
                destination: 24,
                ..ready
            }
        )
        .is_err()
    );
    assert!(issue(&mut loader, 1, StageTransfer { bytes: 0, ..ready }).is_err());
    assert!(
        issue(
            &mut loader,
            1,
            StageTransfer {
                destination: u64::MAX - 3,
                ..ready
            }
        )
        .is_err()
    );
    issue(&mut loader, 2, ready).unwrap();
    let overlap = transfer(old.identity().epoch, 1, 1, 32, 4);
    assert!(issue(&mut loader, 3, overlap).is_err());
    assert!(
        loader
            .observe_staging(StageObservation {
                cycle: 3,
                beat: Some(beat(ready, 4, &bytes[..32])),
                published: None,
                issued: None,
            })
            .is_err()
    );
    assert!(
        loader
            .observe_staging(StageObservation {
                cycle: 3,
                beat: Some(beat(ready, 0, &bytes[..32])),
                published: Some(ready),
                issued: None,
            })
            .is_err()
    );
    assert!(loader.staged_code(ready.id).is_err());
    deliver(
        &mut loader,
        StageObservation {
            cycle: 4,
            beat: Some(beat(ready, 0, &bytes[..32])),
            published: None,
            issued: None,
        },
    );
    // The old wait and a new allocation can share a boundary. There is no
    // visibility for the second transfer until its own successful wait.
    deliver(
        &mut loader,
        StageObservation {
            cycle: 5,
            beat: Some(beat(ready, 32, &bytes[32..])),
            published: Some(ready),
            issued: Some(overlap),
        },
    );
    assert!(loader.staged_code(ready.id).is_ok());
    assert!(loader.staged_code(overlap.id).is_err());
    assert!(loader.activate_staged(candidate.clone(), ready).is_err());
    assert!(issue(&mut loader, 5, ready).is_err());
    assert!(issue(&mut loader, 6, ready).is_err());
    // This is a physical write. No second publication is needed to make
    // the earlier overlapping receipt unusable for activation.
    deliver(
        &mut loader,
        StageObservation {
            cycle: 6,
            beat: Some(beat(overlap, 0, &[0x55; 4])),
            published: None,
            issued: None,
        },
    );
    assert!(loader.staged_code(ready.id).is_err());
    assert!(loader.staged_code(overlap.id).is_err());
    assert!(loader.activate_staged(candidate, ready).is_err());
    assert_eq!(loader.current().unwrap().identity(), old.identity());
    assert_eq!(loader.transport().boundary().executable_words, 7);
}
