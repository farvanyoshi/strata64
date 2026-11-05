use super::{
    VerificationResult as Result, analysis::ContextCertificate, domain::WordRange, memory::*,
    model::*,
};
use crate::v1::{Access, Bank, Opcode, deployment::ProofInput, structure::ProgramStructure};
use std::collections::BTreeSet;
pub(crate) fn validate(
    checked: &super::checker::CheckedInvariants,
    context: crate::v1::deployment::ContextId,
    program: &ProgramStructure,
    env: &Environment<'_>,
    budget: &mut super::analysis::Budget,
) -> Result<()> {
    let c = checked
        .contexts()
        .iter()
        .find(|c| c.context == context)
        .ok_or_else(|| {
            error(
                "proof context",
                "context lacks checked invariants",
                "check its predecessor graph first",
            )
        })?;
    for proof in env.proofs.inputs() {
        budget.charge(c.facts.len().saturating_add(program.bundles().len()))?;
        let pc = match *proof {
            ProofInput::Range { pc, .. } | ProofInput::Disjoint { pc, .. } => pc,
            ProofInput::LoopBound { header, .. } => header,
            ProofInput::Speculation { load_pc, .. } => load_pc,
        };
        let entries: Vec<_> = c.facts.iter().filter(|(k, _)| k.pc == pc).collect();
        if entries.is_empty() {
            continue;
        } // Another enabled context may reach this location. Global coverage is checked separately.
        let result = match *proof {
            ProofInput::Range {
                register,
                min,
                max,
                stride,
                ..
            } => {
                let claim = WordRange::new(min, max, stride).unwrap();
                if entries.iter().any(|(_, s)| {
                    s.registers
                        .ready
                        .contains_key(&s.physical(Bank::Scalar, register))
                }) {
                    return Err(error(
                        "range annotation",
                        "register has a pending result at entry",
                        "assert the range after the result becomes readable",
                    ));
                }
                if entries
                    .iter()
                    .all(|(_, s)| s.r(register).range.entails(claim))
                {
                    Ok(())
                } else {
                    Err(error(
                        "range annotation",
                        "asserted interval/congruence is not implied by every checked incoming state",
                        "remove the claim or establish it in code before the bundle",
                    ))
                }
            }
            ProofInput::Disjoint {
                left_slot,
                right_slot,
                ..
            } => {
                let a = &program.bundles()[&pc].instructions[left_slot as usize];
                let b = &program.bundles()[&pc].instructions[right_slot as usize];
                if a.opcode.spec().class != 0 || b.opcode.spec().class != 0 {
                    return Err(error(
                        "disjoint annotation",
                        "referenced operation has no local memory footprint",
                        "reference two decoded local accesses, cache operations or DMA commands",
                    ));
                }
                for (_, s) in &entries {
                    let p = s.p(a.guard);
                    let q = s.p(b.guard);
                    let excluded = s.registers.predicates[p as usize].truth == 1
                        || s.registers.predicates[q as usize].truth == 1
                        || p != q && s.registers.exclusive.contains(&pair(p, q));
                    let mut ea = Evidence::default();
                    let mut eb = Evidence::default();
                    let mut sa = (*s).clone();
                    let mut sb = (*s).clone();
                    memory_effects(a, &program.bundles()[&pc], s, &mut sa, env, &mut ea)?;
                    memory_effects(b, &program.bundles()[&pc], s, &mut sb, env, &mut eb)?;
                    let fs: Vec<_> = ea
                        .accesses
                        .iter()
                        .map(|(_, _, f)| f)
                        .chain(ea.leases.iter().map(|(_, f)| f))
                        .collect();
                    let gs: Vec<_> = eb
                        .accesses
                        .iter()
                        .map(|(_, _, f)| f)
                        .chain(eb.leases.iter().map(|(_, f)| f))
                        .collect();
                    let footprint_kind = |i: &crate::v1::Instruction| {
                        matches!(
                            i.opcode.spec().format,
                            crate::v1::Format::Mem
                                | crate::v1::Format::Vmem
                                | crate::v1::Format::Gather
                                | crate::v1::Format::Dma
                                | crate::v1::Format::Dma2d
                                | crate::v1::Format::Dmalist
                                | crate::v1::Format::Scload
                                | crate::v1::Format::Scstore
                                | crate::v1::Format::Scdma
                        )
                    };
                    if !footprint_kind(a) || !footprint_kind(b) {
                        return Err(error(
                            "disjoint annotation",
                            "claim references a tag/control operation rather than byte footprints",
                            "reference actual accesses",
                        ));
                    }
                    if !excluded && fs.iter().any(|f| gs.iter().any(|g| !f.disjoint(g))) {
                        return Err(error(
                            "disjoint annotation",
                            "decoded byte footprints can overlap while both operations are active",
                            "establish disjoint addresses or complementary guards",
                        ));
                    }
                }
                Ok(())
            }
            ProofInput::LoopBound {
                header,
                latch,
                max_backedges,
            } => loop_bound(c, program, header, latch, max_backedges, budget),
            ProofInput::Speculation {
                load_pc,
                check_pc,
                bounds_pc,
            } => {
                let load = program.bundles()[&load_pc]
                    .instructions
                    .iter()
                    .filter(|i| matches!(i.opcode, Opcode::LdS | Opcode::LdSa | Opcode::LdA))
                    .collect::<Vec<_>>();
                let check = program.bundles()[&check_pc].instructions.last().unwrap();
                if load.len() != 1
                    || !matches!(check.opcode, Opcode::ChkS | Opcode::ChkA)
                    || (load[0].opcode != Opcode::LdS && check.opcode != Opcode::ChkA)
                    || !program.bundles()[&bounds_pc].instructions.iter().any(|i| {
                        matches!(
                            i.opcode,
                            Opcode::CmpLtu
                                | Opcode::CmpLeu
                                | Opcode::CmpGtu
                                | Opcode::CmpGeu
                                | Opcode::CmpLt
                                | Opcode::CmpLe
                                | Opcode::CmpGt
                                | Opcode::CmpGe
                        )
                    })
                {
                    return Err(error(
                        "speculation annotation",
                        "load/check/bounds instruction kinds do not establish the claimed relation",
                        "use a matching speculative load and poison/alias check controlled by an unsigned bounds comparison",
                    ));
                }
                let checks: Vec<_> = c.facts.iter().filter(|(k, _)| k.pc == check_pc).collect();
                if checks.is_empty()
                    || checks.iter().any(|(_, s)| {
                        !s.r(check.rd).dependencies.iter().any(|id| {
                            s.resources
                                .speculation
                                .get(id)
                                .is_some_and(|o| o.load == load_pc)
                        })
                    })
                {
                    return Err(error(
                        "speculation annotation",
                        "the checked value is not derived from this load on every incoming path",
                        "check the actual dependency chain and its recovery path",
                    ));
                }
                if checks.iter().any(|(_, s)| {
                    !s.r(check.rd)
                        .dependencies
                        .iter()
                        .filter_map(|id| s.resources.speculation.get(id))
                        .filter(|o| o.load == load_pc)
                        .any(|o| o.bounded && o.bounds.contains(&bounds_pc))
                }) {
                    return Err(error(
                        "bounds annotation",
                        "bounds condition does not dominate every validation path",
                        "branch on a proved address bound before checking/using the hoisted chain",
                    ));
                }
                Ok(())
            }
        };
        result.map_err(|e| e.at(c.context, pc, None))?;
    }
    Ok(())
}
fn loop_bound(
    c: &ContextCertificate,
    p: &ProgramStructure,
    header: usize,
    latch: usize,
    bound: u64,
    budget: &mut super::analysis::Budget,
) -> Result<()> {
    let last = p.bundles()[&latch].instructions.last().unwrap();
    if !matches!(last.opcode, Opcode::BrCloop | Opcode::BrCtop)
        || last.target(p.bundles()[&latch].end).ok() != Some(header)
    {
        return Err(error(
            "loop bound",
            "latch is not a counted backedge to the asserted header",
            "use a supported decreasing LC/EC loop or remove the unsupported annotation",
        ));
    }
    let mut reaches_latch = BTreeSet::from([latch]);
    loop {
        budget.charge(p.bundles().len())?;
        let old = reaches_latch.len();
        for pc in p.bundles().keys() {
            if *pc != latch
                && p.successors(*pc)
                    .is_some_and(|s| s.iter().any(|s| reaches_latch.contains(s)))
            {
                reaches_latch.insert(*pc);
            }
        }
        if old == reaches_latch.len() {
            break;
        }
    }
    let mut region = BTreeSet::from([header]);
    loop {
        budget.charge(region.len())?;
        let old = region.len();
        for pc in region.clone() {
            if pc != latch {
                for next in p.successors(pc).into_iter().flatten() {
                    if reaches_latch.contains(next) {
                        region.insert(*next);
                    }
                }
            }
        }
        if old == region.len() {
            break;
        }
    }
    if !region.contains(&latch) {
        return Err(error(
            "loop bound",
            "header cannot reach latch",
            "reference an actual loop",
        ));
    }
    for pc in &region {
        if *pc == latch {
            continue;
        }
        for i in &p.bundles()[pc].instructions {
            if i.accesses().iter().any(|a|matches!(a,Access::Write(d) if d.register.bank==Bank::Lc||last.opcode==Opcode::BrCtop&&d.register.bank==Bank::Ec)){return Err(error("loop invariant","counter can be reinitialized inside the counted region","move initialization outside the loop or prove a supported nested preservation pattern"));}
        }
    }
    for (key, s) in &c.facts {
        if key.pc == header {
            let maximum = s.registers.lc.range.max() as u128
                + if last.opcode == Opcode::BrCtop {
                    s.registers.ec.range.max().saturating_sub(1) as u128
                } else {
                    0
                };
            if maximum > bound as u128 {
                return Err(error(
                    "loop invariant",
                    "checked initial/decreasing counter exceeds the asserted backedge bound",
                    "correct the bound or prove a tighter nonwrapping initialization",
                ));
            }
        }
    }
    Ok(())
}
pub(crate) fn coverage(
    checked: &super::checker::CheckedInvariants,
    proofs: &crate::v1::deployment::ProofInputs,
) -> Result<()> {
    let contexts = checked.contexts();
    for input in proofs.inputs() {
        let pc = match input {
            ProofInput::Range { pc, .. } | ProofInput::Disjoint { pc, .. } => pc,
            ProofInput::LoopBound { header, .. } => header,
            ProofInput::Speculation { load_pc, .. } => load_pc,
        };
        if !contexts
            .iter()
            .any(|c| c.facts.keys().any(|key| key.pc == *pc))
        {
            return Err(error(
                "annotation reachability",
                "proof claim is misplaced in code with no checked entry",
                "remove stale claims or declare the intended entry context",
            ));
        }
    }
    Ok(())
}
