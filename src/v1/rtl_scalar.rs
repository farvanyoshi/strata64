//! Trusted-host projection for the single-context V1 fetched scalar core.
use super::{
    Opcode,
    deployment::{ContextId, Entry},
    profile::MachineProfile,
    verify::VerifiedDeployment,
};
use crate::Result;

pub const PROFILE_NAME: &str = "rtl-v1-scalar-fetch";
pub const CODE_WORDS: usize = 32768;
pub const LOCAL_BYTES: u64 = 524288;

/// A complete code image and return-permission map for the validated subset.
/// Code words retain their native V1 encodings and syllable addresses.
pub struct ScalarFetchImage {
    words: Vec<u32>,
    return_permissions: Vec<u32>,
    image_identity: [u8; 32],
}

impl ScalarFetchImage {
    pub fn from_verified(approval: &VerifiedDeployment) -> Result<Self> {
        use Opcode::*;

        let [entry] = approval.images() else {
            return Err("V1 scalar RTL requires exactly one shared image".into());
        };
        let image = entry.image();
        if approval.profile().hash() != MachineProfile::reference().hash()
            || image.deployment().mode() != 0
            || image.deployment().entries()
                != [Entry {
                    context: ContextId { core: 0, thread: 0 },
                    pc: 0,
                }]
            || image.entry() != 0
            || !image.handlers().is_empty()
            || !image.overlays().is_empty()
        {
            return Err(
                "V1 scalar RTL requires reference timing and one reset context at PC 0".into(),
            );
        }
        let [code] = image.regions() else {
            return Err(
                "V1 scalar RTL requires a single code region and boot-initialized data".into(),
            );
        };
        if !code.executable
            || code.supervisor
            || code.base != 0
            || code.bytes.len() / 4 > CODE_WORDS
        {
            return Err("V1 scalar RTL code region does not fit".into());
        }
        for bundle in image.structure().bundles().values() {
            let mut slots = [0; 5];
            for inst in &bundle.instructions {
                slots[inst.opcode.spec().class as usize] += 1;
                let supported = match inst.opcode {
                    LdLsd | LdLsw | LdLswU | LdLsbU | StLsd | StLsw | StLsb => {
                        inst.extensions.is_empty() && inst.rb == 0
                    }
                    CmpEq | CmpLt | CmpLtu => {
                        (2..=14).contains(&inst.rd)
                            && inst.rd.is_multiple_of(2)
                            && inst.extensions.is_empty()
                    }
                    Add | Sub | And | Or | Xor | Shl | Shr | Sra | Addi | Mov | Movi | Mul
                    | Mulhu | Mulhs | Popc | Clz | Ctz | Bswap | Bget | Bset | LcGet | LcSet
                    | Br | NopN | Halt | BrCall | BrRet | Bprep | BrReg | BrCloop => true,
                    _ => false,
                };
                if !supported {
                    return Err(format!(
                        "{PROFILE_NAME} cannot issue {} at syllable {}",
                        inst.opcode.spec().name,
                        inst.syllable
                    ));
                }
            }
            if slots
                .iter()
                .zip([2, 2, 0, 0, 1])
                .any(|(&actual, cap)| actual > cap)
            {
                return Err(format!("{PROFILE_NAME} slot capacity at PC {}", bundle.pc));
            }
        }

        let words = code
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        Ok(Self {
            words,
            return_permissions: image.structure().control().return_bitmap(CODE_WORDS)?,
            image_identity: image.digest(),
        })
    }

    pub fn words(&self) -> &[u32] {
        &self.words
    }
    pub fn return_permissions(&self) -> &[u32] {
        &self.return_permissions
    }
    pub fn image_identity(&self) -> [u8; 32] {
        self.image_identity
    }
}
