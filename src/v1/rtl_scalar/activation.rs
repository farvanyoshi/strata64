//! Trusted-host adapter for a verified, contiguous instruction-store append.
//! A staging observation carries evidence only. `Installer` owns authorization.
use super::{CODE_WORDS, FetchProfile, ScalarFetchImage};
use crate::{
    Result,
    v1::{
        deployment::ContextId,
        diagnostic::{TagIdentity, TagKind},
        install::{
            InstallUpdate, InstallationBackend, InstallationBoundary, InstalledDeployment,
            InstalledIdentity, Installer, StageId, StagedCode,
        },
        profile::MachineProfile,
        verify::VerifiedDeployment,
    },
};
use std::{ops::Range, sync::Arc};

const CONTEXT: ContextId = ContextId { core: 0, thread: 0 };
const STAGING_TAGS: usize = 2;

/// Exact identity and geometry sampled from the trusted ifetch sideband.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageTransfer {
    pub epoch: u128,
    pub id: StageId,
    pub global_source: u64,
    pub destination: u64,
    pub bytes: u64,
}

pub struct StageBeat<'a> {
    pub transfer: StageTransfer,
    pub destination: u64,
    /// The exact valid bytes, without bus-lane padding.
    pub bytes: &'a [u8],
}

/// One modeled edge. Sample an old wait's beat and publication before the
/// issue of a replacement tag on the same edge.
pub struct StageObservation<'a> {
    pub cycle: u128,
    pub beat: Option<StageBeat<'a>>,
    pub published: Option<StageTransfer>,
    pub issued: Option<StageTransfer>,
}

/// Transport-attested observation of the loaded slot and the code aperture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchedBoundary {
    pub installation: InstallationBoundary,
    pub executable_words: u32,
    pub entry_pc: u32,
    /// The code-only candidate's zero-initialized local state is already
    /// available. A dirty or unknown local store cannot be rebooted in-place.
    pub local_reset_ready: bool,
}

/// Approval-derived payload for one compare-and-commit operation.
pub struct StagedAppend {
    expected: FetchedBoundary,
    next: InstalledIdentity,
    transfer: StageTransfer,
    entry_pc: u32,
    executable_words: u32,
    bytes: Arc<[u8]>,
    return_bitmap: Vec<u32>,
}

impl StagedAppend {
    pub fn expected(&self) -> &FetchedBoundary {
        &self.expected
    }
    pub fn next(&self) -> InstalledIdentity {
        self.next
    }
    pub fn transfer(&self) -> StageTransfer {
        self.transfer
    }
    pub fn entry_pc(&self) -> u32 {
        self.entry_pc
    }
    pub fn executable_words(&self) -> u32 {
        self.executable_words
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn return_bitmap(&self) -> &[u32] {
        &self.return_bitmap
    }
}

/// Trusted, exclusive access to the fetched core. Boundary revisions must
/// cover every mutation of the attested stop state, epoch or stage contents.
pub trait ActivationTransport {
    fn boundary(&self) -> FetchedBoundary;

    /// Read actual inactive SRAM while checking the captured revision and
    /// successful, still-current consumption identity. Reading must not
    /// invalidate the boundary or consume the receipt.
    fn read_staged(&self, expected: &FetchedBoundary, transfer: StageTransfer) -> Result<Vec<u8>>;

    /// Load the complete verified image and initialize its local state.
    /// Failure preserves the old installation under the same exclusion.
    fn boot(
        &mut self,
        expected: &FetchedBoundary,
        next: InstalledIdentity,
        image: &ScalarFetchImage,
    ) -> Result<()>;

