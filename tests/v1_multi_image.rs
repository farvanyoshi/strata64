use strata64::v1::{
    assembly::assemble,
    deployment_image::InspectedDeployment,
    image::InspectedImage,
    metadata::{hex, parse_json, sha256},
    profile::MachineProfile,
    verify::{analyze_state_model, inputs::AnalysisInputs},
};
#[path = "support/v1_differential.rs"]
mod differential;
#[path = "support/v1_image.rs"]
mod fixture;
use fixture::{a, n, o, s};
fn deployment(mode: u64, entry: u64) -> Vec<u8> {
    o(vec![
        ("mode", n(mode)),
        ("wait_budgets", a(vec![n(600); 4])),
        (
            "contexts",
            a((0..2)
                .map(|core| {
                    o(vec![
                        ("core", n(core)),
                        ("thread", n(0)),
                        ("entry", n(if core == 0 { 0 } else { entry })),
                    ])
                })
                .collect()),
        ),
        (
            "ranges",
            a((0..2)
                .flat_map(|core| {
                    [
                        o(vec![
                            ("core", n(core)),
                            ("thread", n(0)),
                            ("base", n(32768)),
                            ("bytes", n(32768)),
                            ("kind", s("stack")),
                        ]),
                        o(vec![
                            ("core", n(core)),
                            ("thread", n(0)),
                            ("base", n(0)),
                            ("bytes", n(4096)),
                            ("kind", s("arena")),
                        ]),
                        o(vec![
                            ("core", n(core)),
                            ("thread", n(0)),
                            ("base", n(520192)),
                            ("bytes", n(4096)),
                            ("kind", s("trap")),
                        ]),
                    ]
                })
                .collect()),
        ),
    ])
    .canonical()
}
fn file(source: &str, dep: &[u8], entry: u64, proofs: &[u8]) -> Vec<u8> {
    let code = assemble(source, Default::default()).unwrap();
    fixture::build(&code, None, proofs, Some(dep), |m| {
        m.insert("entry".into(), n(entry));
    })
}
#[test]
fn assigned_roots_do_not_require_other_cores_code() {
    let p = MachineProfile::reference();
    let d = deployment(0, 1);
    let left = file("{halt 0,0,0}", &d, 0, b"[]");
    assert!(InspectedImage::parse(&left, &p).is_err());
    let right = file("{nop.n 0,0,0}\n{halt 0,0,0}", &d, 1, b"[]");
    let joint = InspectedDeployment::from_files(vec![(0, left), (1, right)], &p).unwrap();
    let input = AnalysisInputs::deployment_inputs(&joint, &p).unwrap();
    let report = analyze_state_model(&input, &Default::default()).unwrap();
    assert!(report.unresolved_obligations.is_empty());
}
#[test]
fn same_pc_uses_assigned_instruction_and_proofs_in_both_modes() {
    for mode in [0, 2] {
        let p = MachineProfile::reference();
        let d = deployment(mode, 0);
        let left = file("{movi 8,0,7}\n{halt 0,0,0}", &d, 0, b"[]");
        let claim = br#"[{"kind":"range","max":9,"min":9,"pc":1,"register":8,"stride":1}]"#;
        let right = file("{movi 8,0,9}\n{halt 0,0,0}", &d, 0, claim);
        let j = InspectedDeployment::from_files(vec![(0, left.clone()), (1, right)], &p).unwrap();
        let result = analyze_state_model(
            &AnalysisInputs::deployment_inputs(&j, &p).unwrap(),
            &Default::default(),
        )
        .unwrap();
        assert!(result.unresolved_obligations.is_empty());
        let forged = file("{movi 8,0,7}\n{halt 0,0,0}", &d, 0, claim);
        let j = InspectedDeployment::from_files(vec![(0, left), (1, forged)], &p).unwrap();
        assert!(
            analyze_state_model(
                &AnalysisInputs::deployment_inputs(&j, &p).unwrap(),
                &Default::default()
            )
            .is_err()
        );
    }
}

