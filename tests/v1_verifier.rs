use strata64::v1::{
    assembly,
    image::InspectedImage,
    metadata::{Json, parse_json},
    profile::MachineProfile,
    verify::{DynamicCheckKind, ProofSolver, VerificationOptions, analyze_v1},
};
#[path = "support/v1_image.rs"]
mod fixture_support;
fn inspect(source: &str, proofs: &[u8], deployment: Option<&[u8]>) -> InspectedImage {
    let words = assembly::assemble(source, Default::default()).unwrap();
    let p = MachineProfile::reference();
    let file = fixture_support::analysis_image(&words, proofs, deployment, &p);
    InspectedImage::parse(&file, &p).unwrap()
}
fn check(source: &str) -> Result<strata64::v1::verify::CheckedReport, String> {
    analyze_v1(
        &inspect(source, b"[]", None),
        &MachineProfile::reference(),
        &VerificationOptions::default(),
    )
    .map_err(|e| e.to_string())
}
#[test]
fn solver_selection_and_budgets_never_fall_back() {
    let image = inspect("{halt 0,0,0}", b"[]", None);
    let p = MachineProfile::reference();
    let options = VerificationOptions {
        solver: ProofSolver::External,
        ..Default::default()
    };
    assert!(
        analyze_v1(&image, &p, &options)
            .unwrap_err()
            .to_string()
            .contains("unavailable")
    );
    assert!(ProofSolver::parse("unknown").is_err());
    let options = VerificationOptions {
        max_expansions: 1,
        ..Default::default()
    };
    assert!(
        analyze_v1(&image, &p, &options)
            .unwrap_err()
            .to_string()
            .contains("budget")
    );
}
#[test]
fn checked_transfers_and_dynamic_faults_have_separate_obligations() {
    let good = "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{mov 9,8,0}\n{halt 0,0,0}";
    let report = check(good).unwrap();
    assert!(report.entry_facts >= 4);
    assert!(report.checked_edges >= 3);
    assert!(
        report
            .dynamic_checks
            .iter()
            .any(|c| c.kind == DynamicCheckKind::LocalBoundsAlignment)
    );
    let bad = good.replace("{nop.n 0,0,2}", "{nop.n 0,0,1}");
    let e = check(&bad).unwrap_err();
    assert!(
        e.contains("readiness") && e.contains("context 0") && e.contains("predecessor"),
        "{e}"
    );
    // Invalid address is an ordinary issue-time Data fault, not a fabricated static memory-safety proof.
    assert!(check("{movi 1,0,63}\n{ld.lsd 8,1,0}\n{nop.n 0,0,2}\n{halt 0,0,0}").is_ok());
}
#[test]
fn dma_leases_survive_fences_and_are_released_only_by_consuming_waits() {
    let prefix = "{movi 1,0,16}\n{movi 2,0,16}\n{dma.get 1,0,2 [0]}\n";
    let unsafe_read = "{ld.lsd 8,1,0}\n{nop.n 0,0,2}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    assert!(
        check(&(prefix.to_owned() + unsafe_read))
            .unwrap_err()
            .contains("lease")
    );
    assert!(
        check(&(prefix.to_owned() + "{fence 0,0,0}\n" + unsafe_read))
            .unwrap_err()
            .contains("lease")
    );
    assert!(
        check(
            &(prefix.to_owned() + "{dma.wait 0,0,0}\n{ld.lsd 8,1,0}\n{nop.n 0,0,2}\n{halt 0,0,0}")
        )
        .is_ok()
    );
    assert!(
        check(&(prefix.to_owned() + "{dma.get 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}"))
            .is_err()
    );
    // All poisoned parameters still require issue checks, but zero bytes need no address proof/lease.
    assert!(check("{dma.get 1,0,0 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}").is_ok());
}
#[test]
fn scalar_predicates_and_asserted_ranges_are_independently_checked() {
    let source = "{movi 8,0,7}\n{add 9,8,8}\n{halt 0,0,0}";
    let p = MachineProfile::reference();
    let proofs =
        parse_json(br#"[{"kind":"range","pc":1,"register":8,"min":7,"max":7,"stride":1}]"#)
            .unwrap()
            .canonical();
    assert!(analyze_v1(&inspect(source, &proofs, None), &p, &Default::default()).is_ok());
    let forged = String::from_utf8(proofs).unwrap().replace(":7", ":8");
    assert!(
        analyze_v1(
            &inspect(source, forged.as_bytes(), None),
            &p,
            &Default::default()
        )
        .unwrap_err()
        .to_string()
        .contains("range annotation")
    );
    let mut d=parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap();
    if let Json::Object(m) = &mut d {
        m.insert("mode".into(), Json::Number(4));
    }
    // Every interrupt source remains masked, so no handler assumption is needed.
    assert!(
        analyze_v1(
            &inspect(source, b"[]", Some(&d.canonical())),
            &p,
            &Default::default()
        )
        .is_ok()
    );
}
fn annotated(source: &str, proof: &[u8]) -> Result<strata64::v1::verify::CheckedReport, String> {
    let p = MachineProfile::reference();
    let proof = parse_json(proof).unwrap().canonical();
    analyze_v1(&inspect(source, &proof, None), &p, &Default::default()).map_err(|e| e.to_string())
}
#[test]
fn same_bundle_dma_leases_and_nonconsuming_fence_do_not_authorize_reuse() {
    let program = "{movi 1,0,16}\n{movi 2,0,16}\n{dma.get 1,0,2 [0]; dma.get 1,0,2 [1]}\n{dma.wait 0,0,0}\n{dma.wait 1,0,0}\n{halt 0,0,0}";
    assert!(check(program).unwrap_err().contains("bundle lease"));
    let program =
        "{ldg.async 0,0,0}\n{fence 0,0,0}\n{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}";
    assert!(check(program).unwrap_err().contains("tag lifetime"));
    assert!(check("{ldg.async 0,0,0}\n{fence 0,0,0}\n{ldg.wait 8,0,0}\n{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}").is_ok());
}
#[test]
fn ssb_capacity_commit_publication_and_guard_exclusion_are_checked() {
    assert!(check("{st.s 0,0,0}\n{scommit 0,0,0}\n{nop.n 0,0,15}\n{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}").is_ok());
    assert!(check("{st.s 0,0,0}\n{scommit 0,0,0}\n{nop.n 0,0,14}\n{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}").unwrap_err().contains("commit"));
    let too_many = "{st.s 0,0,0}\n".repeat(17) + "{sabort 0,0,0}\n{halt 0,0,0}";
    assert!(check(&too_many).unwrap_err().contains("SSB"));
    assert!(
        check("{st.s 0,0,0}\n{st.lsd 0,0,0}\n{sabort 0,0,0}\n{halt 0,0,0}")
            .unwrap_err()
            .contains("epoch")
    );
    let valid = "{st.s 0,0,0}\n{cmp.eq 2,0,0}\n{(p2) scommit 0,0,0; (p3) sabort 0,0,0}\n{nop.n 0,0,15}\n{halt 0,0,0}";
    assert!(check(valid).is_ok());
    let invalid = valid.replace("(p3)", "(p2)");
    assert!(check(&invalid).unwrap_err().contains("epoch guards"));
}
#[test]
fn disjoint_annotations_are_byte_proofs_and_cannot_override_overlap() {
    let source = "{movi 1,0,8}\n{st.lsd 0,0,0;ld.lsd 8,1,0}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    let proof = br#"[{"kind":"disjoint","pc":1,"left_slot":0,"right_slot":1}]"#;
    assert!(annotated(source, proof).is_ok());
    assert!(
        annotated(&source.replace("movi 1,0,8", "movi 1,0,4"), proof)
            .unwrap_err()
            .contains("disjoint annotation")
    );
    let overlap = source.replace("movi 1,0,8", "movi 1,0,0");
    let report = check(&overlap).unwrap();
    assert!(
        report
            .dynamic_checks
            .iter()
            .any(|c| c.kind == DynamicCheckKind::BundleMemoryOverlap)
    );
}
#[test]
fn counted_loop_annotations_need_initialization_and_preservation() {
    let source =
        "{movi 1,0,3}\n{lc.set 0,1,0}\nloop:\n{addi 8,8,1}\n{br.cloop @loop}\n{halt 0,0,0}";
    let proof = br#"[{"kind":"loop_bound","header":2,"latch":3,"max_backedges":3}]"#;
    assert!(annotated(source, proof).is_ok());
    assert!(
        annotated(
            source,
            &String::from_utf8(proof.to_vec())
                .unwrap()
                .replace("backedges\":3", "backedges\":2")
                .into_bytes()
        )
        .is_err()
    );
    let reset_inside = "{movi 1,0,3}\nloop:\n{lc.set 0,1,0}\n{br.cloop @loop}\n{halt 0,0,0}";
    let proof = br#"[{"kind":"loop_bound","header":1,"latch":2,"max_backedges":3}]"#;
    assert!(
        annotated(reset_inside, proof)
            .unwrap_err()
            .contains("reinitialized")
    );
}
#[test]
fn speculative_annotations_validate_bounds_and_matching_checks() {
    let source = "{movi 1,0,0}\n{movi 2,0,16}\n{ld.s 8,1,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,1,2}\n{(p3) br @recovery}\n{chk.s 8,@recovery}\n{st.lsd 8,0,0}\n{halt 0,0,0}\nrecovery:\n{movi 8,0,0}\n{halt 0,0,0}";
    let proof = br#"[{"kind":"speculation","load_pc":2,"check_pc":6,"bounds_pc":4}]"#;
    assert!(
        annotated(source, proof).is_ok(),
        "{:?}",
        annotated(source, proof)
    );
    // The annotation checks code-derived facts; its absence grants no extra permission.
    check(source).unwrap();
    assert!(annotated(&source.replace("chk.s 8,", "chk.s 9,"), proof).is_err());
    assert!(annotated(&source.replace("ld.s 8,", "ld.sa 8,"), proof).is_err());
    assert!(annotated(&source.replace("cmp.ltu", "cmp.gtu"), proof).is_err());
    for op in ["ld.a", "ld.sa"] {
        let alias = source
            .replace("ld.s 8,", &format!("{op} 8,"))
            .replace("chk.s 8,", "chk.a 8,");
        annotated(&alias, proof).unwrap();
        assert!(annotated(&alias.replace("chk.a 8,", "chk.s 8,"), proof).is_err());
    }
}
#[test]
fn suppressed_speculative_faults_keep_the_recovery_path_reachable() {
    let source =
        "{movi 1,0,63}\n{ld.s 8,1,0}\n{nop.n 0,0,2}\n{ld.lsd 9,8,0}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    assert!(
        check(source)
            .unwrap_err()
            .contains("speculative dependency")
    );
    assert!(
        check("{movi 1,0,63}\n{ld.s 8,1,0}\n{nop.n 0,0,2}\n{movi 8,0,0}\n{halt 0,0,0}").is_ok()
    );
}
#[test]
fn predication_cannot_launder_an_unchecked_speculative_value() {
    let source = "{ld.s 8,0,0}\n{nop.n 0,0,2}\n{cmp.eq 2,8,0}\n{(p2) movi 1,0,16}\n{ld.lsd 9,1,0}\n{nop.n 0,0,2}\n{halt 0,0,0}";
    assert!(
        check(source)
            .unwrap_err()
            .contains("speculative dependency")
    );
}
fn cache_deployment() -> Vec<u8> {
    parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":4096,"bytes":64,"core":0,"kind":"cache","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap().canonical()
}
fn cache_check(body: &str) -> Result<strata64::v1::verify::CheckedReport, String> {
    let p = MachineProfile::reference();
    let source = "{movi 1,0,0 [0x40]}\n{movi 2,0,6 [0x20]}\n{sc.cfg 0,1,2}\n".to_owned() + body;
    analyze_v1(
        &inspect(&source, b"[]", Some(&cache_deployment())),
        &p,
        &Default::default(),
    )
    .map_err(|e| e.to_string())
}
#[test]
fn cache_hits_misses_fill_flush_and_pin_lifetimes_are_conservative() {
    let filled = "{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n";
    assert!(cache_check(&(filled.to_owned()+"{sc.ldd 8,0,2}\n{nop.n 0,0,3}\n{sc.pin 0,0,0}\n{sc.unpin 0,0,0}\n{sc.inv 0,0,0}\n{halt 0,0,0}")).is_ok());
    // A statically unknown hit is permitted; safety covers either result.
    assert!(cache_check("{sc.ldd 8,0,2}\n{nop.n 0,0,3}\n{halt 0,0,0}").is_ok());
    assert!(
        cache_check(
            &(filled.to_owned() + "{sc.std 0,0,2}\n{nop.n 0,0,3}\n{sc.inv 0,0,0}\n{halt 0,0,0}")
        )
        .unwrap_err()
        .contains("dirty")
    );
    assert!(cache_check(&(filled.to_owned()+"{sc.std 0,0,2}\n{nop.n 0,0,3}\n{sc.flush 0,0,0 [0]}\n{dma.wait 0,0,0}\n{sc.inv 0,0,0}\n{halt 0,0,0}")).is_ok());
    assert!(
        cache_check(
            "{sc.fill 0,0,0 [0]}\n{sc.ldd 8,0,2}\n{nop.n 0,0,3}\n{dma.wait 0,0,0}\n{halt 0,0,0}"
        )
        .unwrap_err()
        .contains("reservation")
    );
    assert!(
        cache_check("{sc.ldd 8,0,2;sc.ldd 9,0,3}\n{nop.n 0,0,3}\n{halt 0,0,0}")
            .unwrap_err()
            .contains("reservation")
    );
}
fn two_contexts(mode: u64, second_thread: u8, second_core: u8) -> Vec<u8> {
    use fixture_support::{a, n, o, s};
    let mut ranges = vec![];
    let contexts = [(0u8, 0u8, 0usize), (second_core, second_thread, 3usize)];
    for (core, thread, _) in contexts {
        ranges.push(o(vec![
            ("base", n(32768 + thread as u64 * 32768)),
            ("bytes", n(32768)),
            ("core", n(core as u64)),
            ("kind", s("stack")),
            ("thread", n(thread as u64)),
        ]));
        ranges.push(o(vec![
            ("base", n(524288 - (thread as u64 + 1) * 4096)),
            ("bytes", n(4096)),
            ("core", n(core as u64)),
            ("kind", s("trap")),
            ("thread", n(thread as u64)),
        ]));
    }
    o(vec![
        (
            "contexts",
            a(contexts
                .iter()
                .map(|(core, thread, pc)| {
                    o(vec![
                        ("core", n(*core as u64)),
                        ("thread", n(*thread as u64)),
                        ("entry", n(*pc as u64)),
                    ])
                })
                .collect()),
        ),
        ("mode", n(mode)),
        ("ranges", a(ranges)),
        ("wait_budgets", a(vec![n(600); 4])),
    ])
    .canonical()
}
#[test]
fn checked_joint_states_preserve_interleave_phase_and_separate_cores() {
    let source =
        "{mul 8,0,0}\n{nop.n 0,0,3}\n{halt 0,0,0}\n{nop.n 0,0,1}\n{movi 9,0,1}\n{halt 0,0,0}";
    let words = assembly::assemble(source, Default::default()).unwrap();
    let mut j = parse_json(MachineProfile::reference().bytes()).unwrap();
    if let Json::Object(m) = &mut j
        && let Json::Object(p) = m.get_mut("writeback_ports").unwrap()
    {
        p.insert("scalar".into(), Json::Number(1));
    }
    let p = MachineProfile::parse(&j.canonical()).unwrap();
    let run = |d: &[u8]| {
        let file = fixture_support::analysis_image(&words, b"[]", Some(d), &p);
        let image = InspectedImage::parse(&file, &p).unwrap();
        analyze_v1(&image, &p, &Default::default())
    };
    let bad = run(&two_contexts(2, 2, 0)).unwrap_err().to_string();
    assert!(bad.contains("whole-core writeback"), "{bad}");
    assert!(run(&two_contexts(2, 1, 0)).is_ok());
    assert!(run(&two_contexts(2, 0, 1)).is_ok());
    // The first owner drains before halt releases the core. These writes cannot
    // collide, even though both contexts individually use the only scalar port.
    let report = run(&two_contexts(0, 2, 0)).unwrap();
    assert!(
        report.core_writeback_envelopes[0][0]
            .iter()
            .all(|n| *n <= 1)
    );
}

