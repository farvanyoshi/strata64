use crate::{
    Result,
    isa::{self, Bundle},
};
use std::collections::{BTreeMap, VecDeque};
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    r: [u8; 64],
    p: [u8; 16],
    b: [u8; 8],
    lc: u8,
    tags: [bool; 16],
    ssb: u8,
    commit: u8,
    writebacks: [u8; 16],
}
impl Default for State {
    fn default() -> Self {
        Self {
            r: [0; 64],
            p: [0; 16],
            b: [0; 8],
            lc: 0,
            tags: [false; 16],
            ssb: 0,
            commit: 0,
            writebacks: [0; 16],
        }
    }
}
impl State {
    fn age(&mut self, n: u64) {
        let old = self.writebacks;
        for (k, v) in self.writebacks.iter_mut().enumerate() {
            *v = old.get(k + n.min(16) as usize).copied().unwrap_or(0);
        }
        for x in self
            .r
            .iter_mut()
            .chain(self.p.iter_mut())
            .chain(self.b.iter_mut())
            .chain(std::iter::once(&mut self.lc))
            .chain(std::iter::once(&mut self.commit))
        {
            *x = x.saturating_sub(n.min(255) as u8)
        }
    }
}
pub(crate) fn structure(words: &[u32]) -> Result<Vec<Bundle>> {
    let bundles = isa::decode(words)?;
    if bundles.is_empty() {
        return Err("empty executable".into());
    }
    if words.len() > 32768 {
        return Err("executable exceeds instruction store".into());
    }
    // Structural checks also cover unreachable code.
    for b in &bundles {
        let mut slots = [0u8; 5];
        let mut prev = 0;
        let mut writers: BTreeMap<u8, Vec<u8>> = BTreeMap::new();
        let mut pwriters = vec![];
        for i in &b.insts {
            if i.op.feature == "vector-reserved" {
                return Err(format!(
                    "syllable {}: {} is not enabled in reference-scalar",
                    b.pc, i.op.name
                ));
            }
            let c = i.op.class as usize;
            if c < prev {
                return Err(format!(
                    "syllable {}: classes must be M,I,F,X,B ordered",
                    b.pc
                ));
            }
            prev = c;
            slots[c] += 1;
            if slots[c] > [2, 2, 2, 1, 1][c] {
                return Err(format!("syllable {}: slot budget exceeded", b.pc));
            }
            if i.op.format == "cmp" && (i.rd < 2 || i.rd > 14 || i.rd % 2 != 0) {
                return Err("invalid compare pair encoding".into());
            }
            if i.op.format == "async" && i.rd > 15 || i.op.format == "wait" && i.ra > 15 {
                return Err("async tag outside t0..t15".into());
            }
            if i.op.format == "count" && i.imm < 1 {
                return Err("nop.n duration must be positive".into());
            }
            if matches!(
                i.op.name,
                "nop.n" | "halt" | "scommit" | "sabort" | "ldg.async" | "ldg.wait" | "fence"
            ) && i.qp != 0
            {
                return Err(format!("{} must be unguarded in this profile", i.op.name));
            }
            if matches!(
                i.op.name,
                "scommit" | "sabort" | "fence" | "halt" | "ldg.wait" | "br.call" | "br.ret"
            ) && b.insts.len() != 1
            {
                return Err(format!("{} must be in its own bundle", i.op.name));
            }
            if matches!(
                i.op.format,
                "call" | "ret" | "prep" | "lcset" | "loopbranch"
            ) && i.qp != 0
            {
                return Err("native transfers must be unguarded".into());
            }
            if i.counter_writes() {
                writers.entry(72).or_default().push(i.qp);
            }
            for r in i.writes() {
                if r != 0 {
                    writers.entry(r).or_default().push(i.qp);
                }
            }
            for r in i.branch_writes() {
                writers.entry(64 + r).or_default().push(i.qp);
            }
            for p in i.predicates() {
                if pwriters.contains(&p) {
                    return Err("duplicate predicate destination".into());
                }
                pwriters.push(p);
            }
        }
        for guards in writers.values() {
            if guards.len() > 1
                && !(guards.len() == 2
                    && guards[0] >= 2
                    && (guards[0] ^ guards[1]) == 1
                    && guards[0] / 2 == guards[1] / 2)
            {
                return Err(format!("syllable {}: overlapping register writes", b.pc));
            }
        }
    }
    Ok(bundles)
}
pub fn verify(words: &[u32]) -> Result<Vec<Bundle>> {
    let bundles = structure(words)?;
    let control = crate::program::ControlFlowMetadata::derive(&bundles)?;
    let map: BTreeMap<_, _> = bundles.iter().enumerate().map(|(n, b)| (b.pc, n)).collect();
    for b in &bundles {
        for i in &b.insts {
            if i.op.format == "loopbranch" && isa::target(b, i)? > b.pc {
                return Err("counted target must be backward or self".into());
            }
            if matches!(
                i.op.format,
                "branch" | "check" | "call" | "prep" | "loopbranch"
            ) && !map.contains_key(&isa::target(b, i)?)
            {
                return Err(format!(
                    "syllable {}: branch target is not a bundle boundary",
                    b.pc
                ));
            }
        }
    }
    let mut incoming: Vec<Option<State>> = vec![None; bundles.len()];
    incoming[0] = Some(State::default());
    let mut queue = VecDeque::from([0]);
    let mut steps = 0;
    while let Some(n) = queue.pop_front() {
        steps += 1;
        if steps > 1000000 {
            return Err("verification state limit exceeded".into());
        }
        let b = &bundles[n];
        let mut s = incoming[n].clone().unwrap();
        let err = |m: &str| format!("syllable {}: {m}", b.pc);
        let quiet =
            s.r.iter()
                .chain(s.p.iter())
                .chain(s.b.iter())
                .all(|x| *x == 0)
                && s.lc == 0
                && s.commit == 0
                && s.ssb == 0
                && !s.tags.iter().any(|t| *t);
        if (control.call_targets.contains(&b.pc)
            || control.continuations.contains(&b.pc)
            || control.indirect_targets.contains(&b.pc)
            || matches!(b.insts[0].op.format, "call" | "ret"))
            && !quiet
        {
            return Err(err(
                "native transfer/entry requires a quiet point and closed resources",
            ));
        }
        for i in &b.insts {
            if s.p[i.qp as usize] > 0 {
                return Err(err("predicate read before ready"));
            }
            if (i.counter_reads() || i.counter_writes()) && s.lc > 0 {
                return Err(err("LC used before ready"));
            }
            for r in i.reads() {
                if r != 0 && s.r[r as usize] > 0 {
                    return Err(err(&format!("r{r} read before ready")));
                }
            }
            for r in i.writes() {
                if r != 0 && s.r[r as usize] > 0 {
                    return Err(err("overlapping in-flight register writes are unsupported"));
                }
            }
            for r in i.branch_reads().into_iter().chain(i.branch_writes()) {
                if s.b[r as usize] > 0 {
                    return Err(err("branch register used before ready"));
                }
            }
            for p in i.predicates() {
                if s.p[p as usize] > 0 {
                    return Err(err("predicate write before prior completion"));
                }
            }
            if i.op.class == 0 && s.commit > 0 {
                return Err(err("memory access during speculative-store commit"));
            }
            if matches!(i.op.name, "st.lsd" | "st.lsw" | "st.lsb") && s.ssb > 0 {
                return Err(err(
                    "ordinary stores cannot occur inside an open SSB epoch in this profile",
                ));
            }
            match i.op.name {
                "ldg.async" => {
                    if s.tags[i.rd as usize] {
                        return Err(err("async tag reused before wait"));
                    }
                    s.tags[i.rd as usize] = true;
                }
                "ldg.wait" => {
                    if !s.tags[i.ra as usize] {
                        return Err(err("wait on unallocated tag"));
                    }
                    s.tags[i.ra as usize] = false;
                }
                "st.s" => {
                    s.ssb += 1;
                    if s.ssb > 16 {
                        return Err(err("SSB exceeds 16 entries"));
                    }
                }
                "scommit" => {
                    s.ssb = 0;
                    s.commit = 16;
                }
                "sabort" => s.ssb = 0,
                "halt"
                    if s.r.iter().chain(s.b.iter()).any(|x| *x > 0)
                        || s.p.iter().any(|x| *x > 0)
                        || s.lc > 0
                        || s.commit > 0
                        || s.ssb > 0
                        || s.tags.iter().any(|x| *x) =>
                {
                    return Err(err("halt requires a quiet point and closed resources"));
                }
                _ => {}
            }
        }
        for i in &b.insts {
            let writes = i.writes().iter().filter(|r| **r != 0).count()
                + i.predicates().len()
                + i.branch_writes().len()
                + usize::from(i.counter_writes());
            if writes > 0 {
                let slot = (i.op.latency - 1) as usize;
                s.writebacks[slot] += writes as u8;
                if s.writebacks[slot] > 8 {
                    return Err(err("writeback port budget exceeded"));
                }
            }
            for r in i.writes() {
                if r != 0 {
                    s.r[r as usize] = s.r[r as usize].max(i.op.latency as u8);
                }
            }
            for r in i.branch_writes() {
                s.b[r as usize] = s.b[r as usize].max(i.op.latency as u8);
            }
            if i.counter_writes() {
                s.lc = i.op.latency as u8;
            }
            for p in i.predicates() {
                s.p[p as usize] = i.op.latency as u8;
            }
        }
        let last = b.insts.last().unwrap();
        let cost = if last.op.name == "nop.n" {
            last.imm as u64
        } else {
            1
        };
        s.age(cost);
        let mut succ = vec![];
        if matches!(last.op.format, "branch" | "check" | "call" | "loopbranch") {
            succ.push(map[&isa::target(b, last)?]);
        }
        if last.op.format == "bbranch" {
            succ.extend(control.indirect_targets.iter().map(|pc| map[pc]));
        }
        if last.op.format == "ret" {
            succ.extend(control.continuations.iter().map(|pc| map[pc]));
        }
        let falls = !matches!(last.op.name, "halt" | "br.call" | "br.ret")
            && !(matches!(last.op.format, "branch" | "bbranch") && last.qp == 0);
        if falls {
            if n + 1 == bundles.len() {
                return Err(err("reachable fallthrough beyond executable"));
            }
            succ.push(n + 1);
        }
        for next in succ {
            if let Some(old) = &mut incoming[next] {
                if old.tags != s.tags {
                    return Err(err("async tag lifetimes disagree at control-flow join"));
                }
                let mut joined = old.clone();
                for (a, v) in joined.r.iter_mut().zip(s.r) {
                    *a = (*a).max(v)
                }
                for (a, v) in joined.p.iter_mut().zip(s.p) {
                    *a = (*a).max(v)
                }
                for (a, v) in joined.writebacks.iter_mut().zip(s.writebacks) {
                    *a = (*a).max(v)
                }
                for (a, v) in joined.b.iter_mut().zip(s.b) {
                    *a = (*a).max(v);
                }
                joined.lc = joined.lc.max(s.lc);
                joined.ssb = joined.ssb.max(s.ssb);
                joined.commit = joined.commit.max(s.commit);
                if *old != joined {
                    *old = joined;
                    queue.push_back(next)
                }
            } else {
                incoming[next] = Some(s.clone());
                queue.push_back(next);
            }
        }
    }
    Ok(bundles)
}
