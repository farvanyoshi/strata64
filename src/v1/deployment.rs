//! Bounded deployment/proof INPUT parsing. Parsing does not validate proof claims.
use super::{
    metadata::{Json, parse_canonical, sha256},
    profile::MachineProfile,
    structure::ProgramStructure,
};
use crate::Result;
use std::collections::BTreeSet;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContextId {
    pub core: u8,
    pub thread: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub context: ContextId,
    pub pc: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RangeKind {
    Stack,
    Arena,
    Globals,
    Cache,
    Trap,
    Owned,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnedRange {
    pub context: ContextId,
    pub base: u64,
    pub bytes: u64,
    pub kind: RangeKind,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deployment {
    mode: u8,
    waits: [u64; 4],
    entries: Vec<Entry>,
    ranges: Vec<OwnedRange>,
    bytes: Vec<u8>,
    hash: [u8; 32],
}
fn number(j: &Json, k: &str) -> Result<u64> {
    j.get(k)?.number()
}
fn context(j: &Json, p: &MachineProfile) -> Result<ContextId> {
    let c = number(j, "core")?;
    let t = number(j, "thread")?;
    if c >= p.cores as u64 || t >= p.contexts as u64 {
        return Err("deployment context outside profile".into());
    }
    Ok(ContextId {
        core: c as u8,
        thread: t as u8,
    })
}
fn pc(j: &Json, k: &str, p: &MachineProfile) -> Result<usize> {
    let n = number(j, k)?;
    if n >= p.code_bytes / 4 {
        return Err("metadata PC outside instruction store".into());
    }
    usize::try_from(n).map_err(|_| "PC exceeds host size".into())
}
impl Deployment {
    pub fn parse(bytes: &[u8], profile: &MachineProfile) -> Result<Self> {
        let j = parse_canonical(bytes)?;
        j.exact_keys(&["mode", "wait_budgets", "contexts", "ranges"])?;
        let mode = number(&j, "mode")?;
        if mode > 7 {
            return Err("reserved MODE bits".into());
        }
        let a = j.get("wait_budgets")?.array()?;
        if a.len() != 4 {
            return Err("exactly four wait budgets required".into());
        }
        let mut waits = [0; 4];
        for (v, a) in waits.iter_mut().zip(a) {
            *v = a.number()?;
            if *v == 0 {
                return Err("wait budget must be positive".into());
            }
        }
        let mut entries = vec![];
        let mut enabled = BTreeSet::new();
        let mut prior = None;
        for e in j.get("contexts")?.array()? {
            e.exact_keys(&["core", "thread", "entry"])?;
            let context = context(e, profile)?;
            if prior.is_some_and(|old| old >= context) {
                return Err("contexts must be sorted and unique".into());
            }
            prior = Some(context);
            enabled.insert(context);
            entries.push(Entry {
                context,
                pc: pc(e, "entry", profile)?,
            });
        }
        if entries.is_empty() {
            return Err("deployment has no enabled context".into());
        }
        let trap_floor = profile.local_bytes - profile.contexts as u64 * profile.trap_stack_bytes;
        let mut ranges: Vec<OwnedRange> = vec![];
        let mut prior = None;
        let mut stacks = BTreeSet::new();
        let mut traps = BTreeSet::new();
        for r in j.get("ranges")?.array()? {
            r.exact_keys(&["core", "thread", "base", "bytes", "kind"])?;
            let context = context(r, profile)?;
            if !enabled.contains(&context) {
                return Err("range belongs to disabled context".into());
            }
            let kind = match r.get("kind")?.string()? {
                "stack" => RangeKind::Stack,
                "arena" => RangeKind::Arena,
                "globals" => RangeKind::Globals,
                "cache" => RangeKind::Cache,
                "trap" => RangeKind::Trap,
                "owned" => RangeKind::Owned,
                _ => return Err("unknown deployment range kind".into()),
            };
            let base = number(r, "base")?;
            let bytes = number(r, "bytes")?;
            let end = base.checked_add(bytes).ok_or("deployment range overflow")?;
            if end > profile.local_bytes {
                return Err("deployment range exceeds local store".into());
            }
            let key = (context, kind, base);
            if prior.is_some_and(|k| k >= key) {
                return Err("deployment ranges must be sorted and unique".into());
            }
            prior = Some(key);
            if kind == RangeKind::Trap {
                let floor =
                    profile.local_bytes - (context.thread as u64 + 1) * profile.trap_stack_bytes;
                if base != floor || bytes != profile.trap_stack_bytes || !traps.insert(context) {
                    return Err("invalid per-context trap range".into());
                }
            } else if end > trap_floor {
                return Err("user range overlaps reserved trap stacks".into());
            }
            if kind == RangeKind::Stack
                && (bytes == 0
                    || !base.is_multiple_of(32)
                    || !bytes.is_multiple_of(32)
                    || !stacks.insert(context))
            {
                return Err("invalid per-context stack range".into());
            }
            if kind == RangeKind::Cache
                && (bytes != 0 && (!base.is_multiple_of(64) || !bytes.is_multiple_of(64)))
            {
                return Err("unaligned cache range".into());
            }
            if ranges.iter().any(|old| {
                old.context.core == context.core
                    && old.bytes != 0
                    && bytes != 0
                    && old.base < end
                    && base < old.base + old.bytes
            }) {
                return Err("overlapping local ownership ranges".into());
            }
            ranges.push(OwnedRange {
                context,
                base,
                bytes,
                kind,
            });
        }
        if stacks != enabled || traps != enabled {
            return Err("each enabled context needs a stack and trap range".into());
        }
        Ok(Self {
            mode: mode as u8,
            waits,
            entries,
            ranges,
            bytes: bytes.to_vec(),
            hash: sha256(bytes),
        })
    }
    pub fn mode(&self) -> u8 {
        self.mode
    }
    pub fn waits(&self) -> [u64; 4] {
        self.waits
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }
    pub fn ranges(&self) -> &[OwnedRange] {
        &self.ranges
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn hash(&self) -> [u8; 32] {
        self.hash
    }
    pub fn validate_entries(&self, p: &ProgramStructure) -> Result<()> {
        if self
            .entries
            .iter()
            .any(|e| !p.bundles().contains_key(&e.pc))
        {
            Err("deployment entry is not a bundle start".into())
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProofInput {
    Range {
        pc: usize,
        register: u8,
        min: u64,
        max: u64,
        stride: u64,
    },
    Disjoint {
        pc: usize,
        left_slot: u8,
        right_slot: u8,
    },
    LoopBound {
        header: usize,
        latch: usize,
        max_backedges: u64,
    },
    Speculation {
        load_pc: usize,
        check_pc: usize,
        bounds_pc: usize,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProofInputs {
    inputs: Vec<ProofInput>,
    bytes: Vec<u8>,
    hash: [u8; 32],
}
impl ProofInputs {
    pub fn parse(bytes: &[u8], profile: &MachineProfile) -> Result<Self> {
        let j = parse_canonical(bytes)?;
        let mut inputs = vec![];
        let mut seen = BTreeSet::new();
        for r in j.array()? {
            if !seen.insert(r.canonical()) {
                return Err("duplicate proof input".into());
            }
            let input = match r.get("kind")?.string()? {
                "range" => {
                    r.exact_keys(&["kind", "pc", "register", "min", "max", "stride"])?;
                    let register = number(r, "register")?;
                    let min = number(r, "min")?;
                    let max = number(r, "max")?;
                    let stride = number(r, "stride")?;
                    if register > 63 || min > max || stride == 0 {
                        return Err("invalid range proof input".into());
                    }
                    ProofInput::Range {
                        pc: pc(r, "pc", profile)?,
                        register: register as u8,
                        min,
                        max,
                        stride,
                    }
                }
                "disjoint" => {
                    r.exact_keys(&["kind", "pc", "left_slot", "right_slot"])?;
                    let a = number(r, "left_slot")?;
                    let b = number(r, "right_slot")?;
                    if a >= 8 || b >= 8 || a == b {
                        return Err("invalid disjoint proof slot".into());
                    }
                    ProofInput::Disjoint {
                        pc: pc(r, "pc", profile)?,
                        left_slot: a as u8,
                        right_slot: b as u8,
                    }
                }
                "loop_bound" => {
                    r.exact_keys(&["kind", "header", "latch", "max_backedges"])?;
                    ProofInput::LoopBound {
                        header: pc(r, "header", profile)?,
                        latch: pc(r, "latch", profile)?,
                        max_backedges: number(r, "max_backedges")?,
                    }
                }
                "speculation" => {
                    r.exact_keys(&["kind", "load_pc", "check_pc", "bounds_pc"])?;
                    ProofInput::Speculation {
                        load_pc: pc(r, "load_pc", profile)?,
                        check_pc: pc(r, "check_pc", profile)?,
                        bounds_pc: pc(r, "bounds_pc", profile)?,
                    }
                }
                _ => return Err("unknown proof kind".into()),
            };
            inputs.push(input);
        }
        Ok(Self {
            inputs,
            bytes: bytes.to_vec(),
            hash: sha256(bytes),
        })
    }
    pub fn inputs(&self) -> &[ProofInput] {
        &self.inputs
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn hash(&self) -> [u8; 32] {
        self.hash
    }
    /// Checks reference locations only; it NEVER establishes the asserted facts.
    pub fn validate_locations(&self, p: &ProgramStructure) -> Result<()> {
        for i in &self.inputs {
            let locations = match i {
                ProofInput::Range { pc, .. } | ProofInput::Disjoint { pc, .. } => vec![*pc],
                ProofInput::LoopBound { header, latch, .. } => vec![*header, *latch],
                ProofInput::Speculation {
                    load_pc,
                    check_pc,
                    bounds_pc,
                } => vec![*load_pc, *check_pc, *bounds_pc],
            };
            if locations.iter().any(|pc| !p.bundles().contains_key(pc)) {
                return Err("proof location is not a bundle start".into());
            }
            if let ProofInput::Disjoint {
                pc,
                left_slot,
                right_slot,
            } = i
            {
                let count = p.bundles()[pc].instructions.len();
                if *left_slot as usize >= count || *right_slot as usize >= count {
                    return Err("proof refers to absent operation".into());
                }
            }
        }
        Ok(())
    }
}