#[test]
fn independent_reduced_deployment_oracle_checks_actual_write_cycles() {
    // Concrete two-program scheduler. It shares neither verifier transitions,
    // resource calendars, effects tables nor instruction latency descriptors.
    fn oracle(mode: u64, thread: u8, core: u8, nop: u64) -> bool {
        let cores = [0, core];
        let threads = [0, thread];
        let mut pc = [0, 0];
        let mut ready = [1, 1];
        let mut stopped = [false; 2];
        let mut owners = [Some(0), if core == 1 { Some(1) } else { None }];
        let mut writes = std::collections::BTreeMap::new();
        for cycle in 1..80u64 {
            for (c, owner) in owners.iter_mut().enumerate() {
                let actor = if mode == 2 {
                    (0..2).find(|id| {
                        cores[*id] as usize == c
                            && threads[*id] as u64 == cycle % 4
                            && !stopped[*id]
                    })
                } else {
                    *owner
                };
                let Some(id) = actor else { continue };
                if ready[id] > cycle {
                    continue;
                }
                let (duration, latency) = match (id, pc[id]) {
                    (0, 0) => (1, Some(3)),
                    (0, 1) => (3, None),
                    (1, 0) => (nop, None),
                    (1, 1) => (1, Some(1)),
                    (_, 2) => {
                        stopped[id] = true;
                        *owner =
                            (0..2).find(|other| cores[*other] as usize == c && !stopped[*other]);
                        continue;
                    }
                    _ => unreachable!(),
                };
                if let Some(latency) = latency {
                    *writes.entry((c, cycle + latency)).or_insert(0) += 1;
                }
                ready[id] = cycle + duration;
                pc[id] += 1;
            }
        }
        assert!(stopped.iter().all(|v| *v));
        writes.values().all(|count| *count <= 1)
    }
    let mut j = parse_json(MachineProfile::reference().bytes()).unwrap();
    if let Json::Object(m) = &mut j
        && let Json::Object(w) = m.get_mut("writeback_ports").unwrap()
    {
        w.insert("scalar".into(), Json::Number(1));
    }
    let profile = MachineProfile::parse(&j.canonical()).unwrap();
    let mut accepted = 0;
    let mut cases = 0;
    for mode in [0, 2] {
        for thread in 1..=3 {
            for core in 0..=1 {
                for nop in 1..=4 {
                    let source = format!(
                        "{{mul 8,0,0}}\n{{nop.n 0,0,3}}\n{{halt 0,0,0}}\n{{nop.n 0,0,{nop}}}\n{{movi 9,0,1}}\n{{halt 0,0,0}}"
                    );
                    let words = assembly::assemble(&source, Default::default()).unwrap();
                    let deployment = two_contexts(mode, thread, core);
                    let image = InspectedImage::parse(
                        &fixture_support::analysis_image(
                            &words,
                            b"[]",
                            Some(&deployment),
                            &profile,
                        ),
                        &profile,
                    )
                    .unwrap();
                    let result = analyze_v1(&image, &profile, &Default::default());
                    let safe = oracle(mode, thread, core, nop);
                    assert_eq!(
                        result.is_ok(),
                        safe,
                        "mode={mode} thread={thread} core={core} nop={nop}: {:?}",
                        result.as_ref().err()
                    );
                    // Independent schedule oracle, now applied to scoped image inputs.
                    let cores: std::collections::BTreeSet<_> = image
                        .deployment()
                        .entries()
                        .iter()
                        .map(|e| e.context.core)
                        .collect();
                    let files = cores
                        .into_iter()
                        .map(|core| {
                            let entry = image
                                .deployment()
                                .entries()
                                .iter()
                                .find(|e| e.context.core == core)
                                .unwrap()
                                .pc;
                            let mut manifest =
                                strata64::v1::metadata::parse_canonical(image.manifest())
                                    .unwrap()
                                    .object()
                                    .unwrap()
                                    .clone();
                            manifest.insert("entry".into(), Json::Number(entry as u64));
                            let file = fixture_support::build_profile(
                                &words,
                                None,
                                b"[]",
                                Some(&deployment),
                                &profile,
                                |m| *m = manifest,
                            );
                            (core, file)
                        })
                        .collect();
                    let joint = strata64::v1::deployment_image::InspectedDeployment::from_files(
                        files, &profile,
                    )
                    .unwrap();
                    let joint_input =
                        strata64::v1::verify::inputs::AnalysisInputs::deployment_inputs(
                            &joint, &profile,
                        )
                        .unwrap();
                    let joint_result = strata64::v1::verify::analyze_state_model(
                        &joint_input,
                        &Default::default(),
                    );
                    assert_eq!(
                        joint_result.is_ok(),
                        safe,
                        "joint independent schedule: {:?}",
                        joint_result.as_ref().err()
                    );
                    if !safe {
                        for entry in image.deployment().entries() {
                            let mut isolated = parse_json(&deployment).unwrap();
                            if let Json::Object(m) = &mut isolated {
                                for name in ["contexts", "ranges"] {
                                    if let Json::Array(items) = m.get_mut(name).unwrap() {
                                        items.retain(|v| {
                                            v.get("core").unwrap().number().unwrap()
                                                == entry.context.core as u64
                                                && v.get("thread").unwrap().number().unwrap()
                                                    == entry.context.thread as u64
                                        });
                                    }
                                }
                            }
                            let raw = fixture_support::build_profile(
                                &words,
                                None,
                                b"[]",
                                Some(&isolated.canonical()),
                                &profile,
                                |m| {
                                    m.insert("entry".into(), Json::Number(entry.pc as u64));
                                },
                            );
                            let isolated = InspectedImage::parse(&raw, &profile).unwrap();
                            analyze_v1(&isolated, &profile, &Default::default()).unwrap();
                        }
                    }
                    if let Err(error) = result {
                        assert!(
                            error.to_string().contains("whole-core writeback"),
                            "{error}"
                        );
                    }
                    cases += 1;
                    accepted += usize::from(safe);
                }
            }
        }
    }
    assert_eq!((cases, accepted), (48, 44));
    println!("V1_JOINT_SERVICE_ORACLE cases=48 accepted=44 rejected=4 isolated_safe_programs=8");
    println!(
        "V1_DEPLOYMENT_ORACLE cases={cases} accepted={accepted} rejected={}",
        cases - accepted
    );
}
#[test]
fn native_and_prepared_control_targets_require_quiet_incoming_paths() {
    assert!(
        check("{br.call @callee}\n{halt 0,0,0}\ncallee:\n{movi 8,0,7}\n{br.ret 0,0,0}").is_ok()
    );
    assert!(
        check("{ld.lsd 8,0,0}\n{br.call @callee}\n{halt 0,0,0}\ncallee:\n{br.ret 0,0,0}")
            .unwrap_err()
            .contains("quiet")
    );
    assert!(
        check("{bprep 1,@target}\n{nop.n 0,0,4}\n{br.reg 1,0,0}\ntarget:\n{halt 0,0,0}").is_ok()
    );
    assert!(
        check("{ld.lsd 8,0,0;bprep 1,@target}\n{br.reg 1,0,0}\ntarget:\n{halt 0,0,0}")
            .unwrap_err()
            .contains("quiet")
    );
}
#[test]
fn dma_2d_negative_stride_list_leases_and_zero_rows_are_checked() {
    let prefix = "{movi 1,0,16}\n{movi 2,0,16}\n{movi 3,0,2}\n{movi 4,0,8}\n{movi 5,0,56}\n";
    // Descriptor rowbytes=r4,stride=r5: 4<<3 | 5<<9 = 0xa20.
    assert!(
        check(&(prefix.to_owned() + "{dma.get2d 1,2,3 [0xa20]}\n{dma.wait 0,0,0}\n{halt 0,0,0}"))
            .is_ok()
    );
    let underflow = prefix.replace("movi 2,0,16", "movi 2,0,0");
    assert!(
        check(&(underflow + "{dma.get2d 1,2,3 [0xa20]}\n{dma.wait 0,0,0}\n{halt 0,0,0}")).is_err()
    );
    // List=[0,16), payload=[16,32), two eight-byte blocks.
    let prefix = "{st.lsd 0,0,0}\n{st.lsd 0,0,0 [0,8]}\n{movi 1,0,16}\n{movi 2,0,2}\n{movi 3,0,8}\n{dma.gather 1,0,2 [0x18]}\n";
    assert!(check(&(prefix.to_owned() + "{dma.wait 0,0,0}\n{halt 0,0,0}")).is_ok());
    assert!(
        check(&(prefix.to_owned() + "{st.lsd 0,0,0}\n{dma.wait 0,0,0}\n{halt 0,0,0}"))
            .unwrap_err()
            .contains("lease")
    );
    // Unknown rowbytes/stride do not matter when row count is zero.
    assert!(check("{ld.lsd 4,0,0}\n{nop.n 0,0,2}\n{dma.get2d 1,0,0 [0xa20]}\n{dma.wait 0,0,0}\n{halt 0,0,0}").is_ok());
}

