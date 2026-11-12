//! Independent physical-way traces challenge the production cache proof domain.
use super::{
    analysis::{Budget, Certificate, infer},
    checker::check,
    inputs::AnalysisInputs,
    kernel,
    request::Names,
    tests::fixture,
    *,
};
use crate::v1::{assembly, deployment::ContextId, image::InspectedImage, profile::MachineProfile};
use std::collections::BTreeSet;
const ID: ContextId = ContextId { core: 0, thread: 0 };
fn image(source: &str) -> InspectedImage {
    let p = MachineProfile::reference();
    let deployment=crate::v1::metadata::parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":4096,"bytes":256,"core":0,"kind":"cache","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap().canonical();
    let words = assembly::assemble(source, Default::default()).unwrap();
    InspectedImage::parse(
        &fixture::analysis_image(&words, b"[]", Some(&deployment), &p),
        &p,
    )
    .unwrap()
}
fn setup(ways: u8) -> String {
    let cfg = 0x806 | ((ways as u64 - 1) << 8);
    format!(
        "{{movi 1,0,0 [64]}}\n{{movi 2,0,6 [{}]}}\n{{sc.cfg 0,1,2}}\n",
        cfg >> 6
    )
}
fn graph(image: &InspectedImage) -> Certificate {
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(image, &p).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let c = infer(&input, &mut budget, &mut names).unwrap();
    check(&c, &input, &mut budget, &mut names).unwrap();
    c
}
fn fill(source: &mut String, line: u64) -> usize {
    source.push_str(&format!(
        "{{movi 3,0,0 [{line}]}}\n{{sc.fill 0,3,0 [0]}}\n{{dma.wait 0,0,0}}\n"
    ));
    let pc = assembly::assemble(source, Default::default())
        .unwrap()
        .len();
    source.push_str("{nop.n 0,0,1}\n");
    pc
}
#[test]
fn invalid_ways_preserve_old_residents_and_multiway_pin_exclusion() {
    let p = MachineProfile::reference();
    for ways in 2..=4 {
        let mut source = setup(ways);
        fill(&mut source, 0);
        fill(&mut source, 1);
        source.push_str("{sc.pin 0,0,0}\n{halt 0,0,0}");
        assert!(
            analyze_v1(&image(&source), &p, &Default::default()).is_ok(),
            "lost resident in {ways}-way cache"
        );
        let bad = source.replace("{halt 0,0,0}", "{sc.pin 0,3,0}\n{halt 0,0,0}");
        assert!(
            analyze_v1(&image(&bad), &p, &Default::default())
                .unwrap_err()
                .detail
                .contains("pinned")
        );
    }
    let mut source = setup(1);
    fill(&mut source, 0);
    source.push_str("{sc.pin 0,0,0}\n");
    fill(&mut source, 1);
    source.push_str("{halt 0,0,0}");
    assert!(
        analyze_v1(&image(&source), &p, &Default::default())
            .unwrap_err()
            .obligation
            .contains("cache victim")
    );
}
#[test]
fn physical_way_oracle_challenges_guaranteed_residents_and_occupancy_bounds() {
    // This concrete model uses physical ways and independent LRU/RR ordering,
    // unlike the verifier's guaranteed-tag and occupied-way upper bounds.
    let mut cases = 0;
    for ways in 1..=4u8 {
        let mut source = setup(ways);
        let mut markers = vec![];
        let lines = [0, 1, 2, 0];
        for line in lines {
            markers.push(fill(&mut source, line));
        }
        source.push_str("{halt 0,0,0}");
        let i = image(&source);
        let c = graph(&i);
        let p = MachineProfile::reference();
        let input = AnalysisInputs::new(&i, &p).unwrap();
        for lru in [false, true] {
            let mut slots = vec![None; ways as usize];
            let mut ages: Vec<_> = (0..ways as usize).collect();
            let mut rr = 0;
            for (line, pc) in lines.into_iter().zip(&markers) {
                if !slots.contains(&Some(line)) {
                    let victim = slots.iter().position(Option::is_none).unwrap_or(if lru {
                        ages[0]
                    } else {
                        rr
                    });
                    slots[victim] = Some(line);
                    rr = (victim + 1) % ways as usize;
                    ages.retain(|w| *w != victim);
                    ages.push(victim);
                }
                let actual: BTreeSet<_> = slots.iter().flatten().copied().collect();
                let mut covered = false;
                for s in c.facts.values().filter(|s| {
                    kernel::issuing_context(s, &input) == Some(ID) && s.contexts[&ID].pc == *pc
                }) {
                    let cache = s.contexts[&ID].bank.resources.cache.as_ref().unwrap();
                    assert!(
                        cache.resident.is_subset(&actual),
                        "invented resident for ways={ways},LRU={lru},line={line}"
                    );
                    assert!(cache.occupied.get(&0).copied().unwrap_or(0) as usize >= actual.len());
                    covered = true;
                }
                assert!(covered);
                cases += 1;
            }
        }
    }
    println!("V1_CACHE_WAY_ORACLE cases={cases}");
}
#[test]
fn occupancy_certificate_mutations_reject_and_weaker_bounds_include() {
    let mut source = setup(2);
    fill(&mut source, 0);
    fill(&mut source, 1);
    fill(&mut source, 2);
    source.push_str("{halt 0,0,0}");
    let i = image(&source);
    let c = graph(&i);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&i, &p).unwrap();
    let key = c
        .facts
        .iter()
        .find(|(_, s)| {
            s.contexts[&ID]
                .bank
                .resources
                .cache
                .as_ref()
                .is_some_and(|c| c.occupied.get(&0) == Some(&2) && c.resident.len() == 1)
        })
        .unwrap()
        .0;
    for mutation in 0..3 {
        let mut bad = c.clone();
        let cache = bad
            .facts
            .get_mut(key)
            .unwrap()
            .contexts
            .get_mut(&ID)
            .unwrap()
            .bank
            .resources
            .cache
            .as_mut()
            .unwrap();
        match mutation {
            0 => {
                cache.occupied.insert(0, 1);
            }
            1 => {
                cache.occupied.insert(0, 3);
            }
            _ => {
                cache.occupied.insert(1, 1);
            }
        }
        assert_ne!(
            super::contracts::encode::state(&c.facts[key])
                .unwrap()
                .canonical(),
            super::contracts::encode::state(&bad.facts[key])
                .unwrap()
                .canonical(),
            "canonical fact omitted occupied-way mutation {mutation}"
        );
        assert!(
            check(
                &bad,
                &input,
                &mut Budget::new(&Default::default()).unwrap(),
                &mut Names::default()
            )
            .is_err(),
            "accepted occupied-way mutation {mutation}"
        );
    }
    let a = c.facts[key].clone();
    let mut b = a.clone();
    let cache = b
        .contexts
        .get_mut(&ID)
        .unwrap()
        .bank
        .resources
        .cache
        .as_mut()
        .unwrap();
    cache.resident.clear(); // Forgetting guaranteed tags is a valid weakening.
    super::checker::inclusion(&a, &b, &mut Budget::new(&Default::default()).unwrap()).unwrap();
    println!("V1_CACHE_OCCUPANCY mutations=3");
}

