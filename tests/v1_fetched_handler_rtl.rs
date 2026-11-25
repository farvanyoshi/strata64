#[path = "support/v1_fetched.rs"]
mod fetched;

use std::{fs, process::Command};

use fetched::{build_bench, build_bench_in, compare, executable, local};
use strata64::v1::{
    assembly,
    deployment::{Deployment, ProofInputs},
    diagnostic::Cause,
    execution::AddressSpace,
    image::{Handler, InspectedImage},
    image_writer::{ImageSegment, ImageSpec, SegmentContents},
    profile::MachineProfile,
    rtl_scalar::{CODE_WORDS, FetchProfile, HandlerFetchLayout, ScalarFetchImage},
    verify::{analyze_state_model, inputs::AnalysisInputs, verify_v1},
};

const HANDLERS: FetchProfile = FetchProfile::HandlerDispatch;
const HANDLER_ENTRY: usize = 64;
const BOOT: &str = "{movi 1,0,0 [1]; movi 2,0,7}\n{mov.rs 16,1,0}\n";

fn handler_image(user: &str, service: &str, profile: &MachineProfile) -> Vec<u8> {
    checked_handler_image(user, service, profile).unwrap()
}

fn checked_handler_image(
    user: &str,
    service: &str,
    profile: &MachineProfile,
) -> Result<Vec<u8>, String> {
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
    .map_err(|e| e.to_string())?;
    Ok(emit(
        report.checked.resume_contracts.contracts()[0].digest(),
    ))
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

#[test]
fn supervisor_window_repairs_physical_saved_registers_and_retires_old_identities() {
    let fetch = FetchProfile::RepairWindow;
    let (work, bench) = build_bench_in(fetch, "-window");
    let profile = MachineProfile::reference();
    let user = format!(
        "{BOOT}
        {{movi 5,0,1}}
        {{mov.rs 4,5,0}}
        {{ld.a 32,0,0; bprep 0,@end}}
        {{vbcast 16,2,0 [3]}}
        {{nop.n 0,0,2}}
        {{trap 0,0,0}}
        end:
        {{halt 0,0,0}}
    "
    );
    let service = "
        {movi 1,0,33 [0]; movi 2,0,11}
        {movi 3,0,1; movi 4,0,23}
        {mov.rs 32,1,0}
        {mov.rs 33,2,0}
        {mov.rs 34,3,0}
        {mov.sr 10,33,0; mov.sr 11,34,0}
        {movi 1,0,17 [13]}
        {mov.rs 32,1,0}
        {mov.rs 33,4,0}
        {mov.rs 34,3,0}
        {mov.sr 12,33,0; mov.sr 13,34,0}
        {movi 1,0,10 [2]}
        {mov.rs 32,1,0}
        {mov.rs 33,3,0}
        {movi 1,0,0 [3]}
        {mov.rs 32,1,0}
        {mov.rs 33,4,0}
        {movi 1,0,10 [3]}
        {mov.rs 32,1,0}
        {mov.rs 33,2,0}
        {movi 1,0,8 [3]}
        {mov.rs 32,1,0}
        {mov.rs 33,4,0}
        {movi 1,0,9 [3]}
        {mov.rs 32,1,0}
        {mov.rs 33,2,0}
        {mov.rs 32,0,0}
        {mov.rs 33,4,0}
        {mov.rs 34,3,0}
        {movi 1,0,0 [2]}
        {mov.rs 32,1,0}
        {mov.rs 33,0,0}
        {mov.sr 14,32,0; mov.sr 15,33,0}
        {mov.rs 17,0,0}
        {movi 2,0,2}
        {mov.rs 22,2,0}
        {mov.sr 16,17,0; mov.sr 17,22,0}
        {halt 0,0,0}
    ";
    let bytes = handler_image(&user, service, &profile);
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert!(ScalarFetchImage::from_verified_for(&approval, HANDLERS).is_err());
    let payload = ScalarFetchImage::from_verified_for(&approval, fetch).unwrap();
    assert_eq!(payload.restart_permissions()[0] & 7, 1); // First bundle has three syllables.
    assert_eq!(payload.restart_permissions()[HANDLER_ENTRY / 32] & 1, 1);
    let out = compare(
        (&work, &bench, fetch),
        "supervisor-window-physical-repair",
        &bytes,
        None,
        vec![local(0, &[13, 0])],
    );
    let ctx = &out.snapshot.contexts[0];
    let saved = &ctx.suspended.as_ref().unwrap().bank;
    assert_eq!(
        ctx.bank.registers.scalar[10..18],
        [11, 1, 23, 1, 128, 1, 0, 2]
    );
    assert_eq!(saved.registers.scalar[33], 11);
    assert!(saved.registers.scalar_poison[33]);
    assert_eq!(saved.registers.scalar[0], 0);
    assert!(!saved.registers.scalar_poison[0]);
    assert_eq!(
        saved.registers.vector[17],
        [(7 << 32) | 7, (7 << 32) | 7, (7 << 32) | 7, 23]
    );
    assert!(saved.registers.vector_poison[17]);
    assert!(saved.registers.predicate[0] && saved.registers.predicate[10]);
    assert_eq!(saved.registers.branch[0], 23);
    assert_eq!(
        (saved.registers.lc, saved.registers.ec, saved.registers.rrb),
        (23, 11, 11)
    );
    assert!(saved.act.is_empty() && saved.preparations.is_empty());
    println!(
        "V1_REPAIR_BANKS scalar_vector_predicate_control=true act_and_preparation_invalidated=true"
    );
}

#[test]
fn supervisor_window_faults_do_not_change_the_saved_bank() {
    let fetch = FetchProfile::RepairWindow;
    let (work, bench) = build_bench_in(fetch, "-window-fault");
    let profile = MachineProfile::reference();
    let user = format!("{BOOT}{{movi 10,0,23}}\n{{trap 0,0,0}}\n{{halt 0,0,0}}");
    let user_words = assembly::assemble(&user, profile.bundle_limits()).unwrap();
    let inputs = work.join("build");
    fs::write(
        inputs.join("core.targets.hex"),
        "00000000\n".repeat(CODE_WORDS / 32),
    )
    .unwrap();
    fs::write(
        inputs.join("core.handler.hex"),
        format!(
            "{HANDLER_ENTRY:x} {:x} {:x} {:x}\n",
            user_words.len(),
            520192,
            524288
        ),
    )
    .unwrap();
    // Some illegal inputs are permitted architectural faults. When the
    // verifier rejects an unsafe schedule, exercise the hardware directly.
    for (service, obligation, invalid_address) in [
        (
            "{mov.rs 33,0,0}\n{halt 0,0,0}",
            "CTXSEL has not been established",
            None,
        ),
        (
            "{movi 1,0,0 [16]}\n{mov.rs 32,1,0}\n{halt 0,0,0}",
            "reserved selector fields",
            None,
        ),
        (
            "{movi 1,0,10 [2]; movi 2,0,2}\n{mov.rs 32,1,0}\n{mov.rs 33,2,0}\n{halt 0,0,0}",
            "predicate data exceeds",
            None,
        ),
        (
            "{movi 1,0,1}\n{mov.rs 17,1,0}\n{halt 0,0,0}",
            "EPC is not a bundle start",
            Some(1),
        ),
    ] {
        let error = match checked_handler_image(&user, service, &profile) {
            Ok(bytes) => {
                let image = InspectedImage::parse(&bytes, &profile).unwrap();
                let inputs_for_check = AnalysisInputs::new(&image, &profile).unwrap();
                match verify_v1(&inputs_for_check, &Default::default()) {
                    Ok(_) => {
                        let out = compare(
                            (&work, &bench, fetch),
                            obligation,
                            &bytes,
                            Some(Cause::DoubleFault),
                            vec![],
                        );
                        let saved = &out.snapshot.contexts[0]
                            .suspended
                            .as_ref()
                            .unwrap()
                            .bank
                            .registers;
                        assert_eq!(saved.scalar[10], 23);
                        assert!(!saved.predicate[10]);
                        continue;
                    }
                    Err(error) => error.to_string(),
                }
            }
            Err(error) => error,
        };
        assert!(error.contains(obligation), "{error}");
        let service_words = assembly::assemble(service, profile.bundle_limits()).unwrap();
        let mut words = user_words.clone();
        words.resize(HANDLER_ENTRY, 0);
        words.extend(&service_words);
        let code: String = words.iter().map(|w| format!("{w:08x}\n")).collect();
        fs::write(inputs.join("core.hex"), code).unwrap();
        let mut restart = vec![0_u32; CODE_WORDS / 32];
        for (base, region) in [(0, &user_words), (HANDLER_ENTRY, &service_words)] {
            let mut new_bundle = true;
            for (offset, &word) in region.iter().enumerate() {
                let pc = base + offset;
                if new_bundle {
                    restart[pc / 32] |= 1 << (pc % 32);
                }
                new_bundle = word >> 31 != 0;
            }
        }
        let restart_words: String = restart.iter().map(|w| format!("{w:08x}\n")).collect();
        fs::write(inputs.join("core.restart.hex"), restart_words).unwrap();
        let output = Command::new("vvp")
            .current_dir(&work)
            .arg(&bench)
            .args(["+native", "+fault"])
            .output()
            .unwrap();
        let log = String::from_utf8(output.stdout).unwrap();
        assert!(output.status.success(), "{log}");
        assert!(
            log.lines()
                .any(|line| line.starts_with("FAULT_CONTEXT ") && line.ends_with(" 11"))
        );
        assert!(log.lines().any(|line| line == "USER_R 10 23 0"));
        assert!(log.lines().any(|line| line == "USER_CONTROL 1 0 0 0"));
        assert_eq!(
            log.lines()
                .filter(|line| line.starts_with("DISPATCH "))
                .count(),
            1
        );
        let expected_address = invalid_address.map_or_else(
            || "FAULT_ADDRESS 0 0".to_owned(),
            |address| format!("FAULT_ADDRESS 1 {address}"),
        );
        assert!(log.lines().any(|line| line == expected_address));
    }
    println!("V1_REPAIR_RESTART canonical_bundle_bitmap=true extension_rejected=true");
    println!("V1_REPAIR_FAULT invalid_writes=4 saved_state_retained=true");
}

#[test]
fn verified_return_retries_a_cancelled_bundle_after_register_repair() {
    let fetch = FetchProfile::CheckedReturn;
    let (work, bench) = build_bench_in(fetch, "-retry");
    let profile = MachineProfile::reference();
    let user = format!(
        "{BOOT}
        {{movi 3,0,1; bset 3,2,0}}
        {{mul 12,2,2; vbcast 2,2,0 [3]}}
        {{ld.lsd 8,3,0; movi 13,0,5}}
        {{nop.n 0,0,2}}
        {{halt 0,0,0}}"
    );
    let service = "
        {movi 1,0,3; movi 2,0,23}
        {st.lsd 2,4,0}
        {mov.rs 32,1,0}
        {mov.rs 33,0,0}
        {eret 0,0,0}
    ";
    let bytes = handler_image(&user, service, &profile);
    let outcome = compare(
        (&work, &bench, fetch),
        "checked-eret-retry",
        &bytes,
        None,
        vec![local(0, &[37, 0])],
    );
    let context = &outcome.snapshot.contexts[0];
    let regs = &context.bank.registers;
    assert!(context.suspended.is_none());
    assert_eq!(
        (
            regs.scalar[3],
            regs.scalar[8],
            regs.scalar[12],
            regs.scalar[13]
        ),
        (0, 37, 49, 5)
    );
    assert_eq!(regs.branch[3], 7);
    assert_eq!(regs.vector[2], [(7 << 32) | 7; 4]);
    let local = outcome
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(&local.bytes[520192..520200], &23u64.to_le_bytes());
    println!(
        "V1_ERET_RETRY repaired_register=true original_bundle_reissued=true drained_scalar_vector=true physical_trap_stack=true"
    );
}

#[test]
fn verified_quiet_alternate_restores_user_bank_and_fetches_after_one_cycle() {
    let fetch = FetchProfile::CheckedReturn;
    let (work, bench) = build_bench_in(fetch, "-alternate");
    let profile = MachineProfile::reference();
    let user = format!("{BOOT}{{trap 0,0,0}}\n{{movi 8,0,23}}\n{{halt 0,0,0}}");
    let bytes = handler_image(
        &user,
        "{movi 2,0,5}\n{mov.rs 17,2,0}\n{movi 2,0,2}\n{mov.rs 22,2,0}\n{mov.rs 16,0,0}\n{eret 0,0,0}",
        &profile,
    );
    let outcome = compare(
        (&work, &bench, fetch),
        "checked-eret-alternate",
        &bytes,
        None,
        vec![],
    );
    let context = &outcome.snapshot.contexts[0];
    assert!(context.suspended.is_none());
    assert_eq!(
        (
            context.bank.registers.scalar[2],
            context.bank.registers.scalar[8]
        ),
        (7, 23)
    );
    println!("V1_ERET_ALTERNATE disjoint_handler_bank=true fetch_cycles=1 stale_grants_held=true");
}

#[test]
fn verifier_denies_a_mismatched_live_return_capture() {
    use strata64::v1::rtl_scalar::run_checked_vvp;

    let fetch = FetchProfile::CheckedReturn;
    let (work, bench) = build_bench_in(fetch, "-reject");
    let profile = MachineProfile::reference();
    let user = format!("{BOOT}{{trap 0,0,0}}\n{{halt 0,0,0}}");
    let bytes = handler_image(
        &user,
        "{movi 2,0,5}\n{mov.rs 17,2,0}\n{movi 2,0,2}\n{mov.rs 22,2,0}\n{eret 0,0,0}",
        &profile,
    );
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let error = run_checked_vvp(
        &approval,
        Command::new("vvp")
            .current_dir(work)
            .arg(bench)
            .arg("+mutate_resume_capture"),
    )
    .unwrap_err();
    assert!(
        error.contains("RESUME_DENIED") && error.contains("register ranges"),
        "{error}"
    );
    println!("V1_ERET_DENIED mismatched_capture=true cycle_and_pc_held=true");
}

#[test]
fn checked_return_projection_rejects_missing_provenance_capture() {
    let profile = MachineProfile::reference();
    let bytes = executable("{ld.a 12,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}", &profile);
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert!(ScalarFetchImage::from_verified_for(&approval, FetchProfile::RepairWindow).is_ok());
    let err = ScalarFetchImage::from_verified_for(&approval, FetchProfile::CheckedReturn)
        .err()
        .unwrap();
    assert!(err.contains("cannot issue ld.a"), "{err}");
}
