use strata64::v1::{
    assembly::assemble,
    deployment::ContextId,
    image::InspectedImage,
    metadata::{Json, parse_json},
    profile::MachineProfile,
    verify::inputs::{AnalysisInputs, ControlIntent, ControlProposal},
};
#[path = "support/v1_image.rs"]
mod fixture;
use fixture::{a, n, o, s};
fn identity(image: &InspectedImage) -> strata64::v1::verify::binding::ExecutionContentIdentity {
    AnalysisInputs::new(image, &MachineProfile::reference())
        .unwrap()
        .execution_content_identity()
}
#[test]
fn resume_claims_change_exact_image_binding_without_a_content_hash_fixed_point() {
    let p = MachineProfile::reference();
    let code = assemble("{halt 0,0,0}\n{halt 0,0,0}", Default::default()).unwrap();
    let image = |digest: &str, pc| {
        let bytes = fixture::fixture(&code, |m| {
            if let Json::Array(regions) = m.get_mut("regions").unwrap()
                && let Json::Object(region) = &mut regions[0]
            {
                region.insert("privilege".into(), n(1));
            }
            m.insert(
                "handlers".into(),
                a(vec![o(vec![
                    ("pc", n(pc)),
                    ("resume_contract_digest", s(digest)),
                ])]),
            );
        });
        InspectedImage::parse(&bytes, &p).unwrap()
    };
    let before = image(&"00".repeat(32), 1);
    let changed_claim = image(&"ab".repeat(32), 1);
    assert_ne!(before.digest(), changed_claim.digest());
    assert_ne!(
        AnalysisInputs::new(&before, &p).unwrap().identity(),
        AnalysisInputs::new(&changed_claim, &p).unwrap().identity()
    );
    assert_eq!(identity(&before), identity(&changed_claim));
    assert_eq!(identity(&before).format_version(), 2);
    assert_ne!(identity(&before), identity(&image(&"00".repeat(32), 0)));
}
#[test]
fn materialized_data_code_addresses_and_flags_are_bound_independently_of_file_layout() {
    let p = MachineProfile::reference();
    let code = assemble("{halt 0,0,0}", Default::default()).unwrap();
    let file = fixture::fixture_data(&code, Some(&[0]), |_| {});
    let image = InspectedImage::parse(&file, &p).unwrap();
    // These different ELF file tails materialize precisely the same 64 zeroes.
    let other_tail =
        InspectedImage::parse(&fixture::fixture_data(&code, Some(&[0, 0]), |_| {}), &p).unwrap();
    assert_ne!(image.digest(), other_tail.digest());
    assert_eq!(identity(&image), identity(&other_tail));
    let data =
        InspectedImage::parse(&fixture::fixture_data(&code, Some(&[1]), |_| {}), &p).unwrap();
    assert_ne!(identity(&image), identity(&data));
    let mut read_only = file;
    fixture::put32(&mut read_only, 176 + 4, 4);
    assert_ne!(
        identity(&image),
        identity(&InspectedImage::parse(&read_only, &p).unwrap())
    );
    let moved_file = fixture::fixture_data(&code, Some(&[0]), |m| {
        if let Json::Array(regions) = m.get_mut("regions").unwrap()
            && let Json::Object(data) = &mut regions[1]
        {
            data.insert("base".into(), n(256));
        }
    });
    let mut moved_file = moved_file;
    fixture::put64(&mut moved_file, 176 + 16, 256);
    fixture::put64(&mut moved_file, 176 + 24, 256);
    assert_ne!(
        identity(&image),
        identity(&InspectedImage::parse(&moved_file, &p).unwrap())
    );
    let changed_code = assemble("{movi 8,0,1}\n{halt 0,0,0}", Default::default()).unwrap();
    let changed = InspectedImage::parse(
        &fixture::fixture_data(&changed_code, Some(&[0]), |_| {}),
        &p,
    )
    .unwrap();
    assert_ne!(identity(&image), identity(&changed));
}
#[test]
fn deployment_proofs_overlays_and_analysis_control_intentions_are_bound() {
    let p = MachineProfile::reference();
    let code = assemble("{halt 0,0,0}", Default::default()).unwrap();
    let plain =
        InspectedImage::parse(&fixture::build(&code, None, b"[]", None, |_| {}), &p).unwrap();
    let annotated = InspectedImage::parse(
        &fixture::build(
            &code,
            None,
            br#"[{"kind":"range","max":0,"min":0,"pc":0,"register":8,"stride":1}]"#,
            None,
            |_| {},
        ),
        &p,
    )
    .unwrap();
    assert_ne!(identity(&plain), identity(&annotated));
    let mut deployment = parse_json(plain.deployment().bytes()).unwrap();
    if let Json::Object(d) = &mut deployment {
        d.insert("mode".into(), n(2));
    }
    let fixed = InspectedImage::parse(
        &fixture::build(&code, None, b"[]", Some(&deployment.canonical()), |_| {}),
        &p,
    )
    .unwrap();
    assert_ne!(identity(&plain), identity(&fixed));
    let overlay = InspectedImage::parse(
        &fixture::build(&code, None, b"[]", None, |m| {
            let digest = m["regions"].array().unwrap()[0]
                .get("sha256")
                .unwrap()
                .clone();
            m.insert(
                "overlays".into(),
                a(vec![o(vec![
                    ("region_id", n(0)),
                    ("global_source", n(128)),
                    ("byte_count", n(4)),
                    ("sha256", digest),
                    ("entry_targets", a(vec![n(0)])),
                ])]),
            );
        }),
        &p,
    )
    .unwrap();
    assert_ne!(identity(&plain), identity(&overlay));
    let owned = fixture::state_model_image_with_owned("{halt 0,0,0}", 0, false, 5, true);
    let inputs = AnalysisInputs::new(&owned, &p).unwrap();
    let proposals = [ControlProposal {
        context: ContextId { core: 0, thread: 0 },
        at_pc: 0,
        intent: ControlIntent::ForgetOwnership { base: 0 },
    }];
    assert_ne!(
        inputs.execution_content_identity(),
        inputs
            .with_control_proposals(&proposals)
            .unwrap()
            .execution_content_identity()
    );
}