#[test]
fn proven_cache_outcomes_preserve_miss_identity_and_do_not_dirty_absent_lines() {
    let p = MachineProfile::reference();
    for populated in [false, true] {
        let mut source = setup(2);
        if populated {
            fill(&mut source, 0);
        }
        source.push_str("{ld.a 8,0,0}\n{nop.n 0,0,3}\n{sc.ldd 8,0,2}\n{nop.n 0,0,4}\n{halt 0,0,0}");
        let i = image(&source);
        let cert = graph(&i);
        let input = AnalysisInputs::new(&i, &p).unwrap();
        let halt = *input.program().bundles().keys().last().unwrap();
        let mut seen = false;
        for s in cert.facts.values().filter(|s| {
            kernel::issuing_context(s, &input) == Some(ID) && s.contexts[&ID].pc == halt
        }) {
            let b = &s.contexts[&ID].bank;
            assert_eq!(
                b.registers.predicates[2].truth,
                if populated { 1 } else { 2 }
            );
            assert_eq!(
                b.resources
                    .act
                    .iter()
                    .any(|a| a.destination == 8 && a.valid),
                !populated
            );
            seen = true;
        }
        assert!(seen);
    }
    let source = setup(2) + "{sc.std 0,0,2}\n{nop.n 0,0,4}\n{sc.inv 0,0,0}\n{halt 0,0,0}";
    analyze_v1(&image(&source), &p, &Default::default()).unwrap();
    let mut source = setup(2);
    source.push_str("{movi 4,0,0 [8192,0]}\n{ld.s 8,4,0}\n{nop.n 0,0,3}\n{sc.ldd 8,0,2}\n{nop.n 0,0,4}\n{chk.s 8,@recovery}\n{halt 0,0,0}\nrecovery:\n{halt 0,0,0}");
    let i = image(&source);
    let cert = graph(&i);
    let input = AnalysisInputs::new(&i, &p).unwrap();
    let check = input
        .program()
        .bundles()
        .iter()
        .find(|(_, b)| b.instructions[0].opcode == crate::v1::Opcode::ChkS)
        .unwrap()
        .0;
    let paths: Vec<_> = cert
        .facts
        .values()
        .filter(|s| kernel::issuing_context(s, &input) == Some(ID) && s.contexts[&ID].pc == *check)
        .collect();
    assert!(
        !paths.is_empty()
            && paths
                .iter()
                .all(|s| s.contexts[&ID].bank.registers.scalar[8].poison)
    );
    println!("V1_CACHE_OUTCOMES cases=4");
}
#[test]
fn dirty_victim_writeback_and_failure_preserve_every_allowed_prefix() {
    use super::state::*;
    let mut cases = 0;
    for ways in 1..=4 {
        let mut source = setup(ways);
        for line in 0..ways {
            fill(&mut source, line as u64);
            source += "{sc.std 0,3,1}\n{nop.n 0,0,4}\n";
        }
        let start = assembly::assemble(&source, Default::default())
            .unwrap()
            .len();
        let end = fill(&mut source, ways as u64);
        source += "{sc.flush 0,0,0 [1]}\n{dma.wait 1,0,0}\n{sc.inv 0,3,0}\n{halt 0,0,0}";
        let image = image(&source);
        let c = graph(&image);
        let request = c
            .facts
            .values()
            .find_map(|s| {
                s.contexts[&ID].user_bank().resources.dma[0]
                    .as_ref()
                    .filter(|q| q.site > start && q.operation == crate::v1::Opcode::ScFill)
            })
            .unwrap();
        assert_eq!(request.extent.singleton(), Some(64));
        assert_eq!(request.work.max(), 128);
        for prefix in [0, 32, 64, 96, 128] {
            assert!(c.facts.values().any(|s| {
                s.contexts[&ID].user_bank().resources.dma[0]
                    .as_ref()
                    .is_some_and(|q| {
                        q.site == request.site
                            && q.status.may_error()
                            && q.progress.confirmed.contains(prefix)
                    })
            }));
            // Independent physical result: on error the old valid tag/data remain.
            // Confirmed victim writeback may clean it; retaining possible dirty is safe.
            assert!(
                c.facts
                    .values()
                    .any(|s| s.contexts[&ID].suspended.as_ref().is_some_and(|u| u
                        .bank
                        .resources
                        .dma[0]
                        .as_ref()
                        .is_some_and(|q| q.site == request.site
                            && q.status.may_error()
                            && q.progress.confirmed.contains(prefix))
                        && u.bank
                            .resources
                            .cache
                            .as_ref()
                            .is_some_and(
                                |cache| cache.resident.contains(&0) && cache.dirty.contains(&0)
                            )))
            );
            cases += 1;
        }
        assert!(c.facts.values().any(|s| {
            s.contexts[&ID].pc == end
                && matches!(
                    s.contexts[&ID].execution,
                    Execution::Running | Execution::Delay(_)
                )
                && s.contexts[&ID]
                    .bank
                    .resources
                    .cache
                    .as_ref()
                    .is_some_and(|cache| {
                        cache.resident.contains(&(ways as u64))
                            && (ways != 1 || cache.dirty.is_empty())
                    })
        }));
        assert!(
            c.facts
                .values()
                .any(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
        );
        // Keep the maximum external-work claim in the encoded contract.
        let state = c
            .facts
            .values()
            .find(|s| {
                s.contexts[&ID].user_bank().resources.dma[0]
                    .as_ref()
                    .is_some_and(|q| q.site == request.site)
            })
            .unwrap();
        let mut bad = state.clone();
        bad.contexts
            .get_mut(&ID)
            .unwrap()
            .user_bank_mut()
            .resources
            .dma[0]
            .as_mut()
            .unwrap()
            .work = super::domain::WordRange::constant(0);
        assert_ne!(
            super::contracts::encode::state(state).unwrap(),
            super::contracts::encode::state(&bad).unwrap()
        );
        assert!(super::checker::test_inclusion(state, &bad).is_err());
    }
    println!("V1_CACHE_FAILURE_PREFIX cases={cases}");
}
#[test]
fn malformed_cache_geometry_is_rejected_before_arithmetic_or_indexing() {
    let image = image(&(setup(1) + "{halt 0,0,0}"));
    let c = graph(&image);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let key = c
        .facts
        .iter()
        .find(|(_, s)| s.contexts[&ID].bank.resources.cache.is_some())
        .unwrap()
        .0;
    for mutation in 0..4 {
        let mut bad = c.clone();
        let cache = bad
            .facts
            .get_mut(key)
            .unwrap()
            .contexts
            .get_mut(&ID)
            .unwrap()
            .bank
            .resources
            .cache
            .as_mut()
            .unwrap();
        match mutation {
            0 => cache.line = 0,
            1 => cache.sets = 0,
            2 => cache.ways = 0,
            _ => {
                cache.fresh.insert(u64::MAX);
            }
        }
        let r = std::panic::catch_unwind(|| {
            check(
                &bad,
                &input,
                &mut Budget::new(&Default::default()).unwrap(),
                &mut Names::default(),
            )
            .map(|_| ())
        });
        assert!(r.is_ok() && r.unwrap().is_err(), "cache shape {mutation}");
    }
    println!("V1_CACHE_SHAPE rejections=4 panics=0");
}
#[test]
fn full_default_cache_configuration_and_flush_have_bounded_service_proofs() {
    let source = "{movi 1,0,0 [1024]}\n{movi 2,0,22 [46]}\n{sc.cfg 0,1,2}\n{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n{sc.ldd 8,0,1}\n{nop.n 0,0,4}\n{sc.flush 0,0,0 [1]}\n{dma.wait 1,0,0}\n{sc.cfg 0,0,0}\n{halt 0,0,0}";
    let p = MachineProfile::reference();
    let deployment=crate::v1::metadata::parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":65536,"bytes":131072,"core":0,"kind":"cache","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap().canonical();
    let words = assembly::assemble(source, Default::default()).unwrap();
    let image = InspectedImage::parse(
        &fixture::analysis_image(&words, b"[]", Some(&deployment), &p),
        &p,
    )
    .unwrap();
    let c = graph(&image);
    assert!(c.facts.values().any(|s| {
        s.contexts[&ID]
            .bank
            .resources
            .cache
            .as_ref()
            .is_some_and(|c| {
                c.sets == 512 && c.ways == 4 && c.line == 64 && c.end() - c.base == 131072
            })
    }));
    assert!(c.facts.values().any(|s| {
        s.contexts[&ID].bank.resources.dma[1]
            .as_ref()
            .is_some_and(|q| {
                q.operation == crate::v1::Opcode::ScFlush
                    && q.leases.len() == 1
                    && q.leases[0].bytes == 131072
            })
    }));
    assert!(
        c.facts
            .values()
            .any(|s| matches!(s.contexts[&ID].execution, super::state::Execution::Halted))
    );
    println!("V1_FULL_CACHE bytes=131072 sets=512 ways=4 flush_data_leases=1");
}

#[test]
fn two_cache_slots_require_separate_sets_even_when_both_lines_are_resident() {
    let p = MachineProfile::reference();
    // One way, two 64-byte sets, with a resident line in each set.
    let mut source = setup(1).replace("{movi 2,0,6 [32]}", "{movi 2,0,22 [32]}");
    fill(&mut source, 0);
    fill(&mut source, 1);
    source += "{sc.std 0,0,1; sc.ldd 8,3,2}\n{nop.n 0,0,16}\n{halt 0,0,0}";
    let report = analyze_v1(&image(&source), &p, &Default::default()).unwrap();
    let lookups: Vec<_> = report
        .dynamic_checks
        .iter()
        .filter(|c| c.kind == DynamicCheckKind::CacheHitMiss)
        .collect();
    assert_eq!(lookups.len(), 1);
    assert_eq!(
        lookups[0].pc,
        assembly::assemble(source.split("{sc.std").next().unwrap(), Default::default())
            .unwrap()
            .len()
    );
    let bad = source.replace("sc.ldd 8,3,2", "sc.ldd 8,0,2");
    let error = analyze_v1(&image(&bad), &p, &Default::default()).unwrap_err();
    assert_eq!(error.obligation, "cache set reservation");
}

#[test]
fn uncertain_cache_lookup_cannot_erase_a_miss_preserved_alias() {
    let p = MachineProfile::reference();
    let mut source = setup(1);
    fill(&mut source, 0);
    source += "{ld.a 8,0,0}\n{ldg.async 0,0,0}\n{ldg.wait 9,0,0}\n{movi 3,0,0 [1]}\n{and 3,9,3}\n{sc.ldd 8,3,2}\n{nop.n 0,0,3}\n{chk.a 8,@recover}\n{mul 10,0,0}\n{mov 11,10,0}\n{halt 0,0,0}\nrecover:\n{halt 0,0,0}";
    let safe = source.replace("{mov 11,10,0}", "{nop.n 0,0,2}\n{mov 11,10,0}");
    analyze_v1(&image(&safe), &p, &Default::default()).unwrap();
    let Err(err) = analyze_v1(&image(&source), &p, &Default::default()) else {
        panic!("lookup erased a reachable early read");
    };
    assert_eq!(err.obligation, "register readiness");
}

#[test]
fn cache_lookup_audit_checks_all_widths_hits_misses_and_physical_ports() {
    use super::domain::WordRange;
    use crate::v1::{Bank, Register};
    let p = MachineProfile::reference();
    for (op, load, width) in [
        ("sc.ldw", true, 4),
        ("sc.ldd", true, 8),
        ("sc.stw", false, 4),
        ("sc.std", false, 8),
    ] {
        for hit in [false, true] {
            let mut prefix = setup(1);
            if hit {
                fill(&mut prefix, 0);
            }
            prefix += "{movi 3,0,1}\n{mov.rs 4,3,0}\n{movi 32,0,21}\n";
            let pc = assembly::assemble(&prefix, Default::default())
                .unwrap()
                .len();
            let command = format!("{{{op} 32,0,8}}");
            let source =
                format!("{prefix}{command}\n{{nop.n 0,0,3}}\n{{(p8) movi 7,0,9}}\n{{halt 0,0,0}}");
            let fixture_image = image(&source);
            let input = AnalysisInputs::new(&fixture_image, &p).unwrap();
            super::local_memory_audit::check_image_issue(&input, pc, |edges| {
                let [edge] = edges else {
                    panic!("expected one checked active lookup")
                };
                let bank = &edge.state.contexts[&ID].bank;
                let cache = bank.resources.cache.as_ref().unwrap();
                assert_eq!(cache.busy.get(&0), Some(&4));
                assert_eq!(cache.dirty.contains(&0), hit && !load);
                let pred = Register::new(Bank::Predicate, 9);
                let scalar = Register::new(Bank::Scalar, 33);
                assert_eq!(bank.registers.ready.get(&pred), Some(&4));
                assert_eq!(bank.registers.ports[2][4], 1);
                assert_eq!(bank.registers.ready.get(&scalar), load.then_some(&4));
                assert_eq!(bank.registers.ports[0][4], u8::from(load));
                assert_eq!(bank.registers.predicates[9].truth, if hit { 1 } else { 2 });
                let expected = if !load || !hit {
                    WordRange::constant(21)
                } else if width == 4 {
                    WordRange::new(0, u32::MAX as u64, 1).unwrap()
                } else {
                    WordRange::TOP
                };
                assert_eq!(bank.r(32).range, expected);
                let [(_, _, f)] = edge.evidence.accesses.as_slice() else {
                    panic!("expected a cache-data footprint")
                };
                assert_eq!(f.space, super::model::Space::Local(0));
                assert_eq!(
                    (f.starts.singleton(), f.bytes, f.write),
                    (Some(4096), 64, !load)
                );
                let mut forged = edge.state.clone();
                forged
                    .contexts
                    .get_mut(&ID)
                    .unwrap()
                    .bank
                    .resources
                    .cache
                    .as_mut()
                    .unwrap()
                    .busy
                    .clear();
                assert!(super::checker::test_inclusion(&edge.state, &forged).is_err());
            });
            let early = source.replace("nop.n 0,0,3", "nop.n 0,0,2");
            let bad = image(&early);
            assert!(
                analyze_v1(&bad, &p, &Default::default())
                    .err()
                    .unwrap()
                    .obligation
                    .contains("readiness")
            );
            if !load && hit {
                let pinned_or_dirty =
                    format!("{prefix}{command}\n{{nop.n 0,0,3}}\n{{sc.inv 0,0,0}}\n{{halt 0,0,0}}");
                let bad = image(&pinned_or_dirty);
                assert_eq!(
                    analyze_v1(&bad, &p, &Default::default())
                        .err()
                        .unwrap()
                        .obligation,
                    "cache invalidate"
                );
            }
        }
    }
}

#[test]
fn cache_control_audit_checks_geometry_set_lifetimes_and_tag_publication() {
    use super::{
        model::{Space, TagAction},
        request::RequestStatus,
        state::Execution,
    };
    let p = MachineProfile::reference();
    let mut source = setup(1);
    let fill_site = assembly::assemble(&source, Default::default())
        .unwrap()
        .len();
    let cfg = fill_site - 1;
    source += "{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n";
    let pin = assembly::assemble(&source, Default::default())
        .unwrap()
        .len();
    source += "{sc.pin 0,0,0}\n";
    let unpin = pin + 1;
    source += "{sc.unpin 0,0,0}\n";
    let store = unpin + 1;
    source += "{sc.std 0,0,2}\n{nop.n 0,0,3}\n";
    let flush = store + 2;
    source += "{sc.flush 0,0,0 [1]}\n{dma.wait 1,0,0}\n";
    let inv = flush + 3;
    source += "{sc.inv 0,0,0}\n{sc.cfg 0,0,0}\n{halt 0,0,0}";
    let i = image(&source);
    let input = AnalysisInputs::new(&i, &p).unwrap();
    let c = graph(&i);
    let mut issued = BTreeSet::new();
    for state in c.facts.values() {
        let ctx = &state.contexts[&ID];
        if ctx.suspended.is_some() {
            continue;
        }
        let Some(cache) = ctx.bank.resources.cache.as_ref() else {
            if matches!(ctx.execution, Execution::Halted) {
                issued.insert(inv + 2);
            }
            continue;
        };
        assert_eq!(
            (cache.base, cache.line, cache.sets, cache.ways),
            (4096, 64, 1, 1)
        );
        if kernel::issuing_context(state, &input) == Some(ID) {
            match ctx.pc {
                site if site == fill_site => {
                    assert!(cache.resident.is_empty());
                    assert!(cache.dirty.is_empty());
                    issued.insert(cfg);
                }
                site if site == pin => {
                    assert!(cache.resident.contains(&0));
                    assert!(cache.busy.is_empty());
                    issued.insert(fill_site);
                }
                site if site == unpin => {
                    assert!(cache.pinned.contains(&0));
                    issued.insert(pin);
                }
                site if site == store => {
                    assert!(cache.pinned.is_empty());
                    issued.insert(unpin);
                }
                site if site == inv => {
                    assert!(cache.dirty.is_empty());
                    assert!(cache.resident.contains(&0));
                    issued.insert(flush);
                }
                site if site == inv + 1 => {
                    assert!(cache.resident.is_empty() && cache.absent.contains(&0));
                    issued.insert(inv);
                }
                _ => {}
            }
        }
        for (slot, site, expected) in [(0, fill_site, 64), (1, flush, 0)] {
            let Some(q) = &ctx.bank.resources.dma[slot] else {
                continue;
            };
            assert_eq!(q.site, site);
            assert_eq!(q.extent.singleton(), Some(expected));
            assert_eq!(cache.busy.get(&0), Some(&255));
            let [f] = q.leases.as_slice() else {
                panic!("expected exact private data lease")
            };
            assert_eq!(
                (f.space, f.starts.singleton(), f.bytes, f.write),
                (Space::Local(0), Some(4096), 64, slot == 0)
            );
            if slot == 0 {
                assert!(matches!(q.action, TagAction::Fill { line: Some(0), .. }));
                assert!(cache.resident.is_empty());
            } else {
                assert!(matches!(q.action, TagAction::Flush));
                assert!(cache.dirty.contains(&0));
                assert!(cache.resident.contains(&0));
            }
            if q.status == RequestStatus::SUCCESS {
                let mut forged = state.clone();
                forged.contexts.get_mut(&ID).unwrap().bank.resources.dma[slot] = None;
                assert!(super::checker::test_inclusion(state, &forged).is_err());
            }
        }
    }
    assert_eq!(
        issued,
        BTreeSet::from([cfg, fill_site, pin, unpin, flush, inv, inv + 2])
    );
    let bad = source.replace("{dma.wait 1,0,0}", "{sc.inv 0,0,0}\n{dma.wait 1,0,0}");
    assert_eq!(
        analyze_v1(&image(&bad), &p, &Default::default())
            .err()
            .unwrap()
            .obligation,
        "cache set reservation"
    );
    let bad = source.replace("{sc.unpin 0,0,0}", "{sc.inv 0,0,0}");
    assert_eq!(
        analyze_v1(&image(&bad), &p, &Default::default())
            .err()
            .unwrap()
            .obligation,
        "cache invalidate"
    );
}