    /// Compare the full observed boundary again, replace the complete map,
    /// publish the new epoch and entry, and clear all fetch/loop/preparation
    /// state and staging receipts together. On error the old active code,
    /// permissions, state, and staging evidence remain usable.
    fn append(&mut self, update: &StagedAppend) -> Result<()>;
}

#[derive(Clone, Copy)]
struct Resident {
    identity: InstalledIdentity,
    entry_pc: u32,
    executable_words: u32,
}

#[derive(Default)]
struct Staging {
    cycle: Option<u128>,
    generation: [u128; STAGING_TAGS],
    pending: [Option<(StageTransfer, Vec<u8>)>; STAGING_TAGS],
    consumed: [Option<(StageTransfer, Arc<[u8]>)>; STAGING_TAGS],
}

fn validate_id(id: StageId) -> Result<usize> {
    let tag = usize::from(id.tag);
    if id.owner != CONTEXT || id.generation == 0 || tag >= STAGING_TAGS {
        return Err("invalid hardware instruction staging identity".into());
    }
    Ok(tag)
}

fn overlaps(left: Range<u64>, right: Range<u64>) -> bool {
    left.start < right.end && right.start < left.end
}

impl StageTransfer {
    fn range(self) -> Range<u64> {
        // The geometry of all retained transfers was checked at issue.
        self.destination..self.destination + self.bytes
    }

    fn validate(self, resident: Resident) -> Result<usize> {
        let tag = validate_id(self.id)?;
        if self.epoch != resident.identity.epoch {
            return Err("instruction staging event names a stale epoch".into());
        }
        if self.bytes == 0
            || !self.bytes.is_multiple_of(4)
            || !self.destination.is_multiple_of(4)
            || self.destination < u64::from(resident.executable_words) * 4
            || self
                .destination
                .checked_add(self.bytes)
                .is_none_or(|end| end > CODE_WORDS as u64 * 4)
        {
            return Err("instruction staging extent must fit the inactive suffix".into());
        }
        let reference = MachineProfile::reference();
        let capacity = match self.global_source >> 60 {
            0 => reference.dram_bytes(),
            1 => reference.shared_bytes(),
            _ => return Err("instruction staging source must be DRAM or shared scratchpad".into()),
        };
        let base = self.global_source & ((1u64 << 60) - 1);
        if base
            .checked_add(self.bytes)
            .is_none_or(|end| end > capacity)
        {
            return Err("instruction staging source extent exceeds its region".into());
        }
        Ok(tag)
    }
}

impl Staging {
    fn pending(&self, transfer: StageTransfer) -> Result<(usize, usize)> {
        let tag = validate_id(transfer.id)?;
        match &self.pending[tag] {
            Some((expected, bytes)) if *expected == transfer => Ok((tag, bytes.len())),
            _ => Err(
                "staging observation does not match its allocated epoch, generation and geometry"
                    .into(),
            ),
        }
    }

    fn receipt(&self, id: StageId) -> Result<&(StageTransfer, Arc<[u8]>)> {
        self.consumed[validate_id(id)?]
            .as_ref()
            .filter(|(transfer, _)| transfer.id == id)
            .ok_or_else(|| "no current successful and consumed instruction staging receipt".into())
    }

