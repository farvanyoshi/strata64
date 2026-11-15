//! Trusted, whole-deployment installation transactions. DMA staging carries bytes
//! only. Executable permissions always come from freshly verified final images.
use super::{
    deployment::ContextId, diagnostic::TagIdentity, image::InspectedImage, metadata::sha256,
    structure::ControlFlowMetadata, verify::VerifiedDeployment,
};
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstalledIdentity {
    pub epoch: u128,
    pub approval: [u8; 32],
    pub profile: [u8; 32],
}

/// A complete permission replacement. Unlisted code intervals and bundle starts
/// are disabled. The return bitmap includes every word, even all-zero words.
#[derive(Clone, Debug)]
pub struct CorePermissions {
    pub core: u8,
    pub code: Vec<CodePermission>,
    pub bundle_starts: BTreeSet<usize>,
    pub control: ControlFlowMetadata,
    pub return_bitmap: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodePermission {
    pub first_pc: usize,
    pub end_pc: usize,
    pub supervisor: bool,
}

/// A token names one installation. Before executing, a backend must compare it
/// to its current identity under the same exclusion as execution.
#[derive(Clone, Debug)]
pub struct InstalledDeployment {
    identity: InstalledIdentity,
    approval: Arc<VerifiedDeployment>,
    permissions: Arc<[CorePermissions]>,
}

impl InstalledDeployment {
    pub fn identity(&self) -> InstalledIdentity {
        self.identity
    }
    pub fn approval(&self) -> &VerifiedDeployment {
        &self.approval
    }
    pub fn permissions(&self) -> &[CorePermissions] {
        &self.permissions
    }
    pub fn image(&self, core: u8) -> Option<&InspectedImage> {
        self.approval
            .images()
            .iter()
            .find(|i| {
                i.core().is_none_or(|c| c == core)
                    && i.image()
                        .deployment()
                        .entries()
                        .iter()
                        .any(|e| e.context.core == core)
            })
            .map(|i| i.image())
    }
    pub fn check_current(&self, current: Option<InstalledIdentity>) -> Result<()> {
        if current != Some(self.identity) {
            return Err("stale or absent installed deployment".into());
        }
        Ok(())
    }
}

/// Backend-attested stop information. Unknown live continuations are represented
/// explicitly. The initial installation policy reboots all contexts, so even
/// known retained continuations prevent replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Continuations {
    Empty,
    Retained(Vec<usize>),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextStop {
    pub context: ContextId,
    pub stopped: bool,
    pub pending_writes: bool,
    pub live_requests: bool,
    pub live_leases: bool,
    pub open_store_epoch: bool,
    pub committing: bool,
    pub active_cache_work: bool,
    pub dirty_cache: bool,
    pub suspended_pc: Option<usize>,
    pub waiting: bool,
    pub remaining_delay: u64,
    pub continuations: Continuations,
}

impl ContextStop {
    pub(crate) fn can_reboot(&self) -> bool {
        self.stopped
            && !self.pending_writes
            && !self.live_requests
            && !self.live_leases
            && !self.open_store_epoch
            && !self.committing
            && !self.active_cache_work
            && !self.dirty_cache
            && self.suspended_pc.is_none()
            && !self.waiting
            && self.remaining_delay == 0
            && self.continuations == Continuations::Empty
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallationBoundary {
    /// Changes on every intervening backend mutation, including DMA publication.
    pub revision: u128,
    /// Never decreases, even after removal.
    pub last_epoch: u128,
    pub current: Option<InstalledIdentity>,
    pub contexts: Vec<ContextStop>,
    /// Unconsumed deliveries or other effects outside individual contexts.
    pub shared_work_pending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct StageId {
    pub owner: ContextId,
    pub tag: u8,
    pub generation: u128,
}

#[derive(Clone, Debug)]
pub struct StagedCode {
    pub id: StageId,
    pub epoch: u128,
    /// Instruction-store byte offset on the owner's core.
    pub destination: u64,
    pub global_source: u64,
    pub bytes: Arc<[u8]>,
    pub tag: TagIdentity,
}

pub enum InstallUpdate<'a> {
    Activate {
        deployment: &'a InstalledDeployment,
        /// Staging tickets are consumed by the same transaction as activation.
        consumed: &'a [StageId],
    },
    Remove {
        epoch: u128,
    },
}

/// Trusted simulator/host adapter. commit must compare the observed boundary
/// under exclusive access, install all regions and complete maps in one update,
/// clear preparation/loop/prefetch state and all retired staging tickets,
/// and reset to verified bootstrap or
/// remove the deployment. On error it must leave the backend unchanged.
/// Staging lookup must refer to successful, consumed ifetch DMA completion.
pub trait InstallationBackend {
    fn installation_boundary(&self) -> InstallationBoundary;
    fn staged_code(&self, id: StageId) -> Result<StagedCode>;
    fn commit_installation(
        &mut self,
        observed: &InstallationBoundary,
        update: InstallUpdate<'_>,
    ) -> Result<()>;
}

pub struct Installer<B> {
    backend: B,
    current: Option<InstalledDeployment>,
}

impl<B: InstallationBackend> Installer<B> {
    /// Attaches to an empty backend, which may already have retired epochs.
    pub fn new(backend: B) -> Result<Self> {
        let boundary = backend.installation_boundary();
        if boundary.current.is_some()
            || !boundary.contexts.is_empty()
            || boundary.shared_work_pending
        {
            return Err("installation backend must be vacant at attachment".into());
        }
        Ok(Self {
            backend,
            current: None,
        })
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Trusted engine access. Operations that affect an installation boundary
    /// must advance the backend revision.
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn current(&self) -> Option<&InstalledDeployment> {
        self.current.as_ref()
    }

    pub fn into_backend(self) -> B {
        self.backend
    }

    fn boundary(&self) -> Result<InstallationBoundary> {
        let boundary = self.backend.installation_boundary();
        if boundary.current != self.current.as_ref().map(InstalledDeployment::identity)
            || boundary
                .current
                .is_some_and(|id| id.epoch != boundary.last_epoch)
        {
            return Err("installation epoch changed in backend".into());
        }
        let expected: BTreeSet<_> = self
            .current
            .iter()
            .flat_map(|current| current.approval.images()[0].image().deployment().entries())
            .map(|e| e.context)
            .collect();
        let observed: BTreeSet<_> = boundary.contexts.iter().map(|c| c.context).collect();
        if observed != expected || boundary.contexts.len() != expected.len() {
            return Err(
                "installation boundary does not cover every enabled context exactly once".into(),
            );
        }
        for stop in &boundary.contexts {
            if !stop.can_reboot() {
                return Err(format!(
                    "core {} context {} is not stopped with closed resources and an empty continuation set",
                    stop.context.core, stop.context.thread
                ));
            }
        }
        if boundary.shared_work_pending {
            return Err("installation would discard pending shared work".into());
        }
        Ok(boundary)
    }

    /// Fresh install or whole-deployment replacement from trusted host bytes.
    /// The backend initializes the new image's data at reset.
    pub fn activate(&mut self, approval: VerifiedDeployment) -> Result<InstalledDeployment> {
        self.activate_impl(approval, &[])
    }

    /// Activate a freshly verified replacement whose newly executable code is
    /// exactly the supplied inactive staged intervals. Resident code and image
    /// data may not change on this path.
    pub fn activate_staged(
        &mut self,
        approval: VerifiedDeployment,
        stages: &[StageId],
    ) -> Result<InstalledDeployment> {
        if stages.is_empty() {
            return Err("staged activation requires at least one completion".into());
        }
        self.activate_impl(approval, stages)
    }

    fn activate_impl(
        &mut self,
        approval: VerifiedDeployment,
        stages: &[StageId],
    ) -> Result<InstalledDeployment> {
        let boundary = self.boundary()?;
        let epoch = boundary
            .last_epoch
            .checked_add(1)
            .ok_or("installation epoch exhausted")?;
        let installed = prepare(approval, epoch)?;
        if stages.is_empty() {
            if installed
                .approval
                .images()
                .iter()
                .any(|image| !image.image().overlays().is_empty())
            {
                return Err("overlay descriptors require staged activation".into());
            }
        } else {
            self.validate_staging(&installed, stages)?;
        }
        self.backend.commit_installation(
            &boundary,
            InstallUpdate::Activate {
                deployment: &installed,
                consumed: stages,
            },
        )?;
        self.current = Some(installed.clone());
        Ok(installed)
    }

    fn validate_staging(&self, new: &InstalledDeployment, stages: &[StageId]) -> Result<()> {
        let old = self
            .current
            .as_ref()
            .ok_or("staging requires an installed source epoch")?;
        let old_contract = old.approval.images()[0].image().deployment();
        let new_contract = new.approval.images()[0].image().deployment();
        if old.identity.profile != new.identity.profile
            || old_contract.mode() != new_contract.mode()
            || old_contract.waits() != new_contract.waits()
            || old_contract.ranges() != new_contract.ranges()
            || !old_contract
                .entries()
                .iter()
                .map(|e| e.context)
                .eq(new_contract.entries().iter().map(|e| e.context))
        {
            return Err(
                "staged activation requires the same profile, contexts, mode, waits and ownership ranges".into(),
            );
        }
        for (previous, entry) in old_contract.entries().iter().zip(new_contract.entries()) {
            // Activation is a full reboot. A redirected context must enter
            // freshly staged code through a declared, independently checked root.
            if previous.pc != entry.pc
                && !new.image(entry.context.core).is_some_and(|image| {
                    image
                        .overlays()
                        .iter()
                        .any(|overlay| overlay.entry_targets.contains(&entry.pc))
                })
            {
                return Err(
                    "changed reset entry must name a verified staged overlay target".into(),
                );
            }
        }
        let mut pending = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for &id in stages {
            if !seen.insert(id) || !old_contract.entries().iter().any(|e| e.context == id.owner) {
                return Err("duplicate staging ticket or inactive staging owner".into());
            }
            let staged = self.backend.staged_code(id)?;
            if staged.id != id
                || staged.epoch != old.identity.epoch
                || staged.tag.bank != super::diagnostic::TagKind::Dma
                || staged.tag.index != id.tag
                || staged.tag.generation != id.generation
                || id.tag >= new.approval.profile().dma_tags
                || id.generation == 0
                || staged.bytes.is_empty()
                || !staged.bytes.len().is_multiple_of(4)
                || !staged.destination.is_multiple_of(4)
                || staged
                    .destination
                    .checked_add(staged.bytes.len() as u64)
                    .is_none_or(|end| end > new.approval.profile().code_bytes())
            {
                return Err("stale or invalid staging completion".into());
            }
            let source_capacity = match staged.global_source >> 60 {
                0 => new.approval.profile().dram_bytes(),
                1 => new.approval.profile().shared_bytes(),
                _ => return Err("staging source is not DRAM or shared scratchpad".into()),
            };
            let source_offset = staged.global_source & ((1 << 60) - 1);
            if source_offset
                .checked_add(staged.bytes.len() as u64)
                .is_none_or(|end| end > source_capacity)
            {
                return Err("staging source exceeds machine profile".into());
            }
            let key = (id.owner.core, staged.destination / 4);
            if pending.insert(key, staged).is_some() {
                return Err("duplicate staged code destination".into());
            }
        }
        for perms in new.permissions() {
            if perms.code.is_empty() {
                continue;
            }
            let old_image = old
                .image(perms.core)
                .ok_or("staging changed core assignment")?;
            let new_image = new.image(perms.core).ok_or("replacement image missing")?;
            if old_image
                .regions()
                .iter()
                .any(|r| r.executable && !new_image.regions().contains(r))
            {
                return Err("staged activation cannot remove or change resident code".into());
            }
            if old_image
                .regions()
                .iter()
                .filter(|r| !r.executable)
                .ne(new_image.regions().iter().filter(|r| !r.executable))
            {
                return Err("staged activation cannot alter initialized data".into());
            }
            for region in new_image.regions().iter().filter(|r| r.executable) {
                let overlays: Vec<_> = new_image
                    .overlays()
                    .iter()
                    .filter(|o| o.region_id == region.id)
                    .collect();
                if old_image.regions().iter().any(|prior| prior == region) {
                    if !overlays.is_empty() {
                        return Err("overlay references resident code".into());
                    }
                    continue;
                }
                let end = region.base + region.bytes.len() as u64 / 4;
                if old_image.regions().iter().any(|r| {
                    r.executable && r.base < end && region.base < r.base + r.bytes.len() as u64 / 4
                }) {
                    return Err("staged code overlaps resident executable bytes".into());
                }
                let stage = pending
                    .remove(&(perms.core, region.base))
                    .ok_or("new executable region has no matching staging completion")?;
                if stage.bytes.as_ref() != region.bytes {
                    return Err("staged code differs from the verified final bytes".into());
                }
                if !overlays.is_empty()
                    && !overlays.iter().any(|o| {
                        o.global_source == stage.global_source && o.digest == stage.digest()
                    })
                {
                    return Err("staging source does not match verified overlay descriptor".into());
                }
            }
        }
        if !pending.is_empty() {
            return Err("unused staging completion".into());
        }
        Ok(())
    }

    pub fn remove(&mut self) -> Result<()> {
        let boundary = self.boundary()?;
        if self.current.is_none() {
            return Err("no installed deployment to remove".into());
        }
        let epoch = boundary
            .last_epoch
            .checked_add(1)
            .ok_or("installation epoch exhausted")?;
        self.backend
            .commit_installation(&boundary, InstallUpdate::Remove { epoch })?;
        self.current = None;
        Ok(())
    }
}

fn prepare(approval: VerifiedDeployment, epoch: u128) -> Result<InstalledDeployment> {
    let profile = approval.profile();
    let words = usize::try_from(profile.code_bytes() / 4)
        .map_err(|_| "instruction store exceeds host size")?;
    if words
        .div_ceil(32)
        .saturating_mul(4)
        .saturating_mul(profile.cores().into())
        > 16 * 1024 * 1024
    {
        return Err("deployment permission bitmaps exceed 16 MiB host limit".into());
    }
    let identity = InstalledIdentity {
        epoch,
        approval: approval.digest(),
        profile: profile.hash(),
    };
    let mut installed = InstalledDeployment {
        identity,
        approval: Arc::new(approval),
        permissions: Arc::from([]),
    };
    let mut permissions = Vec::new();
    for core in 0..installed.approval.profile().cores() {
        let image = installed.image(core);
        let control = image
            .map(|i| i.structure().control().clone())
            .unwrap_or_default();
        let code = image
            .into_iter()
            .flat_map(|i| i.regions())
            .filter(|r| r.executable)
            .map(|r| CodePermission {
                first_pc: r.base as usize,
                end_pc: r.base as usize + r.bytes.len() / 4,
                supervisor: r.supervisor,
            })
            .collect();
        let bundle_starts = image
            .into_iter()
            .flat_map(|i| i.structure().bundles().keys().copied())
            .collect();
        permissions.push(CorePermissions {
            core,
            code,
            bundle_starts,
            return_bitmap: control.return_bitmap(words)?,
            control,
        });
    }
    installed.permissions = permissions.into();
    Ok(installed)
}

impl StagedCode {
    pub fn digest(&self) -> [u8; 32] {
        sha256(&self.bytes)
    }
}
