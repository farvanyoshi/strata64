//! B/E production-driver fixtures plus independent reduced value oracles.
use super::tests::fixture;
use super::{analysis::*, checker, inputs::*, model::*, request::*, state::*, *};
use crate::v1::{deployment::ContextId, image::InspectedImage, profile::MachineProfile};
use std::collections::BTreeMap;
const ID: ContextId = ContextId { core: 0, thread: 0 };
fn graph(body: &str) -> (InspectedImage, Certificate) {
    let image = fixture::state_model_image(body, 0, false, 600);
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let cert = infer(&inputs, &mut budget, &mut names).unwrap();
    checker::check(&cert, &inputs, &mut budget, &mut names).unwrap();
    (image, cert)
}
fn recheck(image: &InspectedImage, cert: &Certificate) -> VerificationResult<()> {
    let profile = MachineProfile::reference();
    checker::check(
        cert,
        &AnalysisInputs::new(image, &profile)?,
        &mut Budget::new(&Default::default())?,
        &mut Names::default(),
    )
    .map(|_| ())
}
fn result(body: &str) -> VerificationResult<CheckedReport> {
    let image = fixture::state_model_image(body, 0, false, 600);
    analyze_v1(&image, &MachineProfile::reference(), &Default::default())
}
fn chain(loads: &str, checks: &str, effect: &str, recovery: &str) -> String {
    format!(
        "{{movi 1,0,0}}\n{{movi 2,0,16}}\n{loads}\n{{nop.n 0,0,2}}\n{{cmp.ltu 2,1,2}}\n{{(p3) br @recovery}}\n{checks}\n{effect}\n{{halt 0,0,0}}\nrecovery:\n{recovery}\n{{halt 0,0,0}}"
    )
}
#[test]
fn nominal_generations_distinguish_two_loads_in_a_bundle_and_allow_consistent_renaming() {
    let source = chain(
        "{ld.s 8,1,0;ld.s 9,1,0}",
        "{chk.s 8,@recovery}\n{chk.s 9,@recovery}",
        "{st.lsd 8,0,0}",
        "{movi 8,0,0}\n{movi 9,0,0}",
    );
    let (image, mut cert) = graph(&source);
    assert!(cert.facts.values().any(|s| {
        let b = &s.contexts[&ID].bank;
        b.resources.speculation.len() == 2
            && !b.r(8).dependencies.is_empty()
            && b.r(8).dependencies.is_disjoint(&b.r(9).dependencies)
    }));
    // Rename labels, not allocation order or any PC; no normalization or inference.
    for s in cert.facts.values_mut() {
        let b = &mut s.contexts.get_mut(&ID).unwrap().bank;
        let ids: BTreeMap<_, _> = b
            .resources
            .speculation
            .keys()
            .map(|id| (*id, 2000 - *id))
            .collect();
        for v in b
            .registers
            .scalar
            .iter_mut()
            .chain(&mut b.registers.vector)
            .chain(&mut b.registers.branch)
            .chain([&mut b.registers.lc, &mut b.registers.ec])
        {
            v.dependencies = v.dependencies.iter().map(|id| ids[id]).collect();
        }
        for p in &mut b.registers.predicates {
            p.dependencies = p.dependencies.iter().map(|id| ids[id]).collect();
        }
        b.resources.speculation = std::mem::take(&mut b.resources.speculation)
            .into_iter()
            .map(|(id, s)| (ids[&id], s))
            .collect();
    }
    recheck(&image, &cert).unwrap();
    println!("V1_BE_ORIGINS bundled=2 nominal_renamings=1");
}
#[test]
fn a_new_issue_cannot_validate_a_retained_older_generation() {
    let bad = chain(
        "{ld.s 8,1,0}\n{nop.n 0,0,2}\n{mov 9,8,0}\n{ld.s 8,1,0}",
        "{chk.s 8,@recovery}",
        "{st.lsd 9,0,0}",
        "{movi 8,0,0}\n{movi 9,0,0}",
    );
    let err = result(&bad).unwrap_err().to_string();
    assert!(err.contains("speculat"), "{err}");
    let good = bad.replace(
        "{chk.s 8,@recovery}",
        "{chk.s 8,@recovery}\n{chk.s 9,@recovery}",
    );
    result(&good).unwrap();
    let forged = chain(
        "{ld.s 8,1,0}",
        "{chk.s 8,@recovery}",
        "{st.lsd 8,0,0}",
        "{st.lsd 8,0,0}",
    )
    .replace("{movi 1,0,0}", "{movi 1,0,1}");
    assert!(
        result(&forged).is_err(),
        "a recovery edge must not discharge the old value"
    );
    println!("V1_BE_GENERATIONS positives=1 stale_rejections=2");
}
#[test]
fn alias_validation_is_invalidated_after_a_check_and_not_transferred_by_moves() {
    let base = chain(
        "{ld.a 8,1,0}",
        "{chk.a 8,@recovery}",
        "{st.lsd 8,0,0}",
        "{movi 8,0,0}",
    );
    result(&base).unwrap();
    let copy = base.replace("{chk.a 8,@recovery}", "{mov 9,8,0}\n{chk.a 9,@recovery}");
    result(&copy).unwrap(); // It always takes the recovery edge; no alias identity was transferred.
    assert!(
        annotated(
            &copy,
            br#"[{"kind":"speculation","load_pc":2,"check_pc":7,"bounds_pc":4}]"#
        )
        .is_err()
    );
    // The first store invalidates the alias; a second observable use needs a new validation.
    let stale = base.replace("{st.lsd 8,0,0}", "{st.lsd 8,0,0}\n{st.lsd 8,0,0}");
    assert!(result(&stale).is_err());
    let poison_only = base.replace("chk.a", "chk.s");
    assert!(result(&poison_only).is_err());
    println!("V1_BE_ALIAS positives=2 rejections=3");
}
#[test]
fn alias_check_can_succeed_before_commit_publication() {
    // st.s precedes ld.a, so only publication of the older store can invalidate
    // the newly captured identity. scommit itself only reserves the range.
    let safe = chain(
        "{st.s 0,1,0}\n{ld.a 8,1,0}",
        "{chk.a 8,@abort}\n{scommit 0,0,0}\n{chk.a 8,@recovery}",
        "{mul 10,0,0}\n{nop.n 0,0,14}\n{mov 11,10,0}",
        "{nop.n 0,0,16}\n{movi 8,0,0}",
    ) + "\nabort:\n{sabort 0,0,0}\n{halt 0,0,0}";
    result(&safe).unwrap();
    let early = safe.replace(
        "{nop.n 0,0,14}\n{mov 11,10,0}",
        "{mov 11,10,0}\n{nop.n 0,0,14}",
    );
    match result(&early) {
        Err(err) => assert!(err.to_string().contains("register readiness"), "{err}"),
        Ok(_) => panic!("a possible successful alias check hid an early read"),
    }
    let published = safe
        .replace(
            "{chk.a 8,@recovery}\n{mul",
            "{nop.n 0,0,15}\n{chk.a 8,@recovery}\n{mul",
        )
        .replace("{nop.n 0,0,14}\n{mov 11,10,0}", "{mov 11,10,0}");
    result(&published).unwrap();
}

