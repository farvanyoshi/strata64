use super::{VerificationResult as Result, domain::WordRange, memory::*, model::*};
use crate::v1::{Bank, Opcode, deployment::ProofInput};
pub(crate) fn validate(
    checked: &super::checker::CheckedInvariants,
    context: crate::v1::deployment::ContextId,
    inputs: &super::inputs::AnalysisInputs<'_>,
    env: &Environment<'_>,
    budget: &mut super::analysis::Budget,
) -> Result<()> {
    let program = inputs.program();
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
                for joint in checked.joint().filter(|joint| {
                    super::kernel::issuing_context(joint, inputs) == Some(context)
                        && joint.contexts[&context].pc == pc
                }) {
                    budget.charge(1)?;
                    let s = &joint.contexts[&context].bank;
                    let full_env = Environment {
                        code_regions: Some(inputs.image().regions()),
                        local_words: Some(&joint.cores[context.core as usize].words),
                        ownership: Some(&joint.ownership),
                        ..*env
                    };
                    let env = &full_env;
                    let p = s.p(a.guard);
                    let q = s.p(b.guard);
                    let excluded = s.registers.predicates[p as usize].truth == 1
                        || s.registers.predicates[q as usize].truth == 1
                        || p != q && s.registers.exclusive.contains(&pair(p, q));
                    let mut ea = Evidence::default();
                    let mut eb = Evidence::default();
                    let mut sa = s.clone();
                    let mut sb = s.clone();
                    let valid_a =
                        memory_effects(a, &program.bundles()[&pc], s, &mut sa, env, &mut ea)?;
                    let valid_b =
                        memory_effects(b, &program.bundles()[&pc], s, &mut sb, env, &mut eb)?;
                    if !excluded && (!valid_a || !valid_b) {
                        return Err(error(
                            "disjoint annotation",
                            "no complete decoded successful-access footprint",
                            "remove the claim or establish the address facts before asserting disjointness",
                        ));
                    }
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
                    budget.charge(
                        fs.len()
                            .saturating_mul(gs.len())
                            .saturating_add(fs.len() + gs.len()),
                    )?;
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
                                | crate::v1::Format::Async
                                | crate::v1::Format::Tagwrite
                                | crate::v1::Format::Cas
                                | crate::v1::Format::Ifetch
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
            } => super::loop_proofs::validate(
                checked,
                c,
                inputs,
                header,
                latch,
                max_backedges,
                budget,
            ),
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
                        "use a matching speculative load and poison/alias check controlled by a checked signed/unsigned bounds comparison",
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
                        .all(|o| o.bounded && o.bounds.contains(&bounds_pc))
                }) {
                    return Err(error(
                        "bounds annotation",
                        "bounds condition does not dominate every validation path",
                        "branch on a proved address bound before checking/using the hoisted chain",
                    ));
                }
                for (_, s) in &checks {
                    if check.opcode == Opcode::ChkA
                        && s.r(check.rd)
                            .dependencies
                            .iter()
                            .filter_map(|id| s.resources.speculation.get(id).map(|o| (*id, o)))
                            .filter(|(_, o)| o.load == load_pc)
                            .any(|(id, o)| {
                                !s.resources.act.iter().any(|a| {
                                    a.destination == s.physical(Bank::Scalar, check.rd).index
                                        && a.origin == Some(id)
                                        && a.footprint.same_address(&o.footprint)
                                }) || !s
                                    .resources
                                    .act_possible
                                    .contains(&s.physical(Bank::Scalar, check.rd).index)
                            })
                    {
                        return Err(error(
                            "speculation annotation",
                            "check cannot validate the referenced physical origin",
                            "check the actual alias destination; moves do not transfer ACT identity",
                        ));
                    }
                    if s.registers.predicates[s.p(check.guard) as usize].truth != 2 {
                        return Err(error(
                            "speculation annotation",
                            "referenced check is not active on every claimed incoming path",
                            "use a dominating active check or remove the unsupported claim",
                        ));
                    }
                    for (id, o) in s
                        .resources
                        .speculation
                        .iter()
                        .filter(|(_, o)| o.load == load_pc)
                    {
                        if !o.bounded
                            || !o.bounds.contains(&bounds_pc)
                            || (!s.r(check.rd).dependencies.contains(id)
                                && !o.checks.contains(&check_pc))
                        {
                            return Err(error(
                                "speculation annotation",
                                "a live generation is outside this bounds/check relation",
                                "validate or retire the older generation before claiming this relation",
                            ));
                        }
                    }
                }
                Ok(())
            }
        };
        result.map_err(|e| e.at(c.context, pc, None))?;
    }
    Ok(())
}
pub(crate) fn coverage(
    checked: &super::checker::CheckedInvariants,
    proofs: &crate::v1::deployment::ProofInputs,
    core: Option<u8>,
) -> Result<()> {
    let contexts = checked.contexts();
    for input in proofs.inputs() {
        let pc = match input {
            ProofInput::Range { pc, .. } | ProofInput::Disjoint { pc, .. } => pc,
            ProofInput::LoopBound { header, .. } => header,
            ProofInput::Speculation { load_pc, .. } => load_pc,
        };
        if !contexts.iter().any(|c| {
            core.is_none_or(|core| c.context.core == core)
                && c.facts.keys().any(|key| key.pc == *pc)
        }) {
            return Err(error(
                "annotation reachability",
                "proof claim is misplaced in code with no checked entry",
                "remove stale claims or declare the intended entry context",
            ));
        }
    }
    Ok(())
}
