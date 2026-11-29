#[path = "support/v1_image.rs"]
mod fixture;

use std::collections::BTreeMap;
use strata64::v1::{
    assembly::assemble,
    deployment::ContextId,
    diagnostic::{TagIdentity, TagKind},
    execution::{AddressSpace, EventKind, ExternalEvent, MemoryBytes, RequestKey, RequestOutcome},
    image::InspectedImage,
    metadata::{parse_canonical, parse_json},
    profile::MachineProfile,
    profiling::{FORMAT_VERSION, profile_replay},
    verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
};

const CONTEXT: ContextId = ContextId { core: 0, thread: 0 };
const DMA: &str = "{movi 2,0,16}
{dma.get 0,0,2 [0]}
{dma.wait 0,0,0}
{st.lsb 2,0,0}
{halt 0,0,0}";

fn approval(source: &str) -> VerifiedDeployment {
    let profile = MachineProfile::reference();
    let image = fixture::state_model_image(source, 0, false, 10);
    verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap()
}

fn seed(value: u8) -> Vec<MemoryBytes> {
    vec![MemoryBytes {
        space: AddressSpace::Dram,
        base: 0,
        bytes: vec![value; 16],
    }]
}

fn completion(cycle: u128) -> ExternalEvent {
    ExternalEvent {
        cycle,
        kind: EventKind::Response {
            request: RequestKey {
                context: CONTEXT,
                tag: TagIdentity {
                    bank: TagKind::Dma,
                    index: 0,
                    generation: 1,
                },
                sequence: 1,
            },
            outcome: RequestOutcome::Success(vec![]),
        },
    }
}

#[test]
fn profile_counts_issued_bundles_waits_and_visible_dma_bytes() {
    let approved = approval(DMA);
    let run = || profile_replay(approved.clone(), seed(37), vec![completion(8)], 30).unwrap();
    let evidence = run();
    assert_eq!(evidence.canonical_json(), run().canonical_json());
    assert_eq!(evidence.binding.installation.approval, approved.digest());
    assert_eq!(
        evidence.binding.installation.profile,
        approved.profile().hash()
    );
    assert_eq!(
        evidence.deployment_digest,
        approved.images()[0].image().deployment().hash()
    );
    assert_eq!(
        evidence.image_digests,
        BTreeMap::from([(0, approved.images()[0].image().digest())])
    );
    let context = &evidence.contexts[&CONTEXT];
    assert_eq!(
        context.bundle_issues,
        BTreeMap::from([(0, 1), (1, 1), (3, 1), (4, 1), (5, 1)])
    );
    assert_eq!(context.wait_publications, 1);
    assert_eq!(
        context.published_bytes,
        BTreeMap::from([(AddressSpace::Local(0), 17)])
    );
    let json = parse_canonical(&evidence.canonical_json()).unwrap();
    assert_eq!(
        json.object().unwrap()["version"].number().unwrap(),
        FORMAT_VERSION
    );
    for (memory, cycle) in [(seed(38), 8), (seed(37), 9)] {
        let changed =
            profile_replay(approved.clone(), memory, vec![completion(cycle)], 30).unwrap();
        assert_eq!(changed.contexts, evidence.contexts);
        assert_ne!(changed.scenario_digest, evidence.scenario_digest);
    }
}

#[test]
fn profile_rejects_partial_runs_and_unconsumed_events() {
    let approved = approval(DMA);
    let too_short = profile_replay(approved, seed(37), vec![completion(8)], 4).unwrap_err();
    assert!(too_short.contains("boundary limit"), "{too_short}");

    let idle = approval("{halt 0,0,0}");
    let trailing = profile_replay(idle, vec![], vec![completion(8)], 30).unwrap_err();
    assert!(
        trailing.contains("before all external events"),
        "{trailing}"
    );
    let stops = approval("{movi 1,0,1}\n{ld.lsd 8,1,0}\n{halt 0,0,0}");
    let fault = profile_replay(stops, vec![], vec![], 30).unwrap_err();
    assert!(fault.contains("Data"), "{fault}");
}

#[test]
fn profile_separates_identical_pcs_on_different_cores() {
    let profile = MachineProfile::reference();
    let words = assemble(
        "{movi 3,0,2}\n{lc.set 0,3,0}\nbody:\n{st.lsb 3,0,0}\n{br.cloop @body}\n{halt 0,0,0}",
        profile.bundle_limits(),
    )
    .unwrap();
    let deployment = parse_json(
        br#"{
        "contexts": [{"core":0,"entry":0,"thread":0}, {"core":1,"entry":0,"thread":0}],
        "mode": 0,
        "ranges": [
            {"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},
            {"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},
            {"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0},
            {"base":32768,"bytes":32768,"core":1,"kind":"stack","thread":0},
            {"base":0,"bytes":4096,"core":1,"kind":"arena","thread":0},
            {"base":520192,"bytes":4096,"core":1,"kind":"trap","thread":0}
        ],
        "wait_budgets": [5,5,5,5]
    }"#,
    )
    .unwrap()
    .canonical();
    let bytes = fixture::build(&words, None, b"[]", Some(&deployment), |_| {});
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approved = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let report = profile_replay(approved, vec![], vec![], 30).unwrap();
    assert_eq!(report.contexts.len(), 2);
    for core in [0, 1] {
        let context = &report.contexts[&ContextId { core, thread: 0 }];
        assert_eq!(
            context.bundle_issues,
            BTreeMap::from([(0, 1), (1, 1), (2, 3), (3, 3), (4, 1)])
        );
        assert_eq!(
            context.published_bytes,
            BTreeMap::from([(AddressSpace::Local(core), 3)])
        );
        assert_eq!(report.image_digests[&core], image.digest());
    }
}

#[test]
fn profile_cli_emits_the_verified_replay_artifact() {
    use std::{fs, process::Command};
    let profile = MachineProfile::reference();
    let words = assemble("{halt 0,0,0}", profile.bundle_limits()).unwrap();
    let bytes = fixture::fixture(&words, |_| {});
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approved = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let expected = profile_replay(approved, vec![], vec![], 10)
        .unwrap()
        .canonical_json();
    let file =
        std::env::temp_dir().join(format!("strata-replay-profile-{}.elf", std::process::id()));
    fs::write(&file, bytes).unwrap();
    let run = |max_cycles: &str| {
        Command::new(env!("CARGO_BIN_EXE_strata"))
            .arg("profile-v1")
            .arg(&file)
            .args(["--max-cycles", max_cycles])
            .output()
            .unwrap()
    };
    let successful = run("10");
    let exhausted = run("0");
    fs::write(&file, b"not a verified image").unwrap();
    let malformed = run("10");
    fs::remove_file(&file).unwrap();
    assert!(successful.status.success(), "{successful:?}");
    assert_eq!(successful.stdout, expected);
    assert!(
        !exhausted.status.success() && exhausted.stdout.is_empty(),
        "{exhausted:?}"
    );
    assert!(
        !malformed.status.success() && malformed.stdout.is_empty(),
        "{malformed:?}"
    );
}