#[test]
fn predicated_store_keeps_the_unwritten_alias_alternative() {
    let safe = chain(
        "{ld.a 8,1,0}",
        "{chk.a 8,@recovery}\n{ldg.async 0,0,0}\n{ldg.wait 9,0,0}\n{cmp.eq 4,9,0}\n{(p4) st.lsd 0,1,0}\n{chk.a 8,@recovery}",
        "{mul 10,0,0}\n{nop.n 0,0,2}\n{mov 11,10,0}",
        "{movi 8,0,0}",
    );
    result(&safe).unwrap();
    let early = safe.replace("{nop.n 0,0,2}\n{mov 11,10,0}", "{mov 11,10,0}");
    match result(&early) {
        Err(err) => assert!(err.to_string().contains("register readiness"), "{err}"),
        Ok(_) => panic!("the false store guard hid an early read"),
    }
}

#[test]
fn inbound_dma_keeps_the_alias_until_the_consuming_wait_publishes() {
    let safe = chain(
        "{ld.a 8,1,0}",
        "{chk.a 8,@stop}\n{movi 3,0,8}\n{dma.get 1,0,3 [0]}\n{chk.a 8,@recovery}",
        "{mul 10,0,0}\n{nop.n 0,0,2}\n{mov 11,10,0}\n{dma.wait 0,0,0}",
        "{dma.wait 0,0,0}\n{movi 8,0,0}",
    ) + "\nstop:\n{halt 0,0,0}";
    result(&safe).unwrap();
    let early = safe.replace("{nop.n 0,0,2}\n{mov 11,10,0}", "{mov 11,10,0}");
    match result(&early) {
        Err(err) => assert!(err.to_string().contains("register readiness"), "{err}"),
        Ok(_) => panic!("an inbound reservation hid an early read before publication"),
    }
    let published = safe.replace(
        "{mov 11,10,0}\n{dma.wait 0,0,0}",
        "{mov 11,10,0}\n{dma.wait 0,0,0}\n{chk.a 8,@stop}\n{mul 10,0,0}\n{mov 11,10,0}",
    );
    result(&published).unwrap();
}

