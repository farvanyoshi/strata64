#[path = "support/v1_image.rs"]
mod fixture;

use std::{collections::BTreeMap, sync::Arc};
use strata64::{
    Result,
    v1::{
        assembly::assemble,
        deployment::ContextId,
        diagnostic::{TagIdentity, TagKind},
        image::{InspectedImage, Overlay},
        image_writer::{ImageSegment, ImageSpec, SegmentContents},
        install::{
            ContextStop, Continuations, InstallUpdate, InstallationBackend, InstallationBoundary,
            Installer, StageId, StagedCode,
        },
        profile::MachineProfile,
        verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
    },
};

const THREAD: ContextId = ContextId { core: 0, thread: 0 };

struct Backend {
    boundary: InstallationBoundary,
    stages: BTreeMap<StageId, StagedCode>,
    returns: Vec<u32>,
    invalidations: usize,
    fail: bool,
}
impl Backend {
    fn vacant() -> Self {
        Self {
            boundary: InstallationBoundary {
                revision: 0,
                last_epoch: 0,
                current: None,
                contexts: vec![],
                shared_work_pending: false,
            },
            stages: BTreeMap::new(),
            returns: vec![],
            invalidations: 0,
            fail: false,
        }
    }
}

fn stopped() -> ContextStop {
    ContextStop {
        context: THREAD,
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

impl InstallationBackend for Backend {
    fn installation_boundary(&self) -> InstallationBoundary {
        self.boundary.clone()
    }
    fn staged_code(&self, id: StageId) -> Result<StagedCode> {
        self.stages
            .get(&id)
            .cloned()
            .ok_or_else(|| "no consumed ifetch completion".into())
    }
    fn commit_installation(
        &mut self,
        observed: &InstallationBoundary,
        update: InstallUpdate<'_>,
    ) -> Result<()> {
        if self.fail || &self.boundary != observed {
            return Err("fixture refused compare-and-swap".into());
        }
        match update {
            InstallUpdate::Activate {
                deployment,
                consumed,
            } => {
                for ticket in consumed {
                    self.stages.remove(ticket);
                }
                self.boundary.current = Some(deployment.identity());
                self.boundary.last_epoch = deployment.identity().epoch;
                self.boundary.contexts = vec![stopped()];
                self.returns
                    .clone_from(&deployment.permissions()[0].return_bitmap);
            }
            InstallUpdate::Remove { epoch } => {
                self.boundary.last_epoch = epoch;
                self.boundary.current = None;
                self.boundary.contexts.clear();
                self.returns.fill(0);
            }
        }
        self.stages.clear();
        self.boundary.revision += 1;
        self.invalidations += 1;
        Ok(())
    }
}

fn approval(source: &str, staged: Option<u32>) -> VerifiedDeployment {
    let meta = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let p = MachineProfile::reference();
    let mut segments = vec![ImageSegment {
        id: 0,
        base: 0,
        supervisor: false,
        contents: SegmentContents::Code(assemble(source, p.bundle_limits()).unwrap()),
    }];
    if let Some(word) = staged {
        segments.push(ImageSegment {
            id: 1,
            base: 64,
            supervisor: false,
            contents: SegmentContents::Code(vec![word]),
        });
    }
    let overlays: Vec<_> = staged
        .into_iter()
        .map(|word| Overlay {
            region_id: 1,
            global_source: 0,
            byte_count: 4,
            digest: strata64::v1::metadata::sha256(&word.to_le_bytes()),
            entry_targets: [64].into(),
        })
        .collect();
    let file = ImageSpec {
        entry: 0,
        core: None,
        segments: &segments,
        handlers: &[],
        overlays: &overlays,
        deployment: meta.deployment(),
        proofs: meta.proof_inputs(),
    }
    .emit(&p)
    .unwrap();
    let image = InspectedImage::parse(&file, &p).unwrap();
    verify_v1(
        &AnalysisInputs::new(&image, &p).unwrap(),
        &Default::default(),
    )
    .unwrap()
}

#[test]
fn replacement_and_removal_require_every_context_and_clear_old_permissions() {
    let mut loader = Installer::new(Backend::vacant()).unwrap();
    let first = loader
        .activate(approval(
            "{br.call @callee}\n{halt 0,0,0}\ncallee:\n{br.ret 0,0,0}",
            None,
        ))
        .unwrap();
    assert_eq!(loader.backend().returns[0], 2);
    assert!(first.permissions()[1].return_bitmap.iter().all(|w| *w == 0));
    let next = approval("{halt 0,0,0}", None);
    let changes: &[fn(&mut ContextStop)] = &[
        |s| s.stopped = false,
        |s| s.pending_writes = true,
        |s| s.live_requests = true,
        |s| s.live_leases = true,
        |s| s.open_store_epoch = true,
        |s| s.committing = true,
        |s| s.active_cache_work = true,
        |s| s.dirty_cache = true,
        |s| s.suspended_pc = Some(1),
        |s| s.waiting = true,
        |s| s.remaining_delay = 1,
        |s| s.continuations = Continuations::Unknown,
        |s| s.continuations = Continuations::Retained(vec![1]),
    ];
    for change in changes {
        let mut stop = stopped();
        change(&mut stop);
        loader.backend_mut().boundary.contexts = vec![stop];
        assert!(loader.activate(next.clone()).is_err());
        assert!(loader.remove().is_err());
        assert_eq!(loader.current().unwrap().identity(), first.identity());
    }
    loader.backend_mut().boundary.contexts.clear();
    assert!(loader.remove().is_err());
    loader.backend_mut().boundary.contexts = vec![stopped()];
    loader.backend_mut().fail = true;
    assert!(loader.activate(next.clone()).is_err());
    assert_eq!(loader.backend().returns[0], 2);
    loader.backend_mut().fail = false;
    let second = loader.activate(next.clone()).unwrap();
    assert!(first.check_current(Some(second.identity())).is_err());
    assert!(loader.backend().returns.iter().all(|w| *w == 0));
    loader.remove().unwrap();
    assert!(loader.current().is_none());
    let third = loader.activate(next).unwrap();
    assert_eq!(third.identity().epoch, first.identity().epoch + 3);
    assert_eq!(loader.backend().invalidations, 4);
}

#[test]
fn staged_bytes_need_a_live_ticket_and_matching_fresh_approval() {
    let mut loader = Installer::new(Backend::vacant()).unwrap();
    let first = loader.activate(approval("{halt 0,0,0}", None)).unwrap();
    let word = assemble("{halt 0,0,0}", Default::default()).unwrap()[0];
    let new = approval("{halt 0,0,0}", Some(word));
    assert!(
        loader
            .activate(new.clone())
            .unwrap_err()
            .contains("staged activation")
    );
    let id = StageId {
        owner: THREAD,
        tag: 2,
        generation: 3,
    };
    let stage = StagedCode {
        id,
        epoch: first.identity().epoch,
        destination: 256,
        global_source: 0,
        bytes: Arc::from(word.to_le_bytes()),
        tag: TagIdentity {
            bank: TagKind::Dma,
            index: 2,
            generation: 3,
        },
    };
    assert!(loader.activate_staged(new.clone(), &[id]).is_err());
    loader.backend_mut().stages.insert(
        id,
        StagedCode {
            epoch: 0,
            ..stage.clone()
        },
    );
    assert!(loader.activate_staged(new.clone(), &[id]).is_err());
    loader.backend_mut().stages.insert(
        id,
        StagedCode {
            bytes: Arc::from([0u8; 4]),
            ..stage.clone()
        },
    );
    assert!(loader.activate_staged(new.clone(), &[id]).is_err());
    loader.backend_mut().stages.insert(
        id,
        StagedCode {
            global_source: 4,
            ..stage.clone()
        },
    );
    assert!(
        loader
            .activate_staged(new.clone(), &[id])
            .unwrap_err()
            .contains("staging source")
    );
    loader.backend_mut().stages.insert(id, stage);
    assert!(
        !loader.current().unwrap().permissions()[0]
            .bundle_starts
            .contains(&64)
    );
    assert!(loader.activate_staged(new.clone(), &[id, id]).is_err());
    let active = loader.activate_staged(new.clone(), &[id]).unwrap();
    assert!(active.permissions()[0].bundle_starts.contains(&64));
    assert!(loader.activate_staged(new, &[id]).is_err());
}