#[test]
fn dma_2d_bounded_stride_encloses_every_possible_row() {
    let code = |source: u64| {
        format!(
            "{{ld.lsd 5,0,0}}\n{{movi 6,0,8}}\n{{nop.n 0,0,2}}\n{{and 5,5,6}}\n\
             {{movi 1,0,16}}\n{{movi 2,0,{} [{}]}}\n{{movi 3,0,2}}\n{{movi 4,0,8}}\n\
             {{dma.get2d 1,2,3 [0xa20]}}\n{{dma.wait 0,0,0}}\n{{halt 0,0,0}}",
            source & 63,
            source >> 6
        )
    };
    check(&code(256)).unwrap();
    let source = MachineProfile::reference().dram_bytes() - 8;
    assert!(
        check(&code(source))
            .unwrap_err()
            .contains("DMA variable endpoint")
    );
}

#[test]
fn bounded_dma_ranges_do_not_invent_minimum_wait_delay_or_drop_short_success() {
    let prefix = "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{movi 9,0,33 [0]}\n{cmp.leu 2,8,9}\n{(p3) br @done}\n{movi 1,0,0 [2]}\n{dma.get 1,0,8 [0]}\n";
    check(&(prefix.to_owned() + "{dma.wait 0,0,0}\ndone:\n{halt 0,0,0}")).unwrap();
    let error = check(
        &(prefix.to_owned()
            + "{mul 10,0,0}\n{dma.wait 0,0,0}\n{mov 11,10,0}\n{nop.n 0,0,3}\ndone:\n{halt 0,0,0}"),
    )
    .unwrap_err();
    assert!(error.contains("readiness"), "{error}");
    let boundary = prefix.replace("movi 1,0,0 [2]", "movi 1,0,63 [0x1fff]");
    let error = check(&(boundary + "{dma.wait 0,0,0}\ndone:\n{halt 0,0,0}")).unwrap_err();
    assert!(error.contains("variable endpoint"), "{error}");
    let unbounded = "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{movi 1,0,0 [2]}\n{dma.get 1,0,8 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    assert!(check(unbounded).unwrap_err().contains("DMA geometry"));
}

