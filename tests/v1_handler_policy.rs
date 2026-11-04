use strata64::v1::{
    image::InspectedImage,
    profile::MachineProfile,
    verify::{
        StateModelReport, VerificationError, analyze_state_model, analyze_v1,
        handler::{HandlerEffect, POLICY_REVISION},
        inputs::AnalysisInputs,
    },
};
#[path = "support/v1_image.rs"]
mod fixture;

fn image(body: &str) -> InspectedImage {
    fixture::state_model_image(
        &format!(
            "{{movi 1,0,0 [0,0]}}\n{{mov.rs 16,1,0}}\n{{trap 0,0,0}}\n{{halt 0,0,0}}\nhandler:\n{body}"
        ),
        0,
        true,
        5,
    )
}
fn run(image: &InspectedImage) -> Result<StateModelReport, VerificationError> {
    let p = MachineProfile::reference();
    analyze_state_model(
        &AnalysisInputs::new(image, &p).unwrap(),
        &Default::default(),
    )
}

#[test]
fn every_special_dispatch_rejects_forbidden_handler_commands_before_effects() {
    let forbidden = [
        "{trap 0,0,0}",
        "{ldg.async 0,0,0}",
        "{ldg.wait 8,0,0}",
        "{fence 0,0,0}",
        "{dma.get 0,0,0 [0]}",
        "{dma.wait 0,0,0}",
        "{mbox.send 0,0,0}",
        "{mbox.recv 8,0,0}",
        "{stg 0,0,0}",
        "{sc.inv 0,0,0}",
        "{ld.s 8,0,0}",
        "{ld.a 8,0,0}",
        "{ld.c 8,0,0}",
        "{st.s 0,0,0}",
        "{scommit 0,0,0}",
        "{sabort 0,0,0}",
        "{chk.s 8,@done}",
        "{chk.a 8,@done}",
        "{bprep 1,@done}",
        "{bprep 1,@done}\n{nop.n 0,0,4}\n{br.reg 1,0,0}",
        "{lc.get 8,0,0}",
        "{lc.set 0,0,0}",
        "{loop.set 0,0,0}",
        "loop:\n{br.cloop @loop}",
        "loop:\n{br.ctop @loop}",
        "{mov.sr 8,2,0}",
        "{mov.sr 8,3,0}",
        "{mov.sr 8,4,0}",
        "{mov.rs 2,0,0}",
        "{mov.rs 3,0,0}",
        "{mov.rs 4,0,0}",
    ];
    for body in forbidden {
        let i = image(&format!("{body}\ndone:\n{{halt 0,0,0}}"));
        let e = run(&i).unwrap_err();
        assert_eq!(e.obligation, "handler subset", "{body}: {e}");
        assert!(e.context.is_some() && e.pc.is_some() && e.detail.contains("syllable"));
        assert!(e.remedy.contains("outside the handler"));
        assert!(analyze_v1(&i, &MachineProfile::reference(), &Default::default()).is_err());
    }
    println!(
        "V1_HANDLER_ADMISSION forbidden_dispatch_cases={}",
        forbidden.len()
    );
}

#[test]
fn a_known_dynamic_fault_cannot_hide_a_forbidden_operation_in_its_bundle() {
    let i = image("{movi 2,0,0 [8192,0]}\n{ld.lsd 8,2,0; ldg.async 0,0,0}\n{halt 0,0,0}");
    let e = run(&i).unwrap_err();
    assert_eq!(e.obligation, "handler subset", "{e}");
    assert!(e.detail.contains("ldg.async"));
}

#[test]
fn inactive_forbidden_commands_are_ignored_but_unknown_guards_require_safety() {
    let i = image("{(p1) ld.s 8,0,0}\n{halt 0,0,0}");
    let accepted = run(&i).unwrap();
    assert!(
        accepted
            .checked
            .entries
            .iter()
            .any(|e| e.execution() == "halted")
    );
    let unknown =
        image("{ld.lsd 8,4,0}\n{nop.n 0,0,3}\n{cmp.eq 2,8,0}\n{(p2) ld.s 9,0,0}\n{halt 0,0,0}");
    assert_eq!(run(&unknown).unwrap_err().obligation, "handler subset");
}

