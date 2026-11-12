use strata64::v1::{
    assembly, decode,
    metadata::{Json, parse_json},
    profile::MachineProfile,
    verify::{analyze_state_model, analyze_v1, entry::EntryKind, inputs::AnalysisInputs},
};
#[path = "support/v1_image.rs"]
mod fixture;
use fixture::state_model_image as image;
#[test]
fn production_driver_visits_bootstrap_control_and_terminal_entries() {
    let p = MachineProfile::reference();
    let i = image("{movi 8,0,7}\n{halt 0,0,0}", 0, false, 5);
    let r = analyze_v1(&i, &p, &Default::default()).unwrap();
    assert_eq!(r.state_model_revision, 14);
    assert!(r.entries.iter().any(|e| e.kind() == EntryKind::Bootstrap));
    assert!(r.entries.iter().any(|e| e.kind() == EntryKind::ControlFlow));
    assert!(r.entries.iter().any(|e| e.execution() == "halted"));
}
#[test]
fn fault_handler_and_retry_are_checked_through_the_production_driver() {
    let p = MachineProfile::reference();
    let source =
        "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{eret 0,0,0}";
    let i = image(source, 0, true, 5);
    let r =
        analyze_state_model(&AnalysisInputs::new(&i, &p).unwrap(), &Default::default()).unwrap();
    assert!(!r.unresolved_obligations.is_empty());
    assert!(
        r.checked
            .entries
            .iter()
            .any(|e| e.kind() == EntryKind::HandlerAfterDrain && e.has_suspended_bank())
    );
    assert!(
        r.checked
            .entries
            .iter()
            .any(|e| e.kind() == EntryKind::Retry)
    );
    assert!(analyze_v1(&i, &p, &Default::default()).is_err());
}
#[test]
fn handler_double_fault_stops_without_a_second_saved_bank() {
    let p = MachineProfile::reference();
    let source = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{movi 2,0,0 [8192,0]}\n{ld.lsd 8,2,0}\n{nop.n 0,0,3}\n{halt 0,0,0}";
    let i = image(source, 0, true, 5);
    let r =
        analyze_state_model(&AnalysisInputs::new(&i, &p).unwrap(), &Default::default()).unwrap();
    assert!(
        r.checked
            .entries
            .iter()
            .any(|e| e.execution() == "double-fault" && e.has_suspended_bank())
    );
}
#[test]
fn original_timed_wait_and_fault_outcomes_survive_in_the_invariant_map() {
    let p = MachineProfile::reference();
    let i = image(
        "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
        1,
        false,
        5,
    );
    let r =
        analyze_state_model(&AnalysisInputs::new(&i, &p).unwrap(), &Default::default()).unwrap();
    let waits: Vec<_> = r.checked.entries.iter().filter_map(|e| e.wait()).collect();
    assert!(waits.iter().all(|w| w.original_budget() == Some(5)));
    assert!(waits.iter().any(|w| w.outcome() == "success"));
    assert!(waits.iter().any(|w| w.outcome() == "deadline"));
    assert!(waits.iter().any(|w| w.outcome() == "external-error"));
}
#[test]
fn long_waits_saturate_without_enumerating_the_budget() {
    let p = MachineProfile::reference();
    let i = image(
        "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
        1,
        false,
        u64::MAX,
    );
    let r =
        analyze_state_model(&AnalysisInputs::new(&i, &p).unwrap(), &Default::default()).unwrap();
    assert!(
        r.checked.unified_states < 3000,
        "{}",
        r.checked.unified_states
    );
    assert!(
        r.checked
            .entries
            .iter()
            .filter_map(|e| e.wait())
            .all(|w| w.original_budget() == Some(u64::MAX))
    );
}
#[test]
fn alternate_quiet_entry_is_a_modelled_obligation_not_approval() {
    let p = MachineProfile::reference();
    let source = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{movi 2,0,5}\n{mov.rs 17,2,0}\n{movi 2,0,2}\n{mov.rs 22,2,0}\n{eret 0,0,0}";
    let i = image(source, 0, true, 5);
    let r =
        analyze_state_model(&AnalysisInputs::new(&i, &p).unwrap(), &Default::default()).unwrap();
    assert!(
        r.checked
            .entries
            .iter()
            .any(|e| e.kind() == EntryKind::AlternateQuiet)
    );
    assert!(
        r.checked
            .resume_contracts
            .recovery_policy()
            .returns()
            .iter()
            .any(|s| s.kind() == strata64::v1::verify::resume::ResumeKind::QuietAlternate)
    );
    assert!(analyze_v1(&i, &p, &Default::default()).is_err());
}
#[test]
fn model_inputs_reject_a_different_profile() {
    let p = MachineProfile::reference();
    let i = image("{halt 0,0,0}", 0, false, 5);
    let mut j = parse_json(p.bytes()).unwrap();
    if let Json::Object(m) = &mut j
        && let Json::Object(w) = m.get_mut("writeback_ports").unwrap()
    {
        w.insert("scalar".into(), Json::Number(8));
    }
    let other = MachineProfile::parse(&j.canonical()).unwrap();
    assert!(AnalysisInputs::new(&i, &other).is_err());
    assert_eq!(
        decode(&assembly::assemble("{halt 0,0,0}", Default::default()).unwrap())
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn production_driver_rejects_expansion_retained_and_working_set_exhaustion() {
    use strata64::v1::verify::VerificationOptions;
    let p = MachineProfile::reference();
    let i = image("{movi 8,0,7}\n{halt 0,0,0}", 0, false, 5);
    let inputs = AnalysisInputs::new(&i, &p).unwrap();
    for (options, expected) in [
        (
            VerificationOptions {
                max_expansions: 1,
                ..Default::default()
            },
            "budget",
        ),
        (
            VerificationOptions {
                max_retained_bytes: 1,
                ..Default::default()
            },
            "memory",
        ),
        (
            VerificationOptions {
                max_transition_bytes: 1,
                ..Default::default()
            },
            "memory",
        ),
    ] {
        assert!(
            analyze_state_model(&inputs, &options)
                .unwrap_err()
                .obligation
                .contains(expected)
        );
    }
}
#[test]
fn ownership_unknown_is_an_explicit_state_and_cannot_grant_memory_access() {
    use strata64::v1::{
        deployment::ContextId,
        verify::inputs::{ControlIntent, ControlProposal},
    };
    let p = MachineProfile::reference();
    let i = fixture::state_model_image_with_owned(
        "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        0,
        false,
        5,
        true,
    );
    let proposals = [ControlProposal {
        context: ContextId { core: 0, thread: 0 },
        at_pc: 0,
        intent: ControlIntent::ForgetOwnership { base: 0 },
    }];
    let original = AnalysisInputs::new(&i, &p).unwrap();
    let changed = original.with_control_proposals(&proposals).unwrap();
    assert_ne!(original.identity(), changed.identity());
    let e = analyze_state_model(&changed, &Default::default()).unwrap_err();
    assert!(e.obligation.contains("ownership"));
    let i = fixture::state_model_image_with_owned("{halt 0,0,0}", 0, false, 5, true);
    let inputs = AnalysisInputs::new(&i, &p)
        .unwrap()
        .with_control_proposals(&proposals)
        .unwrap();
    let report = analyze_state_model(&inputs, &Default::default()).unwrap();
    // Conservative revocation is now checked rather than a blanket Step 3 gap.
    // The rejected load above must still fail; revocation grants no access.
    assert!(
        !report
            .unresolved_obligations
            .iter()
            .any(|s| s.contains("ownership"))
    );
    assert!(
        report
            .checked
            .entries
            .iter()
            .any(|e| e.execution() == "halted")
    );
}
