//! Binary-derived V1 control flow. This is structural analysis, NOT timing approval.
use super::{
    Access, Bank, Bundle, Format, Opcode, decode::decode_with_limits, effects::ResourceEffect,
    profile::MachineProfile,
};
use crate::Result;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlFlowMetadata {
    pub calls: BTreeSet<usize>,
    pub returns: BTreeSet<usize>,
    pub preparations: BTreeSet<usize>,
    pub indirect: BTreeSet<usize>,
}
impl ControlFlowMetadata {
    pub fn return_bitmap(&self, words: usize) -> Result<Vec<u32>> {
        let count = words.div_ceil(32);
        if count > 4 * 1024 * 1024 {
            return Err("complete return bitmap exceeds 16 MiB host budget".into());
        }
        let mut out = vec![0; count];
        for pc in &self.returns {
            if *pc >= words {
                return Err("return exceeds code capacity".into());
            }
            out[pc / 32] |= 1 << (pc % 32);
        }
        Ok(out)
    }
    pub fn validate_persisted(&self, other: &Self) -> Result<()> {
        if self != other {
            Err("persisted control sets differ from decoded-byte derivation".into())
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Debug)]
pub struct ProgramStructure {
    pub(crate) bundles: BTreeMap<usize, Bundle>,
    pub(crate) control: ControlFlowMetadata,
    pub(crate) edges: BTreeMap<usize, BTreeSet<usize>>,
    pub(crate) roots: BTreeSet<usize>,
}
impl ProgramStructure {
    pub fn bundles(&self) -> &BTreeMap<usize, Bundle> {
        &self.bundles
    }
    pub fn control(&self) -> &ControlFlowMetadata {
        &self.control
    }
    pub fn successors(&self, pc: usize) -> Option<&BTreeSet<usize>> {
        self.edges.get(&pc)
    }
    pub fn roots(&self) -> &BTreeSet<usize> {
        &self.roots
    }
    /// All entry roots, including handlers, must come from validated installation metadata.
    /// This result deliberately does not implement a runnable/VerifiedProgram interface.
    pub fn analyze(
        regions: &[(usize, Vec<u32>)],
        roots: &[usize],
        profile: &MachineProfile,
    ) -> Result<Self> {
        let mut bundles = BTreeMap::new();
        let mut occupied = BTreeSet::new();
        for (base, words) in regions {
            let end = base.checked_add(words.len()).ok_or("code range overflow")?;
            if words.is_empty() || end as u64 > profile.code_bytes / 4 {
                return Err("empty/out-of-range code region".into());
            }
            for pc in *base..end {
                if !occupied.insert(pc) {
                    return Err("overlapping code regions".into());
                }
            }
            for mut bundle in decode_with_limits(words, profile.bundle_limits())? {
                bundle.pc += base;
                bundle.end += base;
                for inst in &mut bundle.instructions {
                    inst.syllable += base;
                    if !profile.supports(inst.opcode.spec().feature) {
                        return Err(format!(
                            "syllable {}: unsupported V1 feature",
                            inst.syllable
                        ));
                    }
                }
                bundle_rules(&bundle)?;
                bundles.insert(bundle.pc, bundle);
            }
        }
        if roots.is_empty() {
            return Err("no V1 entry roots".into());
        }
        let roots: BTreeSet<_> = roots.iter().copied().collect();
        if roots.iter().any(|r| !bundles.contains_key(r)) {
            return Err("entry root is not a bundle start".into());
        }
        let mut control = ControlFlowMetadata::default();
        for bundle in bundles.values() {
            for i in &bundle.instructions {
                if matches!(
                    i.opcode.spec().format,
                    Format::Branch
                        | Format::Call
                        | Format::Check
                        | Format::Prep
                        | Format::Loopbranch
                ) {
                    let target = i.target(bundle.end)?;
                    if !bundles.contains_key(&target) {
                        return Err(format!(
                            "syllable {}: target is not an executable bundle start",
                            i.syllable
                        ));
                    }
                    if i.opcode.spec().format == Format::Loopbranch && target > bundle.pc {
                        return Err("loop target must be backward or self".into());
                    }
                    if i.opcode == Opcode::Bprep {
                        control.preparations.insert(target);
                    }
                    if i.opcode == Opcode::BrCall {
                        if !bundles.contains_key(&bundle.end) {
                            return Err("native continuation is not a bundle start".into());
                        }
                        control.calls.insert(target);
                        control.returns.insert(bundle.end);
                    }
                }
            }
        }
        if control.returns.is_empty()
            && bundles
                .values()
                .any(|b| b.instructions.iter().any(|i| i.opcode == Opcode::BrRet))
        {
            return Err("return has no legal native continuation".into());
        }
        type State = [Option<BTreeSet<usize>>; 8];
        let initial: State = std::array::from_fn(|_| None);
        let mut incoming: BTreeMap<usize, State> =
            roots.iter().map(|pc| (*pc, initial.clone())).collect();
        let mut queue: VecDeque<_> = roots.iter().copied().collect();
        let mut edges = BTreeMap::new();
        let mut visits = 0;
        while let Some(pc) = queue.pop_front() {
            visits += 1;
            if visits > 1_000_000 {
                return Err("control provenance analysis limit exceeded".into());
            }
            let before = incoming[&pc].clone();
            let mut after = before.clone();
            let bundle = &bundles[&pc];
            let last = bundle.instructions.last().unwrap();
            let mut next = BTreeSet::new();
            match last.opcode {
                Opcode::Br
                | Opcode::BrCall
                | Opcode::ChkS
                | Opcode::ChkA
                | Opcode::BrCloop
                | Opcode::BrCtop => {
                    next.insert(last.target(bundle.end)?);
                }
                Opcode::BrReg => {
                    if let Some(targets) = &before[last.rd as usize] {
                        next.extend(targets);
                    } else {
                        return Err(format!(
                            "syllable {}: unproved preparation provenance on an incoming path",
                            last.syllable
                        ));
                    }
                }
                Opcode::BrRet => next.extend(&control.returns),
                _ => {}
            }
            let falls = match last.opcode {
                Opcode::BrCall | Opcode::BrRet | Opcode::Halt | Opcode::Trap | Opcode::Eret => {
                    false
                }
                Opcode::Br | Opcode::BrReg => last.guard != 0,
                _ => true,
            };
            if falls {
                if !bundles.contains_key(&bundle.end) {
                    return Err(format!("bundle {pc}: fallthrough leaves executable code"));
                }
                next.insert(bundle.end);
            }
            for i in &bundle.instructions {
                for e in i.resources() {
                    match e {
                        ResourceEffect::Prepare(k) => {
                            after[k as usize] = Some(BTreeSet::from([i.target(bundle.end)?]));
                        }
                        ResourceEffect::InvalidatePreparation(k) => after[k as usize] = None,
                        _ => {}
                    }
                }
            }
            edges.entry(pc).or_insert_with(BTreeSet::new).extend(&next);
            if last.opcode == Opcode::BrReg {
                // The destination may equal fallthrough; it still belongs to indirect metadata.
                control
                    .indirect
                    .extend(before[last.rd as usize].as_ref().unwrap());
            }
            for target in next {
                if let Some(old) = incoming.get_mut(&target) {
                    let prior = old.clone();
                    for (a, b) in old.iter_mut().zip(&after) {
                        match (a.as_mut(), b) {
                            (Some(a), Some(b)) => a.extend(b),
                            _ => *a = None,
                        }
                    }
                    if *old != prior {
                        queue.push_back(target);
                    }
                } else {
                    incoming.insert(target, after.clone());
                    queue.push_back(target);
                }
            }
        }
        Ok(Self {
            bundles,
            control,
            edges,
            roots,
        })
    }
}
fn bundle_rules(b: &Bundle) -> Result<()> {
    let n = b.instructions.len();
    for i in &b.instructions {
        if matches!(
            i.opcode,
            Opcode::BrCall
                | Opcode::BrRet
                | Opcode::Halt
                | Opcode::LoopSet
                | Opcode::MovRs
                | Opcode::ScCfg
                | Opcode::LdgWait
                | Opcode::DmaWait
                | Opcode::MboxRecv
                | Opcode::Fence
                | Opcode::Trap
                | Opcode::Eret
        ) && n != 1
        {
            return Err(format!(
                "syllable {}: {} must be standalone",
                i.syllable,
                i.opcode.spec().name
            ));
        }
        if matches!(i.opcode, Opcode::Scommit | Opcode::Sabort) && n != 1 {
            let pair = n == 2
                && b.instructions.iter().any(|i| i.opcode == Opcode::Scommit)
                && b.instructions.iter().any(|i| i.opcode == Opcode::Sabort)
                && b.instructions.iter().all(|i| i.guard != 0);
            if !pair {
                return Err("commit/abort only permit the exclusive two-operation pair".into());
            }
            // Timing verifier must separately establish predicate exclusion and exhaustiveness.
        }
        if i.opcode == Opcode::BrCtop {
            for other in b.instructions.iter().filter(|j| j.syllable != i.syllable) {
                if other.accesses().iter().any(|a|matches!(a,Access::Write(d) if d.register.bank==Bank::Predicate&&d.register.index>=8)){return Err("br.ctop cannot bundle other stage-predicate writes".into());}
            }
        }
    }
    Ok(())
}
