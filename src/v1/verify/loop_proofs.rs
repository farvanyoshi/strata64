//! Code-derived ranking proofs and finite checked-flow counter preservation.
use super::{
    VerificationResult as Result,
    analysis::{Budget, ContextCertificate},
    checker::CheckedInvariants,
    inputs::AnalysisInputs,
    model::*,
};
use crate::v1::{Access, Bank, Opcode, deployment::ContextId};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
fn fail(detail: &str) -> super::VerificationError {
    error(
        "loop invariant",
        detail,
        "use one natural latch with a nonwrapping constant-step counter, or a counted loop with checked preservation; correct the claimed backedge bound",
    )
}
fn signed_op(op: Opcode) -> bool {
    matches!(
        op,
        Opcode::CmpLt | Opcode::CmpLe | Opcode::CmpGt | Opcode::CmpGe
    )
}
fn negate(op: Opcode) -> Opcode {
    use Opcode::*;
    match op {
        CmpLt => CmpGe,
        CmpLe => CmpGt,
        CmpGt => CmpLe,
        CmpGe => CmpLt,
        CmpLtu => CmpGeu,
        CmpLeu => CmpGtu,
        CmpGtu => CmpLeu,
        CmpGeu => CmpLtu,
        x => x,
    }
}
fn reverse(op: Opcode) -> Opcode {
    use Opcode::*;
    match op {
        CmpLt => CmpGt,
        CmpLe => CmpGe,
        CmpGt => CmpLt,
        CmpGe => CmpLe,
        CmpLtu => CmpGtu,
        CmpLeu => CmpGeu,
        CmpGtu => CmpLtu,
        CmpGeu => CmpLeu,
        x => x,
    }
}
fn interval(r: super::domain::WordRange, signed: bool) -> Result<(i128, i128)> {
    if !signed {
        return Ok((r.min() as i128, r.max() as i128));
    }
    r.signed()
        .map(|(a, b)| (a as i128, b as i128))
        .ok_or_else(|| fail("signed induction fact straddles the sign boundary"))
}
pub(super) fn validate(
    checked: &CheckedInvariants,
    c: &ContextCertificate,
    inputs: &AnalysisInputs<'_>,
    header: usize,
    latch: usize,
    bound: u64,
    budget: &mut Budget,
) -> Result<()> {
    let p = inputs.program();
    budget.charge(p.bundles().len() + c.facts.len())?;
    if p.bundles()
        .len()
        .saturating_mul(512)
        .saturating_add(c.facts.len() * 64)
        > budget.working_limit
    {
        return Err(fail("loop proof exceeds the explicit working-set limit"));
    }
    let last = p.bundles()[&latch].instructions.last().unwrap();
    if last.target(p.bundles()[&latch].end).ok() != Some(header) {
        return Err(fail("latch does not target the asserted header"));
    }
    if matches!(last.opcode, Opcode::BrCloop | Opcode::BrCtop) {
        // LC/EC themselves decrement without wrapping. Checking finite joint
        // paths also admits explicit save/restore across inner loops and calls.
        return finite_counted(
            checked,
            c.context,
            header,
            latch,
            p.bundles()[&latch].end,
            bound,
            budget,
        );
    }
    if last.opcode != Opcode::Br || last.guard == 0 {
        return Err(fail("scalar loop needs a conditional direct backedge"));
    }
    let mut predecessors: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for pc in p.bundles().keys() {
        for to in p.successors(*pc).into_iter().flatten() {
            predecessors.entry(*to).or_default().push(*pc);
        }
    }
    let mut region = BTreeSet::from([header]);
    let mut todo = vec![latch];
    while let Some(pc) = todo.pop() {
        budget.charge(1)?;
        if region.insert(pc) {
            todo.extend(predecessors.get(&pc).into_iter().flatten().copied());
        }
    }
    if region.iter().any(|pc| {
        *pc != header
            && predecessors
                .get(pc)
                .into_iter()
                .flatten()
                .any(|prev| !region.contains(prev))
    }) {
        return Err(fail("loop has an entry that bypasses its header"));
    }
    // Remove the asserted edge. Remaining cycles require a separate nested
    // ranking argument; no arbitrary termination assumption is accepted.
    let mut indegree: BTreeMap<_, usize> = region.iter().map(|pc| (*pc, 0)).collect();
    for pc in &region {
        for to in p.successors(*pc).into_iter().flatten() {
            if !(*pc == latch && *to == header) && region.contains(to) {
                *indegree.get_mut(to).unwrap() += 1;
            }
        }
    }
    let mut queue: VecDeque<_> = indegree
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(pc, _)| *pc)
        .collect();
    let mut order = vec![];
    while let Some(pc) = queue.pop_front() {
        order.push(pc);
        for to in p.successors(pc).into_iter().flatten() {
            if !(pc == latch && *to == header) && region.contains(to) {
                let n = indegree.get_mut(to).unwrap();
                *n -= 1;
                if *n == 0 {
                    queue.push_back(*to);
                }
            }
        }
    }
    if order.len() != region.len() {
        return Err(fail(
            "irreducible, multiple-latch or nested scalar cycle lacks a supported ranking proof",
        ));
    }
    let entries: Vec<_> = c
        .facts
        .iter()
        .filter(|(k, _)| k.pc == latch)
        .map(|(_, s)| s)
        .collect();
    if entries.is_empty() {
        return Err(fail("asserted latch is unreachable"));
    }
    if c.facts
        .iter()
        .any(|(k, s)| region.contains(&k.pc) && s.registers.rrb != 0)
    {
        return Err(fail(
            "scalar induction needs a stable physical register mapping",
        ));
    }
    if checked.host_resumes().iter().any(|e| {
        e.source.contexts[&c.context]
            .suspended
            .as_ref()
            .is_some_and(|s| region.contains(&s.origin_pc))
    }) || checked.resumes().iter().any(|e| {
        e.source.contexts[&c.context]
            .suspended
            .as_ref()
            .is_some_and(|s| region.contains(&s.origin_pc))
    }) {
        return Err(fail(
            "scalar induction has a repaired-state path without a preserved ranking contract",
        ));
    }
    let mut proved = false;
    for reg in 1..64 {
        let mut updates = vec![];
        let mut unsupported = false;
        for pc in &region {
            for i in &p.bundles()[pc].instructions {
                if i.accesses().iter().any(|a|matches!(a,Access::Write(d) if d.register.bank==Bank::Scalar&&d.register.index==reg)) {
                if i.opcode==Opcode::Addi&&i.rd==reg&&i.ra==reg&&i.guard==0&&i.immediate().unwrap()!=0 {updates.push((*pc,i.immediate().unwrap()));}else{unsupported=true;}
            }
            }
        }
        if unsupported || updates.len() != 1 {
            continue;
        }
        let (update, step) = updates[0];
        let mut paths = BTreeMap::from([(header, BTreeSet::from([0u8]))]);
        for pc in &order {
            let count = paths.get(pc).cloned().unwrap_or_default();
            for to in p.successors(*pc).into_iter().flatten() {
                if !(*pc == latch && *to == header) && region.contains(to) {
                    for n in &count {
                        paths
                            .entry(*to)
                            .or_default()
                            .insert((n + u8::from(*pc == update)).min(2));
                    }
                }
            }
        }
        let mut counts = paths.get(&latch).cloned().unwrap_or_default();
        if latch == update {
            counts = counts.into_iter().map(|n| (n + 1).min(2)).collect();
        }
        if counts != BTreeSet::from([1]) {
            continue;
        }
        let mut initial = vec![];
        if inputs
            .deployment()
            .entries()
            .iter()
            .any(|e| e.context == c.context && e.pc == header)
        {
            initial.push(super::domain::WordRange::constant(0));
        }
        for flow in checked.flows() {
            if let Some((id, pc)) = flow.issued
                && id == c.context
                && !region.contains(&pc)
                && flow.target.contexts[&id].pc == header
            {
                if let Some(values) = &flow.post_scalars {
                    initial.push(values[reg as usize].range);
                } else {
                    return Err(fail("missing checked initialization edge facts"));
                }
            }
        }
        if initial.is_empty() {
            continue;
        }
        let mut valid = true;
        for s in &entries {
            if s.registers.rrb != 0 {
                valid = false;
                break;
            }
            let pred = &s.registers.predicates[s.p(last.guard) as usize];
            let conditions: Vec<_> = pred
                .condition
                .iter()
                .chain(pred.requirements[1].iter())
                .collect();
            let mut entry_proved = false;
            for cond in conditions {
                let mut op = if cond.positive {
                    cond.opcode
                } else {
                    negate(cond.opcode)
                };
                let other = if cond.left == reg {
                    cond.right
                } else if cond.right == reg {
                    op = reverse(op);
                    cond.left
                } else {
                    continue;
                };
                if region.iter().any(|pc|p.bundles()[pc].instructions.iter().any(|i|i.accesses().iter().any(|a|matches!(a,Access::Write(d) if d.register.bank==Bank::Scalar&&d.register.index==other)))){continue;}
                let signed = signed_op(op);
                let (low, high) = if signed {
                    (i64::MIN as i128, i64::MAX as i128)
                } else {
                    (0, u64::MAX as i128)
                };
                let Ok((limit_min, limit_max)) =
                    interval(s.registers.scalar[other as usize].range, signed)
                else {
                    continue;
                };
                let mut all = true;
                for start in &initial {
                    let Ok((a, b)) = interval(*start, signed) else {
                        all = false;
                        break;
                    };
                    let calculated = if step > 0
                        && matches!(
                            op,
                            Opcode::CmpLtu | Opcode::CmpLeu | Opcode::CmpLt | Opcode::CmpLe
                        ) {
                        let threshold =
                            limit_max - i128::from(matches!(op, Opcode::CmpLtu | Opcode::CmpLt));
                        if b.max(threshold) + step as i128 > high {
                            all = false;
                            break;
                        }
                        (threshold - a).max(0) / (step as i128)
                    } else if step < 0
                        && matches!(
                            op,
                            Opcode::CmpGtu | Opcode::CmpGeu | Opcode::CmpGt | Opcode::CmpGe
                        )
                    {
                        let threshold =
                            limit_min + i128::from(matches!(op, Opcode::CmpGtu | Opcode::CmpGt));
                        if a.min(threshold) + (step as i128) < low {
                            all = false;
                            break;
                        }
                        (b - threshold).max(0) / (-(step as i128))
                    } else {
                        all = false;
                        break;
                    };
                    if calculated > bound as i128 {
                        all = false;
                        break;
                    }
                }
                if all {
                    entry_proved = true;
                    break;
                }
            }
            if !entry_proved {
                valid = false;
                break;
            }
        }
        if valid {
            proved = true;
            break;
        }
    }
    if proved {
        Ok(())
    } else {
        Err(fail(
            "initialization, one-step update, exit condition or nonwrapping backedge bound could not be established",
        ))
    }
}
fn finite_counted(
    checked: &CheckedInvariants,
    id: ContextId,
    header: usize,
    latch: usize,
    end: usize,
    bound: u64,
    budget: &mut Budget,
) -> Result<()> {
    let nodes: Vec<_> = checked.joint().collect();
    let indexes: BTreeMap<_, _> = nodes
        .iter()
        .enumerate()
        .map(|(n, s)| ((*s as *const super::state::AnalysisState) as usize, n))
        .collect();
    let bytes = (nodes.len() + checked.flows().len()).saturating_mul(128);
    if bytes > budget.working_limit {
        return Err(fail(
            "counted-loop flow proof exceeds the explicit working-set budget",
        ));
    }
    let mut edges = vec![vec![]; nodes.len()];
    for f in checked.flows() {
        budget.charge(1)?;
        let a = indexes[&((f.source as *const _) as usize)];
        let b = indexes[&((f.target as *const _) as usize)];
        let issued = f.issued == Some((id, latch));
        let target = f.target.contexts[&id].pc;
        if issued && target == end {
            continue;
        }
        edges[a].push((b, u64::from(issued && target == header)));
    }
    let mut distance = vec![None; nodes.len()];
    let mut pushes = vec![0usize; nodes.len()];
    let mut queued = vec![false; nodes.len()];
    let mut todo = VecDeque::new();
    for (n, s) in nodes.iter().enumerate() {
        if s.contexts[&id].pc == header {
            distance[n] = Some(0u64);
            queued[n] = true;
            todo.push_back(n);
        }
    }
    while let Some(a) = todo.pop_front() {
        queued[a] = false;
        for (b, weight) in &edges[a] {
            budget.charge(1)?;
            let next = distance[a]
                .unwrap()
                .checked_add(*weight)
                .ok_or_else(|| fail("backedge count overflow"))?;
            if next > bound {
                return Err(fail(
                    "counter reinitialized or checked execution exceeds the asserted counted backedge bound",
                ));
            }
            if distance[*b].is_none_or(|old| next > old) {
                distance[*b] = Some(next);
                if !queued[*b] {
                    pushes[*b] += 1;
                    if pushes[*b] > nodes.len() {
                        return Err(fail(
                            "counter reset creates an unbounded positive backedge cycle",
                        ));
                    }
                    queued[*b] = true;
                    todo.push_back(*b);
                }
            }
        }
    }
    Ok(())
}
