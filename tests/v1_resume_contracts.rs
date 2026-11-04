use strata64::v1::{
    assembly::assemble,
    image::InspectedImage,
    metadata::{Json, parse_canonical, sha256},
    profile::MachineProfile,
    verify::{analyze_state_model, analyze_v1, inputs::AnalysisInputs},
};
#[path = "support/v1_image.rs"]
mod fixture;
use fixture::{a, n, o, s};
const SIMPLE: &str =
    "{movi 1,0,6 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\n{eret 0,0,0}";
fn file(source: &str, handlers: &[usize], claims: Option<&Json>) -> Vec<u8> {
    let code = assemble(source, Default::default()).unwrap();
    fixture::build(&code, None, b"[]", None, |m| {
        if let Json::Array(regions) = m.get_mut("regions").unwrap()
            && let Json::Object(region) = &mut regions[0]
        {
            region.insert("privilege".into(), n(1));
        }
        m.insert(
            "handlers".into(),
            claims.cloned().unwrap_or_else(|| {
                a(handlers
                    .iter()
                    .map(|pc| {
                        o(vec![
                            ("pc", n(*pc as u64)),
                            ("resume_contract_digest", s(&"00".repeat(32))),
                        ])
                    })
                    .collect())
            }),
        );
    })
}
fn model(bytes: &[u8]) -> strata64::v1::verify::StateModelReport {
    let profile = MachineProfile::reference();
    let image = InspectedImage::parse(bytes, &profile).unwrap();
    analyze_state_model(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap()
}
#[test]
fn metadata_is_derived_then_rechecked_without_a_digest_fixed_point() {
    let profile = MachineProfile::reference();
    let original = file(SIMPLE, &[6], None);
    let draft = model(&original);
    assert!(!draft.checked.resume_metadata_validated);
    let derived = &draft.checked.resume_contracts;
    let c = &derived.contracts()[0];
    assert_eq!(c.handler_pc(), 6);
    assert!(c.entry_count() > 0 && c.resume_count() > 0 && derived.fact_count() > 0);
    assert_eq!(sha256(c.canonical_bytes()), c.digest());
    parse_canonical(c.canonical_bytes()).unwrap();
    for (digest, bytes) in derived.facts() {
        assert_eq!(sha256(bytes), digest);
        parse_canonical(bytes).unwrap();
    }
    let regenerated = file(SIMPLE, &[6], Some(&derived.metadata()));
    assert_ne!(original, regenerated);
    let inspected = InspectedImage::parse(&regenerated, &profile).unwrap();
    let inputs = AnalysisInputs::new(&inspected, &profile).unwrap();
    assert!(
        derived
            .validate_persisted(&inputs)
            .unwrap_err()
            .obligation
            .contains("binding")
    );
    let rechecked = analyze_state_model(&inputs, &Default::default()).unwrap();
    assert!(rechecked.checked.resume_metadata_validated);
    assert_eq!(
        derived.execution_identity(),
        rechecked.checked.resume_contracts.execution_identity()
    );
    assert_eq!(
        derived.metadata(),
        rechecked.checked.resume_contracts.metadata()
    );
    rechecked
        .checked
        .resume_contracts
        .validate_persisted(&inputs)
        .unwrap();
    // The recovery policy is now checked, but every return still requires the
    // concrete contract and this report is never executable image approval.
    let report = analyze_v1(&inspected, &profile, &Default::default()).unwrap();
    assert!(
        report
            .dynamic_checks
            .iter()
            .any(|c| c.kind == strata64::v1::verify::DynamicCheckKind::ResumeContract)
    );
}
#[test]
fn unused_and_tampered_handler_claims_are_still_checked() {
    let source = "{halt 0,0,0}\n{eret 0,0,0}";
    let bytes = file(source, &[1], None);
    let draft = model(&bytes);
    let c = &draft.checked.resume_contracts.contracts()[0];
    assert_eq!((c.entry_count(), c.resume_count()), (0, 0));
    assert!(
        draft.checked.handler_policy.handlers()[0]
            .sites()
            .is_empty()
    );
    let p = MachineProfile::reference();
    let bad = InspectedImage::parse(&bytes, &p).unwrap();
    assert_eq!(
        analyze_v1(&bad, &p, &Default::default())
            .unwrap_err()
            .obligation,
        "resume metadata"
    );
    let metadata = draft.checked.resume_contracts.metadata();
    assert!(
        model(&file(source, &[1], Some(&metadata)))
            .checked
            .resume_metadata_validated
    );
    let changed = file("{halt 0,0,0}\n{halt 0,0,0}", &[1], Some(&metadata));
    let changed = InspectedImage::parse(&changed, &p).unwrap();
    assert_eq!(
        analyze_v1(&changed, &p, &Default::default())
            .unwrap_err()
            .obligation,
        "resume metadata"
    );
    let mut forged = metadata;
    if let Json::Array(handlers) = &mut forged
        && let Json::Object(claim) = &mut handlers[0]
    {
        claim.insert("resume_contract_digest".into(), s(&"ff".repeat(32)));
    }
    assert!(
        !model(&file(source, &[1], Some(&forged)))
            .checked
            .resume_metadata_validated
    );
}
#[test]
fn original_handler_owns_eret_even_after_tvec_changes() {
    let source = "{movi 1,0,6 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\n{movi 2,0,10 [0]}\n{mov.rs 16,2,0}\n{eret 0,0,0}\n{halt 0,0,0}";
    let draft = model(&file(source, &[6, 10], None));
    let contracts = draft.checked.resume_contracts.contracts();
    assert!(contracts[0].entry_count() > 0 && contracts[0].resume_count() > 0);
    assert!(contracts[1].entry_count() > 0 && contracts[1].resume_count() == 0);
    let rechecked = model(&file(
        source,
        &[6, 10],
        Some(&draft.checked.resume_contracts.metadata()),
    ));
    assert!(rechecked.checked.resume_metadata_validated);
    assert_eq!(
        draft.checked.resume_contracts.metadata(),
        rechecked.checked.resume_contracts.metadata()
    );
}
#[test]
fn alternate_contract_keeps_original_fault_pc_separate_from_requested_restart() {
    let source = "{movi 1,0,6 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\n{movi 2,0,5}\n{mov.rs 17,2,0}\n{movi 2,0,2}\n{mov.rs 22,2,0}\n{eret 0,0,0}";
    let draft = model(&file(source, &[6], None));
    let contract = &draft.checked.resume_contracts.contracts()[0];
    let json = parse_canonical(contract.canonical_bytes()).unwrap();
    let returns = json.get("resumes").unwrap().array().unwrap();
    assert!(!returns.is_empty());
    for r in returns {
        assert!(r.get("alternate").unwrap().boolean().unwrap());
        assert_eq!(r.get("EPC").unwrap().number().unwrap(), 5);
        let hash =
            strata64::v1::metadata::digest(r.get("target").unwrap().string().unwrap()).unwrap();
        let target =
            parse_canonical(draft.checked.resume_contracts.fact_bytes(hash).unwrap()).unwrap();
        let saved = target
            .get("state")
            .unwrap()
            .get("contexts")
            .unwrap()
            .array()
            .unwrap()[0]
            .get("suspended")
            .unwrap();
        assert_eq!(saved.get("origin_pc").unwrap().number().unwrap(), 4);
        assert_eq!(saved.get("pc").unwrap().number().unwrap(), 5);
    }
    assert!(
        draft
            .checked
            .entries
            .iter()
            .filter(|e| e.execution() == "resume-fetch")
            .all(|e| e
                .fault()
                .is_some_and(|f| f.original_pc() == 4 && f.handler_entry() == Some(6)))
    );
}
#[test]
fn handler_contracts_keep_complete_joint_alternatives_for_multiple_contexts() {
    let profile = MachineProfile::reference();
    let deployment = o(vec![
        ("mode", n(2)),
        ("wait_budgets", a(vec![n(5); 4])),
        (
            "contexts",
            a((0..2)
                .map(|thread| o(vec![("core", n(0)), ("thread", n(thread)), ("entry", n(0))]))
                .collect()),
        ),
        (
            "ranges",
            a((0..2)
                .flat_map(|thread| {
                    [
                        o(vec![
                            ("core", n(0)),
                            ("thread", n(thread)),
                            ("kind", s("stack")),
                            ("base", n(32768 + thread * 32768)),
                            ("bytes", n(32768)),
                        ]),
                        o(vec![
                            ("core", n(0)),
                            ("thread", n(thread)),
                            ("kind", s("trap")),
                            ("base", n(524288 - (thread + 1) * 4096)),
                            ("bytes", n(4096)),
                        ]),
                    ]
                })
                .collect()),
        ),
    ])
    .canonical();
    let words = assemble(SIMPLE, Default::default()).unwrap();
    let bytes = fixture::build(&words, None, b"[]", Some(&deployment), |m| {
        if let Json::Array(regions) = m.get_mut("regions").unwrap()
            && let Json::Object(region) = &mut regions[0]
        {
            region.insert("privilege".into(), n(1));
        }
        m.insert(
            "handlers".into(),
            a(vec![o(vec![
                ("pc", n(6)),
                ("resume_contract_digest", s(&"00".repeat(32))),
            ])]),
        );
    });
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let report = analyze_state_model(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let contract =
        parse_canonical(report.checked.resume_contracts.contracts()[0].canonical_bytes()).unwrap();
    let entries = contract.get("entries").unwrap().array().unwrap();
    for thread in 0..2 {
        assert!(entries.iter().any(|e| {
            e.get("context").unwrap().array().unwrap()[1]
                .number()
                .unwrap()
                == thread
        }));
    }
    for (_, bytes) in report.checked.resume_contracts.facts() {
        let fact = parse_canonical(bytes).unwrap();
        assert_eq!(
            fact.get("state")
                .unwrap()
                .get("contexts")
                .unwrap()
                .array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            fact.get("state")
                .unwrap()
                .get("cores")
                .unwrap()
                .array()
                .unwrap()
                .len(),
            2
        );
    }
}
#[test]
fn cli_exports_metadata_for_authoring_and_never_claims_execution_approval() {
    let path = std::env::temp_dir().join(format!(
        "strata-resume-{}-{}.elf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&path, file(SIMPLE, &[6], None)).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_strata"))
        .arg("resume-contracts-v1")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = strata64::v1::metadata::parse_json(&output.stdout).unwrap();
    assert!(!output.get("execution_approval").unwrap().boolean().unwrap());
    assert!(!output.get("metadata_validated").unwrap().boolean().unwrap());
    assert_eq!(output.get("handlers").unwrap().array().unwrap().len(), 1);
    let unavailable = std::process::Command::new(env!("CARGO_BIN_EXE_strata"))
        .arg("resume-contracts-v1")
        .arg(&path)
        .args(["--proof-solver", "external"])
        .output()
        .unwrap();
    assert!(!unavailable.status.success());
    assert!(String::from_utf8_lossy(&unavailable.stderr).contains("unavailable"));
    std::fs::remove_file(path).unwrap();
}