#[test]
fn ordered_forwarding_matches_independent_byte_arrays() {
    let mut seed = 0x535342u64;
    let mut cases = 0;
    for count in 0..=4 {
        for _ in 0..64 {
            let mut bank = BankFacts::reset(true);
            let mut bytes = [0u8; 32];
            let words: BTreeMap<_, _> = (0..4).map(|n| (n * 8, 0)).collect();
            for _ in 0..count {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let address = (seed as usize) % 25;
                let data = seed.rotate_left(19);
                bank.resources.stores.push(Footprint {
                    space: Space::Local(0),
                    starts: domain::WordRange::constant(address as u64),
                    bytes: 8,
                    write: true,
                    affine: None,
                });
                bank.resources.store_values.push(Value::constant(data));
                bytes[address..address + 8].copy_from_slice(&data.to_le_bytes());
            }
            for width in [1, 2, 4, 8] {
                for address in 0..=32 - width {
                    let f = Footprint {
                        space: Space::Local(0),
                        starts: domain::WordRange::constant(address as u64),
                        bytes: width as u64,
                        write: false,
                        affine: None,
                    };
                    let value = forwarding::load(&[f], &bank, Some(&words));
                    let mut expected = 0u64;
                    for n in 0..width {
                        expected |= (bytes[address + n] as u64) << (8 * n);
                    }
                    assert_eq!(value.range.singleton(), Some(expected));
                    cases += 1;
                }
            }
        }
    }
    println!("V1_BE_SSB_ORACLE cases={cases}");
}
#[test]
fn production_store_values_are_checked_and_forwarded() {
    let body =
        "{movi 8,0,7}\n{st.s 8,0,0}\n{ld.lsd 9,0,0}\n{nop.n 0,0,2}\n{sabort 0,0,0}\n{halt 0,0,0}";
    let (image, cert) = graph(body);
    let terminal: Vec<_> = cert
        .facts
        .values()
        .filter(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
        .collect();
    assert!(!terminal.is_empty());
    assert!(
        terminal
            .iter()
            .all(|s| s.contexts[&ID].bank.r(9).range.singleton() == Some(7))
    );
    let mut forged = cert.clone();
    for s in forged.facts.values_mut() {
        if let Some(v) = s
            .contexts
            .get_mut(&ID)
            .unwrap()
            .bank
            .resources
            .store_values
            .first_mut()
        {
            v.range = domain::WordRange::constant(6);
        }
    }
    assert!(recheck(&image, &forged).is_err());
    println!("V1_BE_STORE_DATA positives=1 forged_rejections=1");
}
#[test]
fn act_capacity_is_oldest_first_without_hidden_stalls() {
    let mut source = String::new();
    for r in 8..42 {
        source += &format!("{{ld.a {r},0,0}}\n");
    }
    source += "{nop.n 0,0,2}\n{halt 0,0,0}";
    let (_, cert) = graph(&source);
    for s in cert
        .facts
        .values()
        .filter(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
    {
        let act = &s.contexts[&ID].bank.resources.act;
        assert_eq!(act.len(), 32);
        assert_eq!(
            act.iter().map(|a| a.destination).collect::<Vec<_>>(),
            (10..42).collect::<Vec<_>>()
        );
        assert!(act.iter().all(|a| a.origin.is_some() && a.valid));
    }
    println!("V1_BE_ACT_CAPACITY inserted=34 retained=32");
}

#[test]
fn speculative_check_cannot_clear_a_new_same_bundle_result() {
    let source = "{movi 1,0,1}\n{ld.s 8,1,0;chk.s 8,@end}\n{nop.n 0,0,2}\nend:\n{halt 0,0,0}";
    let (_, cert) = graph(source);
    let terminal: Vec<_> = cert
        .facts
        .values()
        .filter(|state| matches!(state.contexts[&ID].execution, Execution::Halted))
        .collect();
    assert!(!terminal.is_empty());
    for state in terminal {
        let result = state.contexts[&ID].bank.r(8);
        assert!(result.poison);
        assert_eq!(result.range.singleton(), Some(0));
    }
}

#[test]
fn checked_load_can_reload_a_definitely_evicted_destination() {
    let mut source = String::new();
    for r in 8..41 {
        source += &format!("{{ld.a {r},0,0}}\n");
    }
    source += "{ld.c 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    result(&source).unwrap();
}

#[test]
fn commit_publishes_last_buffered_value_after_sixteen_cycles() {
    let source = "{movi 8,0,3}\n{st.lsd 8,0,0}\n{movi 8,0,7}\n{st.s 8,0,0}\n{movi 8,0,13}\n{st.s 8,0,0}\n{scommit 0,0,0}\n{nop.n 0,0,15}\n{ld.lsd 9,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    let (_, cert) = graph(source);
    let mut saw_commit = false;
    let mut saw_halt = false;
    for state in cert.facts.values() {
        let c = &state.contexts[&ID];
        if c.bank.resources.commit_remaining != 0 {
            assert_eq!(state.cores[0].words.get(&0), Some(&3));
            saw_commit = true;
        }
        if matches!(c.execution, Execution::Halted) {
            assert_eq!(c.bank.r(9).range.singleton(), Some(13));
            assert_eq!(state.cores[0].words.get(&0), Some(&13));
            saw_halt = true;
        }
    }
    assert!(saw_commit && saw_halt);
}

#[test]
fn gather_broadcast_offsets_are_checked_without_wrapping_the_base() {
    let valid = "{movi 1,0,4}\n{vbcast 8,1,0 [3]}\n{vgather 9,0,8}\n{nop.n 0,0,4}\n{halt 0,0,0}";
    let (_, cert) = graph(valid);
    assert!(
        cert.facts
            .values()
            .all(|s| s.contexts[&ID].suspended.is_none())
    );
    let invalid = valid.replace("{vgather 9,0,8}", "{movi 2,0,63}\n{vgather 9,2,8}");
    let (_, cert) = graph(&invalid);
    assert!(cert.facts.values().any(|s| {
        s.contexts[&ID]
            .suspended
            .as_ref()
            .is_some_and(|u| u.cause == crate::v1::diagnostic::Cause::Data)
    }));
    assert!(
        cert.facts
            .values()
            .all(|s| !matches!(s.contexts[&ID].execution, Execution::Halted))
    );
}
fn annotated(source: &str, proofs: &[u8]) -> VerificationResult<CheckedReport> {
    annotated_deployment(source, proofs, None)
}
fn annotated_deployment(
    source: &str,
    proofs: &[u8],
    deployment: Option<&[u8]>,
) -> VerificationResult<CheckedReport> {
    let profile = MachineProfile::reference();
    let words = crate::v1::assembly::assemble(source, Default::default()).unwrap();
    let file = fixture::analysis_image(
        &words,
        &crate::v1::metadata::parse_json(proofs).unwrap().canonical(),
        deployment,
        &profile,
    );
    let image = InspectedImage::parse(&file, &profile).unwrap();
    analyze_v1(&image, &profile, &Default::default())
}
#[test]
fn signed_predicate_logic_and_stale_conditions_are_asserted_independently() {
    let prefix = "{ld.lsd 1,0,0}\n{nop.n 0,0,2}\n{movi 4,0,16}\n{cmp.ge 2,1,0}\n{cmp.ltu 4,1,4}\n{pand 6,2,4}\n{(p6) br @valid}\n{halt 0,0,0}\nvalid:\n{halt 0,0,0}";
    let words = crate::v1::assembly::assemble(prefix, Default::default()).unwrap();
    let pc = words.len() - 1;
    let proof = format!(
        "[{{\"kind\":\"range\",\"pc\":{pc},\"register\":1,\"min\":0,\"max\":15,\"stride\":1}}]"
    );
    annotated(prefix, proof.as_bytes()).unwrap();
    assert!(annotated(prefix, proof.replace("\"max\":15", "\"max\":14").as_bytes()).is_err());
    // Rewriting an operand destroys both direct and composite provenance.
    let stale = prefix.replace("{(p6) br", "{movi 1,0,19}\n{(p6) br");
    let proof = proof.replace(&format!("\"pc\":{pc}"), &format!("\"pc\":{}", pc + 1));
    assert!(annotated(&stale, proof.as_bytes()).is_err());
    println!("V1_BE_PREDICATES positives=1 forged_rejections=2");
}
#[test]
fn natural_scalar_loop_annotations_prove_updates_limits_and_nonwrapping() {
    let mut positives = 0;
    let mut rejections = 0;
    for (start, step, limit, compare, bound) in [
        (0, 1, 5, "ltu", 4),
        (0, 2, 5, "ltu", 2),
        (5, -1, 0, "gtu", 4),
        (-5, 1, 0, "lt", 4),
        (5, -2, -2, "ge", 3),
    ] {
        let start_a = 0;
        let start_b = start as u64 & 63;
        let limit_a = 0;
        let limit_b = limit as u64 & 63;
        let encoded_step = step as u64 & 63;
        let source = format!(
            "{{movi 8,{start_a},{start_b}}}\n{{movi 9,{limit_a},{limit_b}}}\nloop:\n{{addi 8,8,{encoded_step}}}\n{{cmp.{compare} 2,8,9}}\n{{(p2) br @loop}}\n{{halt 0,0,0}}"
        );
        let proof = format!(
            "[{{\"kind\":\"loop_bound\",\"header\":2,\"latch\":4,\"max_backedges\":{bound}}}]"
        );
        annotated(&source, proof.as_bytes())
            .unwrap_or_else(|e| panic!("{start} {step} {limit} {compare}: {e}"));
        positives += 1;
        let bad = proof.replace(
            &format!("backedges\":{bound}"),
            &format!("backedges\":{}", bound - 1),
        );
        assert!(annotated(&source, bad.as_bytes()).is_err());
        rejections += 1;
    }
    // A wrapping increment is not a monotone mathematical induction.
    let wrap = "{movi 8,0,63}\n{movi 9,0,3}\nloop:\n{addi 8,8,1}\n{cmp.ltu 2,8,9}\n{(p2) br @loop}\n{halt 0,0,0}";
    assert!(
        annotated(
            wrap,
            br#"[{"kind":"loop_bound","header":2,"latch":4,"max_backedges":4}]"#
        )
        .is_err()
    );
    rejections += 1;
    println!("V1_BE_SCALAR_LOOPS positives={positives} rejections={rejections}");
}
#[test]
fn counted_nested_preservation_has_a_checked_flow_bound() {
    let body = "{movi 1,0,2}\n{lc.set 0,1,0}\nouter:\n{lc.get 8,0,0}\n{st.lsd 8,0,0}\n{movi 1,0,1}\n{lc.set 0,1,0}\ninner:\n{addi 9,9,1}\n{br.cloop @inner}\n{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{lc.set 0,8,0}\n{br.cloop @outer}\n{halt 0,0,0}";
    annotated(
        body,
        br#"[{"kind":"loop_bound","header":2,"latch":11,"max_backedges":2}]"#,
    )
    .unwrap();
    assert!(
        annotated(
            body,
            br#"[{"kind":"loop_bound","header":2,"latch":11,"max_backedges":1}]"#
        )
        .is_err()
    );
    let reset = body.replace("{lc.set 0,8,0}", "{lc.set 0,1,0}");
    assert!(
        annotated(
            &reset,
            br#"[{"kind":"loop_bound","header":2,"latch":11,"max_backedges":2}]"#
        )
        .is_err()
    );
    println!("V1_BE_NESTED_LOOPS positives=1 rejections=2");
}
#[test]
fn scaled_hoists_keep_captured_addresses_when_pointer_registers_change() {
    let source = "{ld.lsd 1,0,0}\n{nop.n 0,0,2}\n{movi 4,0,7}\n{and 1,1,4}\n{movi 4,0,8}\n{mul 3,1,4}\n{nop.n 0,0,2}\n{ld.s 8,3,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,1,4}\n{(p3) br @recovery}\n{chk.s 8,@recovery}\n{st.lsd 8,0,0}\n{halt 0,0,0}\nrecovery:\n{movi 8,0,0}\n{halt 0,0,0}";
    result(source).unwrap();
    let changed = source.replace("{cmp.ltu", "{movi 3,0,0}\n{cmp.ltu");
    result(&changed).unwrap();
    let forged = source.replace("{cmp.ltu", "{movi 1,0,0}\n{cmp.ltu");
    assert!(result(&forged).is_err());
    let proof = br#"[{"kind":"speculation","load_pc":7,"check_pc":11,"bounds_pc":9}]"#;
    annotated(source, proof).unwrap();
    assert!(
        annotated(
            source,
            &String::from_utf8(proof.to_vec())
                .unwrap()
                .replace("bounds_pc\":9", "bounds_pc\":3")
                .into_bytes()
        )
        .is_err()
    );
    for copy in [
        "{bset 1,1,0}\n{bget 6,1,0}",
        "{lc.set 0,1,0}\n{lc.get 6,0,0}",
    ] {
        result(&source.replace("{mul 3,1,4}", &format!("{copy}\n{{mul 3,6,4}}"))).unwrap();
    }
    println!("V1_BE_SCALED_BOUNDS positives=5 forged_rejections=2");
}
#[test]
fn every_added_origin_fact_is_checked_against_predecessors() {
    let source = chain(
        "{ld.sa 8,1,0}",
        "{chk.a 8,@recovery}",
        "{st.lsd 8,0,0}",
        "{movi 8,0,0}",
    );
    let (image, cert) = graph(&source);
    let mut rejected = 0;
    for mutation in 0..9 {
        let mut forged = cert.clone();
        for state in forged.facts.values_mut() {
            let bank = &mut state.contexts.get_mut(&ID).unwrap().bank;
            if let Some((_, o)) = bank
                .resources
                .speculation
                .first_key_value()
                .map(|(id, o)| (*id, o.clone()))
            {
                let origin = bank.resources.speculation.values_mut().next().unwrap();
                match mutation {
                    0 => origin.slot = 7,
                    1 => origin.alias = false,
                    2 => origin.destination = 9,
                    3 => origin.checked = true,
                    4 => origin.bounded = true,
                    5 => {
                        origin.bounds.insert(4);
                    }
                    6 => {
                        origin.checks.insert(6);
                    }
                    7 => origin.footprint.bytes = 1,
                    _ => {
                        if let Some(a) = bank.resources.act.first_mut() {
                            a.origin = Some(9999);
                        } else {
                            continue;
                        }
                    }
                }
                let _ = o;
            }
        }
        assert!(
            recheck(&image, &forged).is_err(),
            "forged component {mutation}"
        );
        rejected += 1;
    }
    println!("V1_BE_CERTIFICATES forged_rejections={rejected}");
}
#[test]
fn literal_certificates_validate_range_claims_without_inference() {
    for claim in [0, 1] {
        let p = MachineProfile::reference();
        let words = crate::v1::assembly::assemble("{halt 0,0,0}", Default::default()).unwrap();
        let proof=crate::v1::metadata::parse_json(format!("[{{\"kind\":\"range\",\"pc\":0,\"register\":8,\"min\":{claim},\"max\":{claim},\"stride\":1}}]").as_bytes()).unwrap().canonical();
        let file = fixture::analysis_image(&words, &proof, None, &p);
        let image = InspectedImage::parse(&file, &p).unwrap();
        let input = AnalysisInputs::new(&image, &p).unwrap();
        let root = AnalysisState::bootstrap(&input).unwrap();
        let mut idle = root.clone();
        idle.stage = Stage::Advance;
        let mut fixed = idle.clone();
        fixed.phase = 1;
        fixed.stage = Stage::Fixed;
        let mut ready = fixed.clone();
        ready.stage = Stage::Issue(0);
        ready.contexts.get_mut(&ID).unwrap().execution = Execution::Running;
        let mut halted = ready.clone();
        halted.stage = Stage::Advance;
        halted.contexts.get_mut(&ID).unwrap().execution = Execution::Halted;
        halted.cores[0].owner = None;
        halted.cores[0].cursor = 1;
        let cert = Certificate {
            facts: [root, idle, fixed, ready, halted]
                .into_iter()
                .map(|s| (s.key(), s))
                .collect(),
        };
        let mut budget = Budget::new(&Default::default()).unwrap();
        let checked = checker::check(&cert, &input, &mut budget, &mut Names::default()).unwrap();
        let env = memory::Environment {
            context: ID,
            deployment: input.deployment(),
            profile: &p,
            proofs: input.proofs(),
            code_regions: None,
            local_words: None,
            ownership: None,
            control_reads: None,
        };
        let result = proofs::validate(&checked, ID, &input, &env, &mut budget);
        assert_eq!(result.is_ok(), claim == 0);
    }
    println!("V1_BE_LITERAL_PROOFS positives=1 forged_rejections=1 inference_used=false");
}
#[test]
fn independent_act_histories_include_replacements_eviction_and_byte_overlap() {
    let mut cases = 0;
    for seed in 0..8u64 {
        let mut random = seed + 1;
        let mut expected: Vec<(u8, u64, bool)> = vec![];
        let mut source = String::from("{movi 2,0,0 [1]}\n");
        for _ in 0..40 {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            let destination = 8 + (random % 40) as u8;
            let address = ((random >> 8) % 8) * 8;
            source += &format!(
                "{{movi 1,0,{}}}\n{{ld.a {destination},1,0}}\n{{nop.n 0,0,2}}\n{{cmp.ltu 2,1,2}}\n{{chk.a {destination},@recovery}}\n",
                address & 63
            );
            // Addresses32..63 use signed-six-bit movi, so materialize positives with an extension.
            if address >= 32 {
                source = source.replacen(
                    &format!("{{movi 1,0,{}}}", address & 63),
                    &format!("{{movi 1,0,{} [0]}}", address & 63),
                    1,
                );
            }
            expected.retain(|(r, _, _)| *r != destination);
            expected.push((destination, address, true));
            if expected.len() > 32 {
                expected.remove(0);
            }
        }
        let byte = (seed * 7) % 64;
        source += &format!("{{st.lsb 0,0,0 [0,{byte}]}}\n{{halt 0,0,0}}\nrecovery:\n");
        for r in 8..48 {
            source += &format!("{{movi {r},0,0}}\n");
        }
        source += "{halt 0,0,0}";
        for (_, address, valid) in &mut expected {
            if *address <= byte && byte < *address + 8 {
                *valid = false;
            }
        }
        let (_, cert) = graph(&source);
        let mut compared = false;
        for state in cert.facts.values().filter(|s| {
            matches!(s.contexts[&ID].execution, Execution::Halted)
                && !s.contexts[&ID].bank.resources.act.is_empty()
        }) {
            let actual: Vec<_> = state.contexts[&ID]
                .bank
                .resources
                .act
                .iter()
                .map(|a| {
                    (
                        a.destination,
                        a.footprint.starts.singleton().unwrap(),
                        a.valid,
                    )
                })
                .collect();
            assert_eq!(actual, expected);
            compared = true;
        }
        assert!(compared);
        cases += 1;
    }
    println!("V1_BE_ACT_ORACLE histories={cases} insertions_per_history=40");
}
#[test]
fn checked_origins_and_act_survive_fault_drain_in_all_modes() {
    for mode in 0..4 {
        let source = chain(
            "{ld.a 8,1,0}",
            "{chk.a 8,@recovery}",
            "{movi 5,0,1}\n{ld.lsd 9,5,0}",
            "{movi 8,0,0}",
        );
        let image = fixture::state_model_image(&source, mode, false, 600);
        let p = MachineProfile::reference();
        let inputs = AnalysisInputs::new(&image, &p).unwrap();
        let mut budget = Budget::new(&Default::default()).unwrap();
        let mut names = Names::default();
        let cert = infer(&inputs, &mut budget, &mut names).unwrap();
        checker::check(&cert, &inputs, &mut budget, &mut names).unwrap();
        assert!(
            cert.facts
                .values()
                .any(|s| s.contexts[&ID].suspended.as_ref().is_some_and(|u| u
                    .bank
                    .resources
                    .act
                    .iter()
                    .any(|a| a.origin.is_some() && a.valid)
                    && u.bank
                        .resources
                        .speculation
                        .values()
                        .any(|o| o.alias && o.checked && o.bounded)))
        );
    }
    println!("V1_BE_FAULT_RETENTION modes=4");
}
#[test]
fn counted_calls_preserve_the_outer_counter_and_asserted_bound() {
    let source = "{movi 1,0,2}\n{lc.set 0,1,0}\nouter:\n{lc.get 8,0,0}\n{st.lsd 8,0,0}\n{br.call @callee}\n{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{lc.set 0,8,0}\n{br.cloop @outer}\n{halt 0,0,0}\ncallee:\n{movi 1,0,1}\n{lc.set 0,1,0}\n{br.ret 0,0,0}";
    annotated(
        source,
        br#"[{"kind":"loop_bound","header":2,"latch":8,"max_backedges":2}]"#,
    )
    .unwrap();
    assert!(
        annotated(
            source,
            br#"[{"kind":"loop_bound","header":2,"latch":8,"max_backedges":1}]"#
        )
        .is_err()
    );
    println!("V1_BE_CALL_LOOPS positives=1 forged_rejections=1");
}
#[test]
fn ldc_keeps_a_matching_age_and_reloads_after_definite_invalidation() {
    let matched = chain(
        "{ld.a 8,1,0}",
        "{chk.a 8,@recovery}\n{ld.c 8,1,0}\n{nop.n 0,0,2}",
        "{st.lsd 8,0,0 [0,8]}",
        "{movi 8,0,0}",
    );
    result(&matched).unwrap();
    let reload = chain(
        "{ld.a 8,1,0}",
        "{chk.a 8,@recovery}\n{st.lsb 0,1,0}\n{ld.c 8,1,0}\n{nop.n 0,0,2}",
        "{st.lsd 8,0,0 [0,8]}",
        "{movi 8,0,0}",
    );
    result(&reload).unwrap();
    let changed = matched.replace("{ld.c 8,1,0}", "{ld.c 8,1,0 [0,8]}");
    result(&changed).unwrap();
    let bundled = "{movi 1,0,0}\n{movi 2,0,16}\n{movi 3,0,8}\n{ld.a 7,3,0;ld.a 8,1,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,3,2}\n{chk.a 7,@recovery}\n{chk.a 8,@recovery}\n{mov 10,7,0}\n{ld.c 8,1,0;mov 7,0,0}\n{nop.n 0,0,2}\n{st.lsd 10,0,0 [0,16]}\n{halt 0,0,0}\nrecovery:\n{movi 7,0,0}\n{movi 8,0,0}\n{movi 10,0,0}\n{halt 0,0,0}";
    assert!(
        result(bundled).is_err(),
        "ld.c must not revive the unrelated overwritten origin"
    );
    result(&bundled.replace("ld.c 8,1,0;mov 7", "ld.c 8,1,0;mov 11")).unwrap();
    println!("V1_BE_LDC positives=4 stale_bundle_rejections=1");
}
#[test]
fn speculation_provenance_covers_scalar_float_vector_niche_and_control_banks() {
    let mut cases = 0;
    for operations in [
        "{add 10,8,0}",
        "{fadd 10,8,0 [1]}",
        "{vbcast 8,8,0 [0]}\n{vext 10,8,0 [0]}",
        "{crc32c 10,8,0}",
        "{varint.elen 10,8,0}",
        "{bset 1,8,0}\n{bget 10,1,0}",
        "{lc.set 0,8,0}\n{lc.get 10,0,0}",
        "{cmp.eq 2,8,0}\n{sel 10,0,0 [2]}",
    ] {
        let source = format!(
            "{{ld.s 8,0,0}}\n{{nop.n 0,0,16}}\n{operations}\n{{nop.n 0,0,16}}\n{{st.lsd 10,0,0}}\n{{halt 0,0,0}}"
        );
        let e = result(&source).unwrap_err().to_string();
        assert!(e.contains("speculat"), "{operations}: {e}");
        cases += 1;
    }
    let rotated = chain(
        "{ld.s 32,1,0}\n{nop.n 0,0,2}\n{movi 3,0,1}\n{mov.rs 4,3,0}",
        "{chk.s 63,@recovery}",
        "{st.lsd 63,0,0}",
        "{movi 63,0,0}",
    );
    result(&rotated).unwrap();
    assert!(result(&rotated.replace("chk.s 63", "chk.s 32")).is_err());
    println!("V1_BE_DEPENDENCIES families={cases} rotated_positives=1 rotated_rejections=1");
}
#[test]
fn disjoint_assertions_use_full_joint_geometry_and_known_lists() {
    let mut cases = 0;
    for (prefix, bundle, suffix) in [
        (
            "",
            "{ld.lsd 8,0,0;ld.lsd 9,0,0 [0,8]}",
            "{nop.n 0,0,2}\n{halt 0,0,0}",
        ),
        (
            "",
            "{vld 8,0,0;ld.lsd 9,0,0 [0,32]}",
            "{nop.n 0,0,16}\n{halt 0,0,0}",
        ),
        (
            "",
            "{vgather 8,0,0;ld.lsd 9,0,0 [0,32]}",
            "{nop.n 0,0,16}\n{halt 0,0,0}",
        ),
        (
            "",
            "{st.s 0,0,0;ld.lsd 8,0,0 [0,8]}",
            "{sabort 0,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        ),
        (
            "{movi 1,0,16}\n{movi 2,0,8}\n{movi 3,0,32 [0]}\n",
            "{dma.put 0,1,2 [0];dma.put 3,0,2 [1]}",
            "{dma.wait 0,0,0}\n{dma.wait 1,0,0}\n{halt 0,0,0}",
        ),
        (
            "{st.lsd 0,0,0}\n{movi 1,0,16}\n{movi 2,0,1}\n{movi 4,0,8}\n",
            "{dma.gather 1,0,2 [0x20];ld.lsd 8,0,0 [0,32]}",
            "{dma.wait 0,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        ),
        (
            "{movi 1,0,16}\n{movi 2,0,2}\n{movi 3,0,8}\n{movi 4,0,56}\n{movi 5,0,8}\n",
            "{dma.get2d 1,5,2 [0x818];ld.lsd 8,0,0}",
            "{dma.wait 0,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        ),
    ] {
        let pc = crate::v1::assembly::assemble(prefix, Default::default())
            .unwrap()
            .len();
        let proof =
            format!("[{{\"kind\":\"disjoint\",\"pc\":{pc},\"left_slot\":0,\"right_slot\":1}}]");
        annotated(&format!("{prefix}{bundle}\n{suffix}"), proof.as_bytes())
            .unwrap_or_else(|e| panic!("{bundle}: {e}"));
        cases += 1;
    }
    assert!(
        annotated(
            "{ld.lsd 8,0,0;ld.lsd 9,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
            br#"[{"kind":"disjoint","pc":0,"left_slot":0,"right_slot":1}]"#
        )
        .is_err()
    );
    println!("V1_BE_DISJOINT positives={cases} false_read_claim_rejections=1");
}
#[test]
fn nominal_generations_reach_a_loop_fixed_point_and_excess_live_origins_reject() {
    let stable = "{movi 1,0,0}\n{movi 2,0,16}\nloop:\n{ld.s 8,1,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,1,2}\n{chk.s 8,@recovery}\n{st.lsd 8,0,0 [0,8]}\n{movi 8,0,0}\n{br @loop}\nrecovery:\n{movi 8,0,0}\n{halt 0,0,0}";
    let (_, cert) = graph(stable);
    assert!(cert.facts.len() < 1000);
    assert!(
        cert.facts
            .values()
            .all(|s| s.contexts[&ID].bank.resources.speculation.len() <= 1)
    );
    let excess = "loop:\n{ld.s 8,0,0}\n{nop.n 0,0,2}\n{add 9,9,8}\n{br @loop}";
    let e = result(excess).unwrap_err().to_string();
    assert!(
        e.contains("growth") || e.contains("memory") || e.contains("budget"),
        "{e}"
    );
    println!("V1_BE_ORIGIN_LOOPS fixed_points=1 exhaustion_rejections=1");
}
#[test]
fn checked_join_paths_must_all_validate_the_hoisted_chain() {
    let source = "{ld.lsd 5,0,0}\n{nop.n 0,0,2}\n{movi 1,0,0}\n{movi 2,0,16}\n{ld.s 8,1,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,1,2}\n{cmp.ne 4,5,0}\n{(p4) br @right}\n{chk.s 8,@recovery}\n{br @join}\nright:\n{chk.s 8,@recovery}\njoin:\n{st.lsd 8,0,0 [0,8]}\n{halt 0,0,0}\nrecovery:\n{movi 8,0,0}\n{halt 0,0,0}";
    result(source).unwrap();
    assert!(
        result(&source.replace("right:\n{chk.s 8,@recovery}", "right:\n{nop.n 0,0,1}")).is_err()
    );
    println!("V1_BE_JOINS positives=1 bypass_rejections=1");
}
#[test]
fn range_claims_cover_signed_edges_and_scaled_congruences() {
    let scaled = "{ld.lsd 1,0,0}\n{nop.n 0,0,2}\n{movi 4,0,7}\n{and 1,1,4}\n{movi 4,0,8}\n{mul 3,1,4}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    let proof = br#"[{"kind":"range","pc":7,"register":3,"min":0,"max":56,"stride":8}]"#;
    annotated(scaled, proof).unwrap();
    assert!(
        annotated(
            scaled,
            &String::from_utf8(proof.to_vec())
                .unwrap()
                .replace("stride\":8", "stride\":16")
                .into_bytes()
        )
        .is_err()
    );
    let signed = "{ld.lsd 1,0,0}\n{nop.n 0,0,2}\n{cmp.lt 2,1,0}\n{(p3) br @other}\n{halt 0,0,0}\nother:\n{halt 0,0,0}";
    let proof = format!(
        "[{{\"kind\":\"range\",\"pc\":4,\"register\":1,\"min\":{},\"max\":{},\"stride\":1}}]",
        1u64 << 63,
        u64::MAX
    );
    annotated(signed, proof.as_bytes()).unwrap();
    println!("V1_BE_RANGES positives=2 congruence_rejections=1");
}
#[test]
fn cache_fill_disjointness_uses_the_configured_private_frame() {
    let source = "{movi 1,0,0 [0x40]}\n{movi 2,0,6 [0x20]}\n{sc.cfg 0,1,2}\n{sc.fill 0,0,0 [0];ld.lsd 8,0,0 [0,16]}\n{dma.wait 0,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    let deployment=crate::v1::metadata::parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":4096,"bytes":64,"core":0,"kind":"cache","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap().canonical();
    annotated_deployment(
        source,
        br#"[{"kind":"disjoint","pc":5,"left_slot":0,"right_slot":1}]"#,
        Some(&deployment),
    )
    .unwrap();
    println!("V1_BE_CACHE_PROOF positives=1");
}

#[test]
fn unused_range_claims_on_unreachable_code_are_rejected_after_structural_inspection() {
    let proof = br#"[{"kind":"range","pc":1,"register":8,"min":0,"max":0,"stride":1}]"#;
    let live = "{nop.n 0,0,1}\n{nop.n 0,0,1}\nend:\n{halt 0,0,0}";
    annotated(live, proof).unwrap();
    let dead = live.replacen("{nop.n 0,0,1}", "{br @end}", 1);
    let error = annotated(&dead, proof).unwrap_err();
    assert_eq!(error.obligation, "annotation reachability");
}

#[test]
fn pc_only_speculation_claim_cannot_choose_one_of_two_loads() {
    let body = "{movi 1,0,0}\n{movi 2,0,16}\n{ld.s 8,1,0; ld.s 9,1,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,1,2}\n{(p3) br @recovery}\n{chk.s 8,@recovery}\n{halt 0,0,0}\nrecovery:\n{movi 8,0,0}\n{halt 0,0,0}";
    annotated(body, b"[]").unwrap();
    let proof = br#"[{"kind":"speculation","load_pc":2,"check_pc":7,"bounds_pc":5}]"#;
    annotated(&body.replace("ld.s 9,1,0", "movi 9,0,0"), proof).unwrap();
    assert_eq!(
        annotated(body, proof).unwrap_err().obligation,
        "speculation annotation"
    );
}

#[test]
fn rotated_vector_provenance_reaches_the_saved_counter_without_laundering() {
    let body = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{ld.s 8,0,0}\n{nop.n 0,0,2}\n{vbcast 16,8,0 [0]}\n{movi 3,0,1}\n{mov.rs 4,3,0}\n{vext 10,31,0 [0]}\n{nop.n 0,0,4}\n{lc.set 0,10,0}\norigin:\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{halt 0,0,0}";
    let p = MachineProfile::reference();
    let image = fixture::state_model_image(body, 0, true, 5);
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let cert = infer(&input, &mut budget, &mut names).unwrap();
    let checked = checker::check(&cert, &input, &mut budget, &mut names).unwrap();
    assert!(checked.joint().any(|s| {
        let c = &s.contexts[&ID];
        c.entry == EntryKind::HandlerAfterDrain
            && c.suspended.as_ref().is_some_and(|u| {
                let r = &u.bank.registers;
                r.rrb == 1
                    && r.vector[16].dependencies.len() == 1
                    && r.vector[16].dependencies == r.scalar[10].dependencies
                    && r.scalar[10].dependencies == r.lc.dependencies
                    && c.bank.registers.lc.dependencies.is_empty()
            })
    }));
    let mut forged = cert.clone();
    for s in forged.facts.values_mut() {
        if let Some(u) = s.contexts.get_mut(&ID).unwrap().suspended.as_mut() {
            u.bank.registers.vector[16].dependencies.clear();
        }
    }
    assert!(recheck(&image, &forged).is_err());
    let early = fixture::state_model_image(
        &body.replace("origin:\n", "origin:\n{br.cloop @origin}\n"),
        0,
        true,
        5,
    );
    let error = analyze_state_model(
        &AnalysisInputs::new(&early, &p).unwrap(),
        &Default::default(),
    )
    .unwrap_err();
    assert_eq!(error.obligation, "speculative control");
}

#[test]
fn single_predicate_reduction_keeps_the_old_speculative_dependency() {
    // OR with false preserves p2, which still depends on the unvalidated load.
    let source = "{ld.s 8,0,0}\n{nop.n 0,0,2}\n{cmp.eq 2,8,0}\n{cmp.ne 2,0,0 [3]}\n{(p2) br @done}\ndone:\n{halt 0,0,0}";
    assert_eq!(
        result(source).unwrap_err().obligation,
        "speculative control"
    );
}

#[test]
fn complementary_guards_do_not_legalize_mixed_predicate_reductions() {
    let source = "{cmp.eq 2,0,0}\n{(p2) cmp.eq 4,0,0 [2]; (p3) cmp.ne 4,0,0}\n{halt 0,0,0}";
    assert_eq!(
        result(source).unwrap_err().obligation,
        "predicate reduction"
    );
}

#[test]
fn tbit_immediate_and_false_unc_compare_do_not_read_unused_speculation() {
    for compare in [
        "{tbit 2,0,8}\n{(p3) br @done}",
        "{(p1) cmp.eq 2,8,0 [1]}\n{pnot 4,2,0}\n{(p4) br @done}",
    ] {
        let source = format!("{{ld.s 8,0,0}}\n{{nop.n 0,0,2}}\n{compare}\ndone:\n{{halt 0,0,0}}");
        assert!(result(&source).is_ok(), "{compare}");
    }
}
