//! Noncircular execution-content binding. This is an identity, not approval or
//! an implemented resume contract. Exact image identity remains separately bound.
use super::inputs::AnalysisInputs;
use crate::v1::{catalog, metadata::sha256};
const VERSION: u32 = 2;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExecutionContentIdentity {
    digest: [u8; 32],
}
impl ExecutionContentIdentity {
    pub fn format_version(&self) -> u32 {
        VERSION
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
}
pub(super) fn derive(
    inputs: &AnalysisInputs<'_>,
    environment: [u8; 32],
) -> ExecutionContentIdentity {
    let members = inputs.members();
    if members[0].0.is_none() {
        return derive_image(inputs, environment);
    }
    let mut bytes = b"STRATA64-JOINT-CONTENT-2\0".to_vec();
    bytes.extend((members.len() as u64).to_le_bytes());
    for (core, _) in members {
        let core = core.unwrap();
        bytes.push(core);
        let selected = inputs.for_core(core).expect("validated assigned core");
        bytes.extend(derive_image(&selected, environment).digest());
    }
    ExecutionContentIdentity {
        digest: sha256(&bytes),
    }
}
fn derive_image(inputs: &AnalysisInputs<'_>, environment: [u8; 32]) -> ExecutionContentIdentity {
    let image = inputs.image();
    let mut bytes = b"STRATA64-EXECUTION-CONTENT\0".to_vec();
    bytes.extend(VERSION.to_le_bytes());
    bytes.extend(catalog::CATALOG_SHA256);
    bytes.extend(inputs.profile().hash());
    bytes.extend(sha256(b"strata64-baremetal-v1"));
    bytes.extend(inputs.deployment().hash());
    bytes.extend(inputs.proofs().hash());
    bytes.extend(environment);
    bytes.extend((image.entry() as u64).to_le_bytes());
    bytes.extend((image.regions().len() as u64).to_le_bytes());
    for region in image.regions() {
        bytes.extend(region.id.to_le_bytes());
        bytes.extend([
            region.executable as u8,
            region.supervisor as u8,
            region.writable as u8,
        ]);
        bytes.extend(region.base.to_le_bytes());
        bytes.extend((region.bytes.len() as u64).to_le_bytes());
        bytes.extend(sha256(&region.bytes));
    }
    let control = image.structure().control();
    for set in [
        &control.calls,
        &control.returns,
        &control.preparations,
        &control.indirect,
    ] {
        bytes.extend((set.len() as u64).to_le_bytes());
        for pc in set {
            bytes.extend((*pc as u64).to_le_bytes());
        }
    }
    bytes.extend((image.handlers().len() as u64).to_le_bytes());
    for handler in image.handlers() {
        bytes.extend((handler.pc as u64).to_le_bytes());
        // Exclude only the claimed resume digest, never the entry PC.
    }
    bytes.extend((image.overlays().len() as u64).to_le_bytes());
    for overlay in image.overlays() {
        bytes.extend(overlay.region_id.to_le_bytes());
        bytes.extend(overlay.global_source.to_le_bytes());
        bytes.extend(overlay.byte_count.to_le_bytes());
        bytes.extend(overlay.digest);
        bytes.extend((overlay.entry_targets.len() as u64).to_le_bytes());
        for pc in &overlay.entry_targets {
            bytes.extend((*pc as u64).to_le_bytes());
        }
    }
    ExecutionContentIdentity {
        digest: sha256(&bytes),
    }
}
