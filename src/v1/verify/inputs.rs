//! Exact immutable inputs for one analysis. Inspection remains non-authoritative.
use super::{VerificationResult as Result, model::error};
use crate::v1::deployment::ContextId;
use crate::v1::{
    catalog,
    deployment::{Deployment, ProofInputs},
    image::InspectedImage,
    metadata::sha256,
    profile::MachineProfile,
    structure::ProgramStructure,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AnalysisIdentity {
    image: [u8; 32],
    catalog: [u8; 32],
    profile: [u8; 32],
    abi: [u8; 32],
    deployment: [u8; 32],
    proofs: [u8; 32],
    environment: [u8; 32],
}
#[derive(Clone, Copy)]
pub struct AnalysisInputs<'a> {
    image: &'a InspectedImage,
    profile: &'a MachineProfile,
    identity: AnalysisIdentity,
    proposals: &'a [ControlProposal],
}
impl<'a> AnalysisInputs<'a> {
    pub fn new(image: &'a InspectedImage, profile: &'a MachineProfile) -> Result<Self> {
        if image.profile_digest() != profile.hash() {
            return Err(error(
                "profile identity",
                "image and profile differ",
                "re-inspect with the exact profile",
            ));
        }
        let identity = AnalysisIdentity {
            image: image.digest(),
            catalog: catalog::CATALOG_SHA256,
            profile: profile.hash(),
            abi: sha256(b"strata64-baremetal-v1"),
            deployment: image.deployment().hash(),
            proofs: image.proof_inputs().hash(),
            environment: sha256(b"strata-state-environment-9"),
        };
        Ok(Self {
            image,
            profile,
            identity,
            proposals: &[],
        })
    }
    pub fn identity(&self) -> AnalysisIdentity {
        self.identity
    }
    /// Deterministic content identity excluding untrusted resume-digest claims.
    /// This cannot be substituted for exact image binding or checked evidence.
    pub fn execution_content_identity(&self) -> super::binding::ExecutionContentIdentity {
        super::binding::derive(self, self.identity.environment)
    }
    pub fn image(&self) -> &'a InspectedImage {
        self.image
    }
    pub fn profile(&self) -> &'a MachineProfile {
        self.profile
    }
    pub fn deployment(&self) -> &'a Deployment {
        self.image.deployment()
    }
    pub fn proofs(&self) -> &'a ProofInputs {
        self.image.proof_inputs()
    }
    pub fn program(&self) -> &'a ProgramStructure {
        self.image.structure()
    }
}

/// Candidate proof sites. The complete checked graph must establish producer,
/// release and acquire conditions; these declarations grant no permissions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlIntent {
    ForgetOwnership {
        base: u64,
    },
    BeginOwnership {
        base: u64,
        target: ContextId,
        dma: bool,
        tag: u8,
    },
    PublishOwnership {
        base: u64,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlProposal {
    pub context: ContextId,
    pub at_pc: usize,
    pub intent: ControlIntent,
}
impl<'a> AnalysisInputs<'a> {
    pub fn with_control_proposals(mut self, proposals: &'a [ControlProposal]) -> Result<Self> {
        let mut bytes = b"strata-state-environment-9".to_vec();
        for p in proposals {
            if !self
                .deployment()
                .entries()
                .iter()
                .any(|e| e.context == p.context)
                || !self.program().bundles().contains_key(&p.at_pc)
            {
                return Err(error(
                    "control proposal",
                    "context or issue PC is not declared",
                    "reference enabled contexts and decoded bundle starts",
                ));
            }
            let base = match p.intent {
                ControlIntent::ForgetOwnership { base }
                | ControlIntent::BeginOwnership { base, .. }
                | ControlIntent::PublishOwnership { base } => base,
            };
            if !self.deployment().ranges().iter().any(|r| {
                r.context.core == p.context.core
                    && r.base == base
                    && r.kind == crate::v1::deployment::RangeKind::Owned
            }) {
                return Err(error(
                    "control proposal",
                    "object is not a declared transferable owned range",
                    "never transfer stack,trap or cache reservations",
                ));
            }
            bytes.extend([p.context.core, p.context.thread]);
            bytes.extend((p.at_pc as u64).to_le_bytes());
            bytes.extend(base.to_le_bytes());
            match p.intent {
                ControlIntent::ForgetOwnership { .. } => bytes.push(0),
                ControlIntent::PublishOwnership { .. } => bytes.push(1),
                ControlIntent::BeginOwnership {
                    target, dma, tag, ..
                } => {
                    if !self
                        .deployment()
                        .entries()
                        .iter()
                        .any(|e| e.context == target)
                        || tag >= if dma { 8 } else { 16 }
                    {
                        return Err(error(
                            "control proposal",
                            "target or tag is invalid",
                            "use an enabled destination and architectural tag",
                        ));
                    }
                    bytes.extend([2, target.core, target.thread, dma as u8, tag]);
                }
            }
        }
        self.identity.environment = sha256(&bytes);
        self.proposals = proposals;
        Ok(self)
    }
    pub(crate) fn proposals(&self) -> &'a [ControlProposal] {
        self.proposals
    }
}
