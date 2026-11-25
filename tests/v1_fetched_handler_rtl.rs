#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{build_bench, build_bench_in, compare, executable, local};
use strata64::v1::{
    assembly,
    deployment::{Deployment, ProofInputs},
    diagnostic::Cause,
    execution::AddressSpace,
    image::{Handler, InspectedImage},
    image_writer::{ImageSegment, ImageSpec, SegmentContents},
    profile::MachineProfile,
    rtl_scalar::{FetchProfile, HandlerFetchLayout, ScalarFetchImage},
    verify::{analyze_state_model, inputs::AnalysisInputs, verify_v1},
};

const HANDLERS: FetchProfile = FetchProfile::HandlerDispatch;
const HANDLER_ENTRY: usize = 64;
const BOOT: &str = "{movi 1,0,0 [1]; movi 2,0,7}\n{mov.rs 16,1,0}\n";

fn handler_image(user: &str, service: &str, profile: &MachineProfile) -> Vec<u8> {
    let deployment = Deployment::parse(
        br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":65536,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":65536,"core":0,"kind":"arena","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[64,64,64,64]}"#,
        profile,
    ).unwrap();
    let proof = ProofInputs::parse(b"[]", profile).unwrap();
    let segments = [
        ImageSegment {
            id: 0,
            base: 0,
            supervisor: false,
            contents: SegmentContents::Code(
                assembly::assemble(user, profile.bundle_limits()).unwrap(),
            ),
        },
        ImageSegment {
            id: 1,
            base: HANDLER_ENTRY as u64,
            supervisor: true,
            contents: SegmentContents::Code(
                assembly::assemble(service, profile.bundle_limits()).unwrap(),
            ),
        },
    ];
    let emit = |digest| {
        ImageSpec {
            entry: 0,
            core: None,
            segments: &segments,
            handlers: &[Handler {
                pc: HANDLER_ENTRY,
                claimed_resume_digest: digest,
            }],
            overlays: &[],
            deployment: &deployment,
            proofs: &proof,
        }
        .emit(profile)
        .unwrap()
    };
    let draft = InspectedImage::parse(&emit([0; 32]), profile).unwrap();
    let report = analyze_state_model(
        &AnalysisInputs::new(&draft, profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    emit(report.checked.resume_contracts.contracts()[0].digest())
}

#[test]
fn supervisor_dispatch_uses_a_clean_trap_bank_and_retains_user_state() {
    let (work, bench) = build_bench(HANDLERS);
    let profile = MachineProfile::reference();
    let user = format!(
        "{BOOT}
        {{movi 5,0,1}}
        {{mov.rs 4,5,0}}
        {{st.s 2,0,0 [0,8]}}
        {{mul 32,2,2; vbcast 16,2,0 [3]}}
        {{trap 0,0,0}}
        {{sabort 0,0,0}}
        {{halt 0,0,0}}
    "
    );
    let service = "
        {mov.sr 10,18,0; mov.sr 11,17,0}
        {mov.sr 12,20,0; mov.sr 13,21,0}
        {mov.sr 14,22,0; mov.sr 15,16,0}
        {st.lsd 10,4,0}
        {halt 0,0,0}
    ";
    let bytes = handler_image(&user, service, &profile);
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let payload = ScalarFetchImage::from_verified_for(&approval, HANDLERS).unwrap();
    let layout = payload.handler().unwrap();
    assert_eq!(
        layout,
        HandlerFetchLayout {
            user_words: assembly::assemble(&user, profile.bundle_limits())
                .unwrap()
                .len() as u32,
            entry: 64,
            stack_floor: 520192,
            stack_top: 524288,
        }
    );
    assert!(
        payload.words()[layout.user_words as usize..64]
            .iter()
            .all(|&word| word == 0)
    );
    assert!(ScalarFetchImage::from_verified_for(&approval, FetchProfile::TrapRecord).is_err());
    let run = compare(
        (&work, &bench, HANDLERS),
        "supervisor-dispatch-clean-bank",
        &bytes,
        None,
        vec![local(8, &[3, 0])],
    );
    let active = &run.snapshot.contexts[0];
    let user = active.suspended.as_ref().unwrap();
    assert_eq!((user.fault.detected_cycle, user.fault.ready_cycle), (7, 9));
    assert_eq!(user.bank.registers.scalar[33], 49);
    assert_eq!(user.bank.registers.vector[17], [(7u64 << 32) | 7; 4]);
    assert_eq!(user.bank.registers.rrb, 1);
    assert_eq!(active.bank.registers.scalar[33], 0);
    assert_eq!(active.bank.registers.vector[17], [0; 4]);
    assert_eq!(active.bank.registers.rrb, 0);
    assert_eq!(
        active.bank.registers.scalar[10..16],
        [10, user.pc as u64, 7, 9, 1, 64]
    );
    let memory = run
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(memory.bytes[520192], 10);
    assert_eq!(memory.bytes[8], 3);
    println!("V1_HANDLER_BANK retained_store_epoch=true saved_physical_mapping=true");
}

#[test]
fn supervisor_handler_calls_use_its_own_branch_bank() {
    let (work, bench) = build_bench_in(HANDLERS, "-call");
    let profile = MachineProfile::reference();
    let bytes = handler_image(
        &format!("{BOOT}{{bprep 0,@end}}\n{{trap 0,0,0}}\nend:\n{{halt 0,0,0}}"),
        "{br.call @sub}\n{halt 0,0,0}\nsub:\n{movi 10,0,23}\n{br.ret 0,0,0}",
        &profile,
    );
    let run = compare(
        (&work, &bench, HANDLERS),
        "handler-native-call",
        &bytes,
        None,
        vec![],
    );
    let active = &run.snapshot.contexts[0];
    assert_eq!(active.bank.registers.scalar[10], 23);
    assert_eq!(active.bank.registers.branch[0], 65);
    assert_eq!(
        active.suspended.as_ref().unwrap().bank.registers.branch[0],
        7
    );
    let saved = active.suspended.as_ref().unwrap();
    assert_eq!(saved.bank.preparations.len(), 1);
    assert_eq!(saved.bank.preparations[0].pc, 7);
    println!("V1_HANDLER_CALL local_native_return=true suspended_preparation_retained=true");
}

#[test]
fn fault_in_supervisor_handler_stops_without_redispatch() {
    let (work, bench) = build_bench_in(HANDLERS, "-double");
    let profile = MachineProfile::reference();
    let bytes = handler_image(
        &format!("{BOOT}{{trap 0,0,0}}\n{{halt 0,0,0}}"),
        "{addi 1,4,1}\n{ld.lsd 10,1,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        &profile,
    );
    let run = compare(
        (&work, &bench, HANDLERS),
        "handler-double-fault",
        &bytes,
        Some(Cause::DoubleFault),
        vec![],
    );
    assert_eq!(
        run.snapshot.contexts[0]
            .suspended
            .as_ref()
            .unwrap()
            .fault
            .cause,
        Cause::Trap
    );
    println!("V1_HANDLER_DOUBLE_FAULT original_cause_retained=true");
}

#[test]
fn handler_profile_preserves_host_traps_when_tvec_is_zero() {
    let (work, bench) = build_bench_in(HANDLERS, "-disabled");
    let profile = MachineProfile::reference();
    let bytes = executable("{trap 0,0,0}", &profile);
    let out = compare(
        (&work, &bench, HANDLERS),
        "no-handler-tvec-zero",
        &bytes,
        Some(Cause::Trap),
        vec![],
    );
    let saved = out.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(
        (saved.fault.detected_cycle, saved.fault.ready_cycle),
        (1, 1)
    );
    println!("V1_HANDLER_DISABLED host_service=true");
}