#[test]
fn distinct_installed_images_follow_explicit_shared_fabric_order() {
    use strata64::v1::{
        deployment::ContextId,
        diagnostic::{TagIdentity, TagKind},
        execution::{
            AddressSpace, EventKind, ExecutionStop, ExternalEvent, MemoryBytes, RequestKey,
            RequestOutcome, TraceKind,
        },
        verify::verify_v1,
    };
    let p = MachineProfile::reference();
    for (mode, first_response, publish, halt) in
        [(0, 4, [4, 5], [4, 5]), (2, 13, [13, 14], [16, 16])]
    {
        let d = deployment(mode, 0);
        let writer = file(
            "{movi 8,0,11}\n{stg 0,0,8}\n{ldg.wait 10,0,0}\n{halt 0,0,0}",
            &d,
            0,
            b"[]",
        );
        let reader = file(
            "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
            &d,
            0,
            b"[]",
        );
        let images = InspectedDeployment::from_files(vec![(0, writer), (1, reader)], &p).unwrap();
        let approval = verify_v1(
            &AnalysisInputs::deployment_inputs(&images, &p).unwrap(),
            &Default::default(),
        )
        .unwrap();
        for order in [[0, 1], [1, 0]] {
            let events = order
                .into_iter()
                .enumerate()
                .map(|(offset, core)| ExternalEvent {
                    cycle: first_response + offset as u128,
                    kind: EventKind::Response {
                        request: RequestKey {
                            context: ContextId { core, thread: 0 },
                            tag: TagIdentity {
                                bank: TagKind::Async,
                                index: 0,
                                generation: 1,
                            },
                            sequence: 1,
                        },
                        outcome: RequestOutcome::Success(vec![]),
                    },
                })
                .collect();
            let writer_boundary = publish[usize::from(order[0] != 0)];
            let reader_boundary = publish[usize::from(order[0] == 0)];
            let run = differential::run(
                approval.clone(),
                vec![MemoryBytes {
                    space: AddressSpace::Dram,
                    base: 0,
                    bytes: 7u64.to_le_bytes().to_vec(),
                }],
                events,
                32,
                |cycle, _, state| {
                    let dram = state
                        .memory
                        .iter()
                        .find(|m| m.space == AddressSpace::Dram)
                        .unwrap();
                    let expected: u64 = if u128::from(cycle) >= writer_boundary {
                        11
                    } else {
                        7
                    };
                    assert_eq!(&dram.bytes[..8], &expected.to_le_bytes());
                },
            );
            assert_eq!(run.stop, ExecutionStop::Halted);
            assert_eq!(
                run.snapshot.contexts[1].bank.registers.scalar[8],
                if order[0] == 0 { 11 } else { 7 }
            );
            let publications: Vec<_> = run
                .trace
                .iter()
                .filter_map(|r| match &r.event {
                    TraceKind::WaitPublication { sequence: 1 } => Some((r.context.core, r.cycle)),
                    _ => None,
                })
                .collect();
            let expected = if order[0] == 0 {
                [(0, writer_boundary), (1, reader_boundary)]
            } else {
                [(1, reader_boundary), (0, writer_boundary)]
            };
            assert_eq!(publications, expected);
            assert_eq!(
                run.trace
                    .iter()
                    .filter_map(|r| matches!(r.event, TraceKind::Halt).then_some(r.cycle))
                    .collect::<Vec<_>>(),
                halt
            );
        }
    }
}
#[test]
fn manifest_paths_are_locators_and_digests_bind_members() {
    let p = MachineProfile::reference();
    let d = deployment(0, 0);
    let f = file("{halt 0,0,0}", &d, 0, b"[]");
    let manifest = |path: &str, hash: String| {
        o(vec![
            ("version", n(1)),
            ("profile_digest", s(&hex(&p.hash()))),
            ("deployment", parse_json(&d).unwrap()),
            (
                "images",
                a((0..2)
                    .map(|core| {
                        o(vec![
                            ("core", n(core)),
                            ("path", s(path)),
                            ("sha256", s(&hash)),
                        ])
                    })
                    .collect()),
            ),
        ])
        .canonical()
    };
    let j = InspectedDeployment::parse(&manifest("a", hex(&sha256(&f))), &p, |_| Ok(f.clone()))
        .unwrap();
    let k = InspectedDeployment::parse(&manifest("b", hex(&sha256(&f))), &p, |_| Ok(f.clone()))
        .unwrap();
    assert_eq!(j.digest(), k.digest());
    assert!(
        InspectedDeployment::parse(&manifest("a", "00".repeat(32)), &p, |_| Ok(f.clone())).is_err()
    );
    assert!(InspectedDeployment::from_files(vec![(0, f.clone())], &p).is_err());
    assert!(InspectedDeployment::from_files(vec![(1, f.clone()), (0, f.clone())], &p).is_err());
    assert!(InspectedDeployment::from_files(vec![(0, f.clone()), (0, f.clone())], &p).is_err());
    let changed = file("{halt 0,0,0}", &deployment(2, 0), 0, b"[]");
    assert!(InspectedDeployment::from_files(vec![(0, f), (1, changed)], &p).is_err());
}
#[test]
fn joint_handler_claims_have_no_digest_cycle_and_cannot_cross_cores() {
    use strata64::v1::metadata::Json;
    let p = MachineProfile::reference();
    let d = deployment(0, 0);
    let source = "{movi 1,0,6 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\n{eret 0,0,0}";
    let build = |source: &str, claims: Option<Json>| {
        let code = assemble(source, Default::default()).unwrap();
        fixture::build(&code, None, b"[]", Some(&d), |m| {
            if let Json::Array(regions) = m.get_mut("regions").unwrap()
                && let Json::Object(code) = &mut regions[0]
            {
                code.insert("privilege".into(), n(1));
            }
            m.insert(
                "handlers".into(),
                claims.unwrap_or_else(|| {
                    a(vec![o(vec![
                        ("pc", n(6)),
                        ("resume_contract_digest", s(&"00".repeat(32))),
                    ])])
                }),
            );
        })
    };
    let draft = InspectedDeployment::from_files(
        vec![(0, build(source, None)), (1, build(source, None))],
        &p,
    )
    .unwrap();
    let draft_inputs = AnalysisInputs::deployment_inputs(&draft, &p).unwrap();
    let r = analyze_state_model(&draft_inputs, &Default::default()).unwrap();
    let contracts = &r.checked.resume_contracts;
    assert_eq!(contracts.contracts().len(), 2);
    assert_ne!(
        contracts.contracts()[0].digest(),
        contracts.contracts()[1].digest()
    );
    let files = vec![
        (0, build(source, Some(contracts.metadata_for_core(Some(0))))),
        (1, build(source, Some(contracts.metadata_for_core(Some(1))))),
    ];
    let installed = InspectedDeployment::from_files(files, &p).unwrap();
    let input = AnalysisInputs::deployment_inputs(&installed, &p).unwrap();
    assert_ne!(draft.digest(), installed.digest());
    assert_eq!(
        draft_inputs.execution_content_identity(),
        input.execution_content_identity()
    );
    assert!(contracts.validate_persisted(&input).is_err());
    let checked = strata64::v1::verify::approval::check_v1(&input, &Default::default()).unwrap();
    assert!(checked.resume_metadata_validated);
    assert_eq!(
        checked.resume_contracts.execution_identity(),
        contracts.execution_identity()
    );
    let wrong = InspectedDeployment::from_files(
        vec![
            (0, build(source, Some(contracts.metadata_for_core(Some(1))))),
            (1, build(source, Some(contracts.metadata_for_core(Some(0))))),
        ],
        &p,
    )
    .unwrap();
    assert!(
        strata64::v1::verify::approval::check_v1(
            &AnalysisInputs::deployment_inputs(&wrong, &p).unwrap(),
            &Default::default()
        )
        .is_err()
    );
    // Alter an unreachable instruction in the other member: whole-deployment
    // contracts change even when the returning context's own bytes are identical.
    let changed = source.replace("{halt 0,0,0}", "{movi 8,0,0}");
    let stale = InspectedDeployment::from_files(
        vec![
            (0, build(source, Some(contracts.metadata_for_core(Some(0))))),
            (
                1,
                build(&changed, Some(contracts.metadata_for_core(Some(1)))),
            ),
        ],
        &p,
    )
    .unwrap();
    assert!(
        checked
            .resume_contracts
            .validate_persisted(&AnalysisInputs::deployment_inputs(&stale, &p).unwrap())
            .is_err()
    );
    println!("V1_JOINT_CONTRACT positives=1 swapped_rejections=1 member_rejections=1");
}
#[test]
fn independent_literal_arithmetic_oracle_challenges_per_core_claims() {
    let p = MachineProfile::reference();
    let mut seed = 0x8742u64;
    for case in 0..24 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let a0 = (seed >> 16) & 31;
        let a1 = (seed >> 24) & 31;
        let subtract = seed & 1 != 0;
        let expected = if subtract {
            a0.wrapping_sub(a1)
        } else {
            a0.wrapping_add(a1)
        };
        let source = format!(
            "{{movi 8,0,{a0}}}\n{{movi 9,0,{a1}}}\n{{{} 8,8,9}}\n{{halt 0,0,0}}",
            if subtract { "sub" } else { "add" }
        );
        let claim = |value| {
            a(vec![o(vec![
                ("kind", s("range")),
                ("pc", n(3)),
                ("register", n(8)),
                ("min", n(value)),
                ("max", n(value)),
                ("stride", n(1)),
            ])])
            .canonical()
        };
        let d = deployment(if case & 1 == 0 { 0 } else { 2 }, 0);
        let left = file("{halt 0,0,0}", &d, 0, b"[]");
        let joint = InspectedDeployment::from_files(
            vec![
                (0, left.clone()),
                (1, file(&source, &d, 0, &claim(expected))),
            ],
            &p,
        )
        .unwrap();
        analyze_state_model(
            &AnalysisInputs::deployment_inputs(&joint, &p).unwrap(),
            &Default::default(),
        )
        .unwrap();
        let forged = InspectedDeployment::from_files(
            vec![
                (0, left),
                (1, file(&source, &d, 0, &claim(expected.wrapping_add(1)))),
            ],
            &p,
        )
        .unwrap();
        assert!(
            analyze_state_model(
                &AnalysisInputs::deployment_inputs(&forged, &p).unwrap(),
                &Default::default()
            )
            .is_err()
        );
    }
    println!("V1_JOINT_ORACLE accepted=24 forged_rejections=24");
}
#[test]
fn disabled_physical_cores_keep_idle_opportunities_without_image_assignments() {
    use strata64::v1::metadata::Json;
    let p = MachineProfile::reference();
    for mode in [0, 2] {
        for enabled in [0, 1] {
            let mut d = parse_json(&deployment(mode, 0)).unwrap();
            if let Json::Object(m) = &mut d {
                for key in ["contexts", "ranges"] {
                    if let Json::Array(a) = m.get_mut(key).unwrap() {
                        a.retain(|item| item.get("core").unwrap().number().unwrap() == enabled);
                    }
                }
            }
            let f = file("{halt 0,0,0}", &d.canonical(), 0, b"[]");
            let joint = InspectedDeployment::from_files(vec![(enabled as u8, f)], &p).unwrap();
            let r = analyze_state_model(
                &AnalysisInputs::deployment_inputs(&joint, &p).unwrap(),
                &Default::default(),
            )
            .unwrap();
            assert!(r.unresolved_obligations.is_empty());
        }
    }
    println!("V1_JOINT_IDLE cases=4");
}
#[test]
fn deployment_cli_checks_relative_paths_and_never_exports_authority() {
    use std::{fs, process::Command};
    let p = MachineProfile::reference();
    let d = deployment(0, 0);
    let left = file("{halt 0,0,0}", &d, 0, b"[]");
    let right = file("{movi 8,0,7}\n{halt 0,0,0}", &d, 0, b"[]");
    let dir = std::env::temp_dir().join(format!("strata-joint-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("left.elf"), &left).unwrap();
    fs::write(dir.join("right.elf"), &right).unwrap();
    let manifest = o(vec![
        ("version", n(1)),
        ("profile_digest", s(&hex(&p.hash()))),
        ("deployment", parse_json(&d).unwrap()),
        (
            "images",
            a(vec![
                o(vec![
                    ("core", n(0)),
                    ("path", s("left.elf")),
                    ("sha256", s(&hex(&sha256(&left)))),
                ]),
                o(vec![
                    ("core", n(1)),
                    ("path", s("right.elf")),
                    ("sha256", s(&hex(&sha256(&right)))),
                ]),
            ]),
        ),
    ])
    .canonical();
    let path = dir.join("deployment.json");
    fs::write(&path, &manifest).unwrap();
    let export = std::path::Path::new("build/v1-joint-cli");
    fs::create_dir_all(export).unwrap();
    fs::write(export.join("left.elf"), &left).unwrap();
    fs::write(export.join("right.elf"), &right).unwrap();
    fs::write(export.join("deployment.json"), &manifest).unwrap();
    let run = |command| {
        Command::new(env!("CARGO_BIN_EXE_strata"))
            .arg(command)
            .arg(&path)
            .output()
            .unwrap()
    };
    let out = run("verify-v1");
    let enabled = strata64::v1::verify::approval::PRODUCTION_APPROVAL_ENABLED;
    assert_eq!(out.status.success(), enabled);
    let summary = parse_json(&out.stdout).unwrap();
    assert!(
        !summary
            .get("execution_approval")
            .unwrap()
            .boolean()
            .unwrap()
    );
    assert_eq!(summary.get("images").unwrap().array().unwrap().len(), 2);
    if enabled {
        assert!(summary.get("verified").unwrap().boolean().unwrap());
        assert_eq!(
            summary
                .get("approval_digest")
                .unwrap()
                .string()
                .unwrap()
                .len(),
            64
        );
        assert!(out.stderr.is_empty());
    } else {
        assert!(String::from_utf8_lossy(&out.stderr).contains("completion gate"));
    }
    let out = run("resume-contracts-v1");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        parse_json(&out.stdout)
            .unwrap()
            .get("images")
            .unwrap()
            .array()
            .unwrap()
            .len(),
        2
    );
    fs::write(dir.join("right.elf"), left).unwrap();
    let out = run("verify-v1");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("digest mismatch"));
    fs::remove_dir_all(dir).unwrap();
    println!("V1_JOINT_CLI summaries=2 stale_file_rejections=1 execution_approval=false");
}