    fn observe(&mut self, resident: Resident, observation: StageObservation<'_>) -> Result<()> {
        let StageObservation {
            cycle,
            beat,
            published,
            issued,
        } = observation;
        if self.cycle.is_some_and(|previous| cycle <= previous) {
            return Err("instruction staging observations must have increasing cycles".into());
        }

        // Validate the entire edge before recording any part of it.
        let beat_tag = if let Some(beat) = &beat {
            let (tag, received) = self.pending(beat.transfer)?;
            if beat.bytes.is_empty()
                || beat.bytes.len() > 32
                || !beat.bytes.len().is_multiple_of(4)
                || beat.destination != beat.transfer.destination + received as u64
                || received as u64 + beat.bytes.len() as u64 > beat.transfer.bytes
            {
                return Err("staging beat is outside the ordered, aligned transfer extent".into());
            }
            Some(tag)
        } else {
            None
        };
        let publish_tag = if let Some(publication) = published {
            let (tag, received) = self.pending(publication)?;
            if beat_tag.is_some_and(|write| write != tag) {
                return Err("staging beat and publication refer to different waits".into());
            }
            let final_bytes = beat.as_ref().map_or(0, |b| b.bytes.len());
            if received as u64 + final_bytes as u64 != publication.bytes {
                return Err(
                    "staging wait publication is missing its complete private payload".into(),
                );
            }
            Some(tag)
        } else {
            None
        };
        let issue_tag = if let Some(issue) = issued {
            let tag = issue.validate(resident)?;
            if issue.id.generation <= self.generation[tag] {
                return Err("instruction staging allocation reuses a stale generation".into());
            }
            if self.pending.iter().enumerate().any(|(other_tag, pending)| {
                Some(other_tag) != publish_tag
                    && pending.as_ref().is_some_and(|(other, _)| {
                        other_tag == tag || overlaps(issue.range(), other.range())
                    })
            }) {
                return Err("instruction staging allocation overlaps a live tag or lease".into());
            }
            Some(tag)
        } else {
            None
        };

        if let (Some(tag), Some(beat)) = (beat_tag, beat) {
            let written = beat.destination..beat.destination + beat.bytes.len() as u64;
            for receipt in &mut self.consumed {
                if receipt
                    .as_ref()
                    .is_some_and(|(transfer, _)| overlaps(written.clone(), transfer.range()))
                {
                    *receipt = None;
                }
            }
            self.pending[tag]
                .as_mut()
                .unwrap()
                .1
                .extend_from_slice(beat.bytes);
        }
        if let Some(tag) = publish_tag {
            let (transfer, bytes) = self.pending[tag].take().unwrap();
            self.consumed[tag] = Some((transfer, bytes.into()));
        }
        if let (Some(tag), Some(issue)) = (issue_tag, issued) {
            self.consumed[tag] = None;
            self.generation[tag] = issue.id.generation;
            self.pending[tag] = Some((issue, Vec::new()));
        }
        self.cycle = Some(cycle);
        Ok(())
    }
}

/// Runs every activation through the exact-image installer before constructing a
/// hardware update. The installation backend is private to this adapter.
pub struct FetchedActivation<T: ActivationTransport> {
    installer: Installer<FetchedBackend<T>>,
}

impl<T: ActivationTransport> FetchedActivation<T> {
    pub fn new(transport: T) -> Result<Self> {
        let installer = Installer::new(FetchedBackend {
            transport,
            resident: None,
            staging: Staging::default(),
        })?;
        installer
            .backend()
            .check_resident(&installer.backend().transport.boundary())?;
        Ok(Self { installer })
    }

    pub fn activate(&mut self, approval: VerifiedDeployment) -> Result<InstalledDeployment> {
        self.installer.activate(approval)
    }

    pub fn activate_staged(
        &mut self,
        approval: VerifiedDeployment,
        receipt: StageTransfer,
    ) -> Result<InstalledDeployment> {
        let (transfer, _) = self.installer.backend().staging.receipt(receipt.id)?;
        if *transfer != receipt {
            return Err("instruction staging receipt has a stale epoch or changed geometry".into());
        }
        self.installer.activate_staged(approval, &[receipt.id])
    }

    pub fn current(&self) -> Option<&InstalledDeployment> {
        self.installer.current()
    }

    pub fn transport(&self) -> &T {
        &self.installer.backend().transport
    }

    /// Trusted driver access. The transport owns mutation and revision tracking.
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.installer.backend_mut().transport
    }

    pub fn staged_code(&self, receipt: StageId) -> Result<StagedCode> {
        self.installer.backend().staged_code(receipt)
    }

    /// Record sideband evidence. A malformed observation is a transport failure
    /// and must be resolved before further execution or installation.
    pub fn observe_staging(&mut self, observation: StageObservation<'_>) -> Result<()> {
        let backend = self.installer.backend_mut();
        let boundary = backend.transport.boundary();
        let resident = backend
            .check_resident(&boundary)?
            .ok_or("no current hardware installation")?;
        backend.staging.observe(resident, observation)
    }
}

struct FetchedBackend<T> {
    transport: T,
    resident: Option<Resident>,
    staging: Staging,
}

impl<T: ActivationTransport> FetchedBackend<T> {
    fn check_resident(&self, boundary: &FetchedBoundary) -> Result<Option<Resident>> {
        match self.resident {
            Some(resident)
                if boundary.installation.current == Some(resident.identity)
                    && boundary.installation.last_epoch == resident.identity.epoch
                    && boundary.entry_pc == resident.entry_pc
                    && boundary.executable_words == resident.executable_words =>
            {
                Ok(Some(resident))
            }
            None if boundary.installation.current.is_none()
                && boundary.entry_pc == 0
                && boundary.executable_words == 0 =>
            {
                Ok(None)
            }
            _ => Err("hardware executable prefix, entry or installed identity changed".into()),
        }
    }
}