#[test]
fn allowed_arithmetic_local_stack_and_special_access_have_checked_policy_evidence() {
    let i = image(
        "{movi 2,0,32 [0]}\n{sub 7,7,2}\n{st.lsd 8,7,0}\n{ld.lsd 9,7,0}\n{nop.n 0,0,3}\n{mul 10,9,9}\n{fadd 1,0,0 [0]}\n{vadd 2,0,0 [3]}\n{crc32c 11,8,9}\n{nop.n 0,0,16}\n{mov.sr 12,18,0}\n{mov.rs 28,0,0}\n{halt 0,0,0}",
    );
    let r = run(&i).unwrap();
    let policy = &r.checked.handler_policy;
    let p = MachineProfile::reference();
    assert_eq!(
        policy.identity(),
        AnalysisInputs::new(&i, &p).unwrap().identity()
    );
    assert_eq!(policy.revision(), POLICY_REVISION);
    assert_eq!(policy.handlers().len(), 1);
    assert!(!policy.handlers()[0].sites().is_empty());
    let effects: std::collections::BTreeSet<_> = policy.handlers()[0]
        .sites()
        .iter()
        .flat_map(|s| s.effects().iter().copied())
        .collect();
    for expected in [
        HandlerEffect::Arithmetic,
        HandlerEffect::LocalMemory,
        HandlerEffect::SpecialRead,
        HandlerEffect::SpecialWrite,
        HandlerEffect::DirectControl,
    ] {
        assert!(effects.contains(&expected), "{expected:?}: {policy:?}");
    }
    assert!(
        !r.unresolved_obligations
            .iter()
            .any(|s| s.contains("runtime resume"))
    );
    assert!(analyze_v1(&i, &p, &Default::default()).is_err());
}

#[test]
fn handlers_can_call_and_return_using_their_separate_unprepared_branch_bank() {
    let i = image("{br.call @helper}\n{halt 0,0,0}\nhelper:\n{movi 8,0,7}\n{br.ret 0,0,0}");
    let r = run(&i).unwrap();
    let sites = r.checked.handler_policy.handlers()[0].sites();
    assert_eq!(sites.len(), 4);
    assert!(
        sites
            .iter()
            .all(|s| s.context().core == 0 && s.context().thread == 0)
    );
    assert!(
        r.checked
            .entries
            .iter()
            .any(|e| e.execution() == "halted" && e.has_suspended_bank())
    );
    assert!(
        r.checked
            .dynamic_checks
            .iter()
            .any(|c| c.kind == strata64::v1::verify::DynamicCheckKind::ReturnMembership)
    );
}

#[test]
fn handler_privilege_cannot_be_dropped_and_trap_memory_cannot_escape_ownership() {
    let drop = image("{mov.rs 23,0,0}\n{halt 0,0,0}");
    assert_eq!(run(&drop).unwrap_err().obligation, "handler privilege");
    let no_op = image("{movi 8,0,1}\n{mov.rs 23,8,0}\n{halt 0,0,0}");
    run(&no_op).unwrap();
    let escape = image("{st.lsd 8,0,0}\n{halt 0,0,0}");
    assert_eq!(run(&escape).unwrap_err().obligation, "deployment ownership");
    // An invalid special value is still an ordinary architectural fault.
    let invalid = image("{movi 8,0,2}\n{mov.rs 23,8,0}\n{halt 0,0,0}");
    assert!(
        run(&invalid)
            .unwrap()
            .checked
            .entries
            .iter()
            .any(|e| e.execution() == "double-fault")
    );
}

#[test]
fn saved_loop_state_repairs_are_distinct_from_forbidden_trap_bank_aliases() {
    let i = image(
        "{movi 8,0,8 [3]}\n{mov.rs 32,8,0}\n{movi 9,0,7}\n{mov.rs 33,9,0}\n{mov.sr 10,33,0}\n{halt 0,0,0}",
    );
    let r = run(&i).unwrap();
    assert!(
        !r.unresolved_obligations
            .iter()
            .any(|s| s.contains("saved-state repairs"))
    );
    assert!(
        r.checked.handler_policy.handlers()[0]
            .sites()
            .iter()
            .any(|s| s.effects().contains(&HandlerEffect::SpecialWrite))
    );
}

#[test]
fn native_calls_and_eret_cannot_leave_pending_trap_bank_results() {
    let pending_call =
        image("{mul 8,0,0}\n{br.call @helper}\n{halt 0,0,0}\nhelper:\n{br.ret 0,0,0}");
    assert_eq!(run(&pending_call).unwrap_err().obligation, "quiet point");
    let pending_return = image("{ld.lsd 8,4,0}\n{eret 0,0,0}");
    assert_eq!(run(&pending_return).unwrap_err().obligation, "resume entry");
}