#[test]
fn unnecessary_variable_dma_disjoint_claims_are_still_semantically_validated() {
    let source = "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{movi 9,0,8}\n{cmp.leu 2,8,9}\n{(p3) br @done}\n{movi 1,0,16;movi 2,0,16 [0]}\n{dma.put 0,1,8 [0];dma.put 0,2,8 [1]}\n{dma.wait 0,0,0}\n{dma.wait 1,0,0}\ndone:\n{halt 0,0,0}";
    // Overlapping read leases are safe, so ordinary analysis needs no claim.
    check(source).unwrap();
    let image = inspect(source, b"[]", None);
    let pc = *image
        .structure()
        .bundles()
        .iter()
        .find(|(_, b)| {
            b.instructions
                .iter()
                .filter(|i| i.opcode == strata64::v1::Opcode::DmaPut)
                .count()
                == 2
        })
        .unwrap()
        .0;
    let proof = format!("[{{\"kind\":\"disjoint\",\"pc\":{pc},\"left_slot\":0,\"right_slot\":1}}]");
    assert!(
        annotated(source, proof.as_bytes())
            .unwrap_err()
            .contains("disjoint annotation")
    );
    let disjoint = source.replace("movi 2,0,16 [0]", "movi 2,0,32 [0]");
    annotated(&disjoint, proof.as_bytes()).unwrap();
}
#[test]
fn verification_cli_never_turns_partial_analysis_or_external_requests_into_approval() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("strata-v1-verifier-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let p = MachineProfile::reference();
    let code = assembly::assemble("{halt 0,0,0}", Default::default()).unwrap();
    let path = dir.join("image.elf");
    fs::write(
        &path,
        fixture_support::analysis_image(&code, b"[]", None, &p),
    )
    .unwrap();
    let exe = env!("CARGO_BIN_EXE_strata");
    let out = Command::new(exe)
        .arg("verify-v1")
        .arg(&path)
        .output()
        .unwrap();
    let enabled = strata64::v1::verify::approval::PRODUCTION_APPROVAL_ENABLED;
    assert_eq!(out.status.success(), enabled);
    if enabled {
        let summary = parse_json(&out.stdout).unwrap();
        assert!(summary.get("verified").unwrap().boolean().unwrap());
        assert!(
            !summary
                .get("execution_approval")
                .unwrap()
                .boolean()
                .unwrap()
        );
        let forged = dir.join("report.json");
        fs::write(&forged, &out.stdout).unwrap();
        assert!(
            !Command::new(exe)
                .arg("verify-v1")
                .arg(forged)
                .output()
                .unwrap()
                .status
                .success()
        );
    } else {
        let diagnostic = String::from_utf8_lossy(&out.stderr);
        assert!(diagnostic.contains("completion gate"), "{diagnostic}");
    }
    let out = Command::new(exe)
        .args([
            "verify-v1",
            "does-not-exist.elf",
            "--proof-solver",
            "external",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("external proof backend unavailable"));
    let out = Command::new(exe)
        .arg("verify-v1")
        .arg(&path)
        .args(["--max-expansions", "1"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("budget"));
    let out = Command::new(exe)
        .arg("inspect-v1")
        .arg(&path)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("integrity/structure inspected"));
    let out = Command::new(exe).arg("verify").arg(&path).output().unwrap();
    assert!(!out.status.success());
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn user_code_region_does_not_silently_change_reset_privilege() {
    // On supervisor reset, r8=PRIV is one, so the early-load path is reachable.
    // Assuming a user region implicitly wrote PRIV=0 would wrongly erase it.
    let source = "{mov.sr 8,23,0}\n{cmp.eq 2,8,0}\n{(p2) br @done}\n{ld.lsd 9,0,0}\n{mov 10,9,0}\n{nop.n 0,0,3}\ndone:\n{halt 0,0,0}";
    assert!(check(source).unwrap_err().contains("readiness"));
    // The explicit quiet privilege drop is the architectural transition.
    let source = "{mov.rs 23,0,0}\n{mov.sr 8,23,0}\n{cmp.eq 2,8,0}\n{(p2) br @done}\n{ld.lsd 9,0,0}\n{mov 10,9,0}\n{nop.n 0,0,3}\ndone:\n{halt 0,0,0}";
    let result = check(source);
    assert!(result.is_ok(), "{result:?}");
}