impl<T: ActivationTransport> InstallationBackend for FetchedBackend<T> {
    fn installation_boundary(&self) -> InstallationBoundary {
        self.transport.boundary().installation
    }

    fn staged_code(&self, id: StageId) -> Result<StagedCode> {
        let resident = self
            .check_resident(&self.transport.boundary())?
            .ok_or("no current hardware installation")?;
        let (transfer, bytes) = self.staging.receipt(id)?;
        if transfer.epoch != resident.identity.epoch {
            return Err("instruction staging receipt is from a retired epoch".into());
        }
        Ok(StagedCode {
            id,
            epoch: transfer.epoch,
            destination: transfer.destination,
            global_source: transfer.global_source,
            bytes: bytes.clone(),
            tag: TagIdentity {
                bank: TagKind::Dma,
                index: id.tag,
                generation: id.generation,
            },
        })
    }

    fn commit_installation(
        &mut self,
        observed: &InstallationBoundary,
        update: InstallUpdate<'_>,
    ) -> Result<()> {
        let boundary = self.transport.boundary();
        if &boundary.installation != observed
            || observed.shared_work_pending
            || !observed.contexts.iter().all(|stop| stop.can_reboot())
        {
            return Err("hardware installation boundary changed or is not quiescent".into());
        }
        let previous = self.check_resident(&boundary)?;
        let InstallUpdate::Activate {
            deployment,
            consumed,
        } = update
        else {
            return Err("fetched staging adapter supports installation and append".into());
        };
        let next = deployment.identity();
        if observed.last_epoch.checked_add(1) != Some(next.epoch) {
            return Err("hardware installation requires the next unused epoch".into());
        }
        let [image] = deployment.approval().images() else {
            return Err("hardware installation requires one shared image".into());
        };
        if image.core().is_some() {
            return Err("hardware installation requires one shared image".into());
        }
        let projection;
        match consumed {
            [] => {
                projection = ScalarFetchImage::from_verified_for(
                    deployment.approval(),
                    FetchProfile::InstructionStaging,
                )?;
                self.transport.boot(&boundary, next, &projection)?;
            }
            [id] => {
                let previous =
                    previous.ok_or("staged activation requires an installed executable prefix")?;
                if !boundary.local_reset_ready || self.staging.pending.iter().any(Option::is_some) {
                    return Err(
                        "staged activation requires reset local memory and closed staging leases"
                            .into(),
                    );
                }
                let (transfer, bytes) = self.staging.receipt(*id)?;
                if transfer.epoch != previous.identity.epoch
                    || transfer.destination != u64::from(previous.executable_words) * 4
                {
                    return Err(
                        "staging receipt must start exactly after the installed prefix".into(),
                    );
                }
                projection = ScalarFetchImage::from_staged_suffix(
                    deployment.approval(),
                    previous.executable_words as usize,
                    previous.entry_pc as usize,
                )?;
                let actual = self.transport.read_staged(&boundary, *transfer)?;
                if actual.as_slice() != bytes.as_ref() {
                    return Err(
                        "inactive instruction SRAM differs from the consumed verified bytes".into(),
                    );
                }
                let append = StagedAppend {
                    expected: boundary,
                    next,
                    transfer: *transfer,
                    entry_pc: projection.entry() as u32,
                    executable_words: projection.words().len() as u32,
                    bytes: bytes.clone(),
                    return_bitmap: projection.return_permissions().to_vec(),
                };
                self.transport.append(&append)?;
            }
            _ => return Err("hardware activation requires one consumed staging receipt".into()),
        }
        self.resident = Some(Resident {
            identity: next,
            entry_pc: projection.entry() as u32,
            executable_words: projection.words().len() as u32,
        });
        self.staging = Staging::default();
        Ok(())
    }
}
