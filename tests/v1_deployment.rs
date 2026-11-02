use strata64::v1::{
    Instruction, Opcode,
    deployment::{Deployment, ProofInputs},
    metadata::{Json, parse_json},
    profile::MachineProfile,
    structure::ProgramStructure,
};
fn canonical(s: &str) -> Vec<u8> {
    parse_json(s.as_bytes()).unwrap().canonical()
}
fn valid() -> Vec<u8> {
    canonical(
        r#"{"mode":2,"wait_budgets":[600,600,600,600],"contexts":[{"core":0,"thread":0,"entry":0},{"core":0,"thread":1,"entry":0}],"ranges":[{"core":0,"thread":0,"base":32768,"bytes":32768,"kind":"stack"},{"core":0,"thread":0,"base":520192,"bytes":4096,"kind":"trap"},{"core":0,"thread":1,"base":65536,"bytes":32768,"kind":"stack"},{"core":0,"thread":1,"base":516096,"bytes":4096,"kind":"trap"}]}"#,
    )
}
#[test]
fn deployment_binds_four_budgets_ownership_and_entries() {
    let p = MachineProfile::reference();
    let raw = valid();
    let d = Deployment::parse(&raw, &p).unwrap();
    assert_eq!(d.mode(), 2);
    assert_eq!(d.waits(), [600; 4]);
    assert_eq!(d.entries().len(), 2);
    assert_eq!(d.ranges().len(), 4);
    assert_eq!(d.bytes(), raw);
    assert_eq!(d.hash(), strata64::v1::metadata::sha256(&raw));
    let w = Instruction::new(Opcode::Halt, 0, 0, 0, 0, vec![])
        .unwrap()
        .encode(true)
        .unwrap();
    let s = ProgramStructure::analyze(&[(0, w)], &[0], &p).unwrap();
    d.validate_entries(&s).unwrap();
}
#[test]
fn malformed_deployments_reject_duplicate_disabled_and_overlapping_resources() {
    let p = MachineProfile::reference();
    for (key, value) in [
        ("mode", Json::Number(8)),
        ("wait_budgets", Json::Array(vec![Json::Number(600); 5])),
        ("wait_budgets", Json::Array(vec![Json::Number(0); 4])),
        ("contexts", Json::Array(vec![])),
        ("ranges", Json::Array(vec![])),
    ] {
        let mut j = parse_json(&valid()).unwrap();
        if let Json::Object(ref mut m) = j {
            m.insert(key.into(), value);
        }
        assert!(Deployment::parse(&j.canonical(), &p).is_err());
    }
    for (index, key, value) in [
        (0, "bytes", u64::MAX),
        (0, "base", 32769),
        (2, "base", 32768),
        (3, "base", 520192),
        (0, "core", 2),
        (0, "thread", 2),
    ] {
        let mut j = parse_json(&valid()).unwrap();
        if let Json::Object(ref mut m) = j
            && let Json::Array(a) = m.get_mut("ranges").unwrap()
            && let Json::Object(r) = &mut a[index]
        {
            r.insert(key.into(), Json::Number(value));
        }
        assert!(
            Deployment::parse(&j.canonical(), &p).is_err(),
            "{index}/{key}"
        );
    }
    let mut j = parse_json(&valid()).unwrap();
    if let Json::Object(ref mut m) = j
        && let Json::Array(a) = m.get_mut("contexts").unwrap()
    {
        a.swap(0, 1);
    }
    assert!(Deployment::parse(&j.canonical(), &p).is_err());
}
#[test]
fn proof_input_shapes_are_strict_but_claims_are_not_trusted() {
    let p = MachineProfile::reference();
    let bytes = canonical(
        r#"[{"kind":"range","pc":0,"register":4,"min":8,"max":16,"stride":8},{"kind":"loop_bound","header":0,"latch":0,"max_backedges":18446744073709551615},{"kind":"speculation","load_pc":0,"check_pc":0,"bounds_pc":0}]"#,
    );
    let input = ProofInputs::parse(&bytes, &p).unwrap();
    assert_eq!(input.inputs().len(), 3);
    assert_eq!(input.bytes(), bytes);
    assert_eq!(input.hash(), strata64::v1::metadata::sha256(&bytes));
    // The contradiction below is structurally parseable. It must be independently
    // rejected by proof validation, not used to override the program's actual r4.
    let w = Instruction::new(Opcode::Halt, 0, 0, 0, 0, vec![])
        .unwrap()
        .encode(true)
        .unwrap();
    let s = ProgramStructure::analyze(&[(0, w)], &[0], &p).unwrap();
    input.validate_locations(&s).unwrap();
    assert!(ProofInputs::parse(b"[]", &p).unwrap().inputs().is_empty());
    for text in [
        r#"[{"kind":"range","pc":0,"register":64,"min":0,"max":1,"stride":1}]"#,
        r#"[{"kind":"range","pc":0,"register":0,"min":2,"max":1,"stride":1}]"#,
        r#"[{"kind":"range","pc":0,"register":0,"min":0,"max":1,"stride":0}]"#,
        r#"[{"kind":"range","pc":0,"register":0,"min":0,"max":1,"stride":1,"trust":true}]"#,
        r#"[{"kind":"trusted"}]"#,
        r#"[{"kind":"disjoint","pc":0,"left_slot":0,"right_slot":0}]"#,
    ] {
        assert!(ProofInputs::parse(&canonical(text), &p).is_err());
    }
    let bad = ProofInputs::parse(
        &canonical(r#"[{"kind":"disjoint","pc":0,"left_slot":0,"right_slot":1}]"#),
        &p,
    )
    .unwrap();
    assert!(bad.validate_locations(&s).is_err());
}
#[test]
fn arbitrary_deployment_and_proof_bytes_never_panic() {
    let p = MachineProfile::reference();
    let mut n = 0x19aabbaaff33dd45u64;
    for size in 0..5000 {
        let mut bytes = vec![];
        for _ in 0..size % 70 {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            bytes.push(n as u8);
        }
        let _ = Deployment::parse(&bytes, &p);
        let _ = ProofInputs::parse(&bytes, &p);
    }
}
