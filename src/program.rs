//! Independently derived control targets. Persisted tables must match exactly.
use crate::{
    Result,
    isa::{self, Bundle},
    profile::Profile,
};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlFlowMetadata {
    pub call_targets: BTreeSet<usize>,
    pub continuations: BTreeSet<usize>,
}
impl ControlFlowMetadata {
    pub fn derive(bundles: &[Bundle]) -> Result<Self> {
        let starts: BTreeSet<_> = bundles.iter().map(|b| b.pc).collect();
        let mut out = Self::default();
        for b in bundles {
            for i in &b.insts {
                if i.op.format == "call" {
                    let target = isa::target(b, i)?;
                    if !starts.contains(&target) || !starts.contains(&b.end) {
                        return Err(format!(
                            "syllable {}: native call target/continuation is not a bundle start",
                            b.pc
                        ));
                    }
                    out.call_targets.insert(target);
                    out.continuations.insert(b.end);
                }
            }
        }
        if out.continuations.is_empty()
            && bundles
                .iter()
                .any(|b| b.insts.iter().any(|i| i.op.format == "ret"))
        {
            return Err("native return has no legal continuation".into());
        }
        Ok(out)
    }
    pub fn fingerprint(&self) -> u64 {
        [
            1u64,
            self.call_targets.len() as u64,
            self.continuations.len() as u64,
        ]
        .into_iter()
        .chain(
            self.call_targets
                .iter()
                .chain(self.continuations.iter())
                .map(|pc| *pc as u64),
        )
        .flat_map(|word| word.to_le_bytes())
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        })
    }
    pub fn bitmap(&self, code_words: usize) -> Vec<u32> {
        let mut out = vec![0; code_words.div_ceil(32)];
        for &pc in &self.continuations {
            if pc < code_words {
                out[pc / 32] |= 1 << (pc % 32);
            }
        }
        out
    }
}
#[derive(Clone, Debug)]
pub struct VerifiedProgram {
    words: Vec<u32>,
    profile: Profile,
    control: ControlFlowMetadata,
}
impl VerifiedProgram {
    pub fn new(words: &[u32], profile: Profile) -> Result<Self> {
        let bundles = profile.verify(words)?;
        Ok(Self {
            words: words.to_vec(),
            profile,
            control: ControlFlowMetadata::derive(&bundles)?,
        })
    }
    pub fn words(&self) -> &[u32] {
        &self.words
    }
    pub fn profile(&self) -> Profile {
        self.profile
    }
    pub fn control(&self) -> &ControlFlowMetadata {
        &self.control
    }
}
