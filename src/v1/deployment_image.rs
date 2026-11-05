//! Immutable, structurally inspected multi-image deployment. No execution authority.
use super::{
    deployment::Deployment,
    image::InspectedImage,
    metadata::{digest, parse_canonical, sha256},
    profile::MachineProfile,
};
use crate::Result;
use std::collections::BTreeSet;
#[derive(Clone, Debug)]
pub struct InspectedDeployment {
    members: Vec<(u8, InspectedImage)>,
    deployment: Deployment,
    profile: [u8; 32],
    digest: [u8; 32],
    proofs: [u8; 32],
}
impl InspectedDeployment {
    pub fn from_files(files: Vec<(u8, Vec<u8>)>, profile: &MachineProfile) -> Result<Self> {
        if files.is_empty() || files.len() > profile.cores() as usize {
            return Err("deployment image count outside profile".into());
        }
        let mut members = Vec::with_capacity(files.len());
        for (core, file) in files {
            if core >= profile.cores() {
                return Err("image core outside profile".into());
            }
            members.push((core, InspectedImage::parse_for_core(&file, profile, core)?));
        }
        Self::from_images(members, profile)
    }
    pub fn from_images(
        members: Vec<(u8, InspectedImage)>,
        profile: &MachineProfile,
    ) -> Result<Self> {
        if members.is_empty() || members.len() > profile.cores() as usize {
            return Err("deployment image count outside profile".into());
        }
        let deployment = members[0].1.deployment().clone();
        let enabled: BTreeSet<_> = deployment
            .entries()
            .iter()
            .map(|e| e.context.core)
            .collect();
        let mut assigned = BTreeSet::new();
        let mut last = None;
        let mut binding = b"STRATA64-JOINT-DEPLOYMENT-1\0".to_vec();
        binding.extend(profile.hash());
        binding.extend(deployment.hash());
        let mut proofs = Vec::new();
        for (core, image) in &members {
            if *core >= profile.cores() || last.is_some_and(|c| c >= *core) {
                return Err("image assignments must be sorted unique profile cores".into());
            }
            last = Some(*core);
            assigned.insert(*core);
            if image.profile_digest() != profile.hash()
                || image.deployment().bytes() != deployment.bytes()
            {
                return Err("image profile/deployment contract mismatch".into());
            }
            let roots: Vec<_> = deployment
                .entries()
                .iter()
                .filter(|e| e.context.core == *core)
                .collect();
            if roots.is_empty()
                || !roots.iter().any(|e| e.pc == image.entry())
                || roots
                    .iter()
                    .any(|e| !image.structure().bundles().contains_key(&e.pc))
            {
                return Err("assigned image lacks enabled entry or ELF bootstrap coverage".into());
            }
            binding.push(*core);
            binding.extend(image.digest());
            proofs.push(*core);
            proofs.extend(image.proof_inputs().hash());
        }
        if assigned != enabled {
            return Err(
                "every enabled core needs exactly one image; disabled cores cannot be assigned"
                    .into(),
            );
        }
        Ok(Self {
            members,
            deployment,
            profile: profile.hash(),
            digest: sha256(&binding),
            proofs: sha256(&proofs),
        })
    }
    /// Paths locate bounded bytes only. Digests and assignments establish identity.
    pub fn parse(
        manifest: &[u8],
        profile: &MachineProfile,
        mut resolve: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<Self> {
        if manifest.len() > 1024 * 1024 {
            return Err("deployment manifest size limit".into());
        }
        let j = parse_canonical(manifest)?;
        j.exact_keys(&["version", "profile_digest", "deployment", "images"])?;
        if j.get("version")?.number()? != 1
            || digest(j.get("profile_digest")?.string()?)? != profile.hash()
        {
            return Err("unsupported deployment version/profile".into());
        }
        let declared = Deployment::parse(&j.get("deployment")?.canonical(), profile)?;
        let images = j.get("images")?.array()?;
        if images.is_empty() || images.len() > profile.cores() as usize {
            return Err("deployment image count outside profile".into());
        }
        let mut files = Vec::new();
        for item in images {
            item.exact_keys(&["core", "path", "sha256"])?;
            let core =
                u8::try_from(item.get("core")?.number()?).map_err(|_| "image core overflow")?;
            let file = resolve(item.get("path")?.string()?)?;
            if file.len() > 16 * 1024 * 1024
                || sha256(&file) != digest(item.get("sha256")?.string()?)?
            {
                return Err("deployment image size/digest mismatch".into());
            }
            files.push((core, file));
        }
        let inspected = Self::from_files(files, profile)?;
        if inspected.deployment.bytes() != declared.bytes() {
            return Err("manifest and embedded deployment differ".into());
        }
        Ok(inspected)
    }
    pub fn members(&self) -> &[(u8, InspectedImage)] {
        &self.members
    }
    pub fn image(&self, core: u8) -> Option<&InspectedImage> {
        self.members
            .iter()
            .find(|(c, _)| *c == core)
            .map(|(_, i)| i)
    }
    pub fn deployment(&self) -> &Deployment {
        &self.deployment
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn profile_digest(&self) -> [u8; 32] {
        self.profile
    }
    pub(crate) fn proof_digest(&self) -> [u8; 32] {
        self.proofs
    }
}
