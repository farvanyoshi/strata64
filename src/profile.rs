//! Built-in feature profiles. Selected target and descriptor fingerprint are
//! persisted in ELF; a loader revalidates the exact bytes for that target.
use crate::{Result, isa::Bundle, verify};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Reference,
    IntegerIssue,
    ScalarCore,
    ScalarCoreTest,
}
impl Profile {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "reference-scalar" => Ok(Self::Reference),
            "rtl-i1" => Ok(Self::IntegerIssue),
            "rtl-scalar-core" => Ok(Self::ScalarCore),
            "rtl-scalar-core-test" => Ok(Self::ScalarCoreTest),
            _ => Err(format!("unknown machine profile {name}")),
        }
    }
    pub fn from_id(id: u64) -> Result<Self> {
        match id {
            0 => Ok(Self::Reference),
            1 => Ok(Self::IntegerIssue),
            2 => Ok(Self::ScalarCore),
            3 => Ok(Self::ScalarCoreTest),
            _ => Err("unknown ELF machine profile".into()),
        }
    }
    pub fn id(self) -> u64 {
        match self {
            Self::Reference => 0,
            Self::IntegerIssue => 1,
            Self::ScalarCore => 2,
            Self::ScalarCoreTest => 3,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Reference => "reference-scalar",
            Self::IntegerIssue => "rtl-i1",
            Self::ScalarCore => "rtl-scalar-core",
            Self::ScalarCoreTest => "rtl-scalar-core-test",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Reference => include_str!("../profiles/reference-scalar.json"),
            Self::IntegerIssue => include_str!("../profiles/rtl-i1.json"),
            Self::ScalarCore => include_str!("../profiles/rtl-scalar-core.json"),
            Self::ScalarCoreTest => include_str!("../profiles/rtl-scalar-core-test.json"),
        }
    }
    // The descriptors are bundled, validated JSON, never arbitrary user input.
    fn capacity(self, key: &str, default: usize) -> usize {
        let token = format!("\"{key}\"");
        self.description()
            .split_once(&token)
            .map(|(_, rest)| {
                rest.split_once(':')
                    .unwrap()
                    .1
                    .trim_start()
                    .split(|c: char| !c.is_ascii_digit())
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .unwrap_or(default)
    }
    pub fn local_bytes(self) -> usize {
        self.capacity("local_store_bytes", 0)
    }
    pub fn code_bytes(self) -> usize {
        self.capacity("instruction_store_bytes", 131072)
    }
    pub fn instructions(self) -> Option<Vec<&'static str>> {
        if self == Self::Reference {
            return None;
        }
        // Descriptors are embedded, not arbitrary user JSON. Validation tests
        // check names, allocation, duplicates and strict target rejection.
        let names = self
            .description()
            .split_once("\"instructions\"")
            .unwrap()
            .1
            .split_once('[')
            .unwrap()
            .1
            .split(']')
            .next()
            .unwrap();
        Some(
            names
                .split(',')
                .map(|name| name.trim().trim_matches('"'))
                .collect(),
        )
    }
    pub fn fingerprint(self) -> u64 {
        self.description()
            .bytes()
            .fold(crate::isa::fingerprint(), |h, b| {
                (h ^ b as u64).wrapping_mul(0x100000001b3)
            })
    }
    pub(crate) fn structure(self, words: &[u32]) -> Result<Vec<Bundle>> {
        if words.len() > self.code_bytes() / 4 {
            return Err(format!("code exceeds {} instruction capacity", self.name()));
        }
        let bundles = verify::structure(words)?;
        if let Some(allowed) = self.instructions() {
            for bundle in &bundles {
                for inst in &bundle.insts {
                    if !allowed.contains(&inst.op.name) {
                        return Err(format!(
                            "syllable {}: {} is unsupported by {}",
                            bundle.pc,
                            inst.op.name,
                            self.name()
                        ));
                    }
                }
            }
        }
        Ok(bundles)
    }
    pub fn verify(self, words: &[u32]) -> Result<Vec<Bundle>> {
        self.structure(words)?;
        verify::verify(words)
    }
}
