//! Independently derived control targets. Persisted tables must match exactly.
use crate::{
    Result,
    isa::{self, Bundle},
    profile::Profile,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlFlowMetadata {
    pub call_targets: BTreeSet<usize>,
    pub continuations: BTreeSet<usize>,
    pub preparation_targets: BTreeSet<usize>,
    pub indirect_targets: BTreeSet<usize>,
}
impl ControlFlowMetadata {
    pub fn derive(bundles: &[Bundle]) -> Result<Self> {
        let starts: BTreeSet<_> = bundles.iter().map(|b| b.pc).collect();
        let mut out = Self::default();
        for b in bundles {
            for i in &b.insts {
                if i.op.format == "prep" {
                    let pc = isa::target(b, i)?;
                    if !starts.contains(&pc) {
                        return Err("preparation target is not a bundle start".into());
                    }
                    out.preparation_targets.insert(pc);
                }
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
        type Provenance = [Option<BTreeSet<usize>>; 8];
        let map: BTreeMap<_, _> = bundles.iter().enumerate().map(|(n, b)| (b.pc, n)).collect();
        let mut incoming: Vec<Option<Provenance>> = vec![None; bundles.len()];
        if !bundles.is_empty() {
            incoming[0] = Some(std::array::from_fn(|_| None));
        }
        let mut queue = VecDeque::from(if bundles.is_empty() { vec![] } else { vec![0] });
        let mut visits = 0;
        while let Some(n) = queue.pop_front() {
            visits += 1;
            if visits > 1000000 {
                return Err("preparation dataflow limit exceeded".into());
            }
            let b = &bundles[n];
            let mut state = incoming[n].clone().unwrap();
            let mut successors = vec![];
            for i in &b.insts {
                if i.op.format == "bbranch"
                    && let Some(targets) = &state[i.rd as usize]
                {
                    successors.extend(targets.iter().filter_map(|pc| map.get(pc).copied()));
                }
                if i.op.format == "prep" {
                    state[i.rd as usize] = Some(BTreeSet::from([isa::target(b, i)?]));
                } else {
                    for r in i.branch_writes() {
                        state[r as usize] = None;
                    }
                }
            }
            let last = b.insts.last().unwrap();
            if matches!(last.op.format, "branch" | "check" | "call" | "loopbranch")
                && let Ok(pc) = isa::target(b, last)
                && let Some(&next) = map.get(&pc)
            {
                successors.push(next);
            }
            if last.op.format == "ret" {
                successors.extend(out.continuations.iter().map(|pc| map[pc]));
            }
            if !matches!(last.op.name, "halt" | "br.call" | "br.ret")
                && !(matches!(last.op.format, "branch" | "bbranch") && last.qp == 0)
                && n + 1 < bundles.len()
            {
                successors.push(n + 1);
            }
            for next in successors {
                if let Some(prior) = &mut incoming[next] {
                    let old = prior.clone();
                    for (a, b) in prior.iter_mut().zip(&state) {
                        match (a.as_mut(), b) {
                            (Some(a), Some(b)) => a.extend(b),
                            _ => *a = None,
                        }
                    }
                    if *prior != old {
                        queue.push_back(next);
                    }
                } else {
                    incoming[next] = Some(state.clone());
                    queue.push_back(next);
                }
            }
        }
        for (n, b) in bundles.iter().enumerate() {
            for i in &b.insts {
                if i.op.format == "bbranch" {
                    let targets = incoming[n]
                        .as_ref()
                        .and_then(|s| s[i.rd as usize].as_ref())
                        .ok_or_else(|| {
                            format!("syllable {}: unproved preparation provenance", b.pc)
                        })?;
                    out.indirect_targets.extend(targets);
                }
            }
        }
        Ok(out)
    }
    pub fn fingerprint(&self) -> u64 {
        [
            1u64,
            self.call_targets.len() as u64,
            self.continuations.len() as u64,
            self.preparation_targets.len() as u64,
            self.indirect_targets.len() as u64,
        ]
        .into_iter()
        .chain(
            self.call_targets
                .iter()
                .chain(self.continuations.iter())
                .chain(self.preparation_targets.iter())
                .chain(self.indirect_targets.iter())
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
