use super::super::tests::fixture;
use super::super::{
    analysis::{Certificate, infer},
    checker::check,
    contracts,
    model::*,
    request::{Names, RequestId},
    state::*,
};
use super::capture::{ResumeAnchor, WireIdentity};
use super::*;
use crate::v1::{image::InspectedImage, profile::MachineProfile};
use std::collections::BTreeMap;
const ID: ContextId = ContextId { core: 0, thread: 0 };
const SOURCE: &str =
    "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{eret 0,0,0}";
fn graph(image: &InspectedImage) -> Certificate {
    let p = MachineProfile::reference();
    let inputs = AnalysisInputs::new(image, &p).unwrap();
    infer(
        &inputs,
        &mut Budget::new(&Default::default()).unwrap(),
        &mut Names::default(),
    )
    .unwrap()
}
fn checked_contracts(image: &InspectedImage, cert: &Certificate) -> DerivedResumeContracts {
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(image, &p).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let checked = check(cert, &input, &mut budget, &mut Names::default()).unwrap();
    contracts::derive(&checked, &input, &mut budget).unwrap()
}
fn image(source: &str) -> InspectedImage {
    image_mode(source, 0)
}
fn image_mode(source: &str, mode: u64) -> InspectedImage {
    let p = MachineProfile::reference();
    let original =
        fixture::state_model_image(source, mode, true, if mode & 4 != 0 { 8 } else { 5 });
    let cert = graph(&original);
    let metadata = checked_contracts(&original, &cert).metadata();
    let mut words = crate::v1::assembly::assemble(source, Default::default()).unwrap();
    let hp = crate::v1::assembly::assemble(
        source.split("handler:\n").next().unwrap(),
        Default::default(),
    )
    .unwrap()
    .len();
    let i = crate::v1::Instruction::new(
        crate::v1::Opcode::Movi,
        0,
        1,
        0,
        (hp & 63) as u8,
        vec![
            ((hp >> 6) & 0xfffffff) as u32,
            ((hp >> 34) & 0xfffffff) as u32,
        ],
    )
    .unwrap();
    words[..3].copy_from_slice(&i.encode(true).unwrap());
    let file = fixture::build(
        &words,
        None,
        b"[]",
        Some(original.deployment().bytes()),
        |m| {
            m.insert("handlers".into(), metadata);
            let control = original.structure().control();
            for (name, set) in [
                ("calls", &control.calls),
                ("returns", &control.returns),
                ("preparations", &control.preparations),
                ("indirect_targets", &control.indirect),
            ] {
                m.insert(
                    name.into(),
                    fixture::a(set.iter().map(|pc| fixture::n(*pc as u64)).collect()),
                );
            }
            let bitmap: Vec<_> = control
                .return_bitmap(p.code_bytes() as usize / 4)
                .unwrap()
                .iter()
                .flat_map(|word| word.to_le_bytes())
                .collect();
            m.insert(
                "return_bitmap_digest".into(),
                fixture::s(&crate::v1::metadata::hex(&crate::v1::metadata::sha256(
                    &bitmap,
                ))),
            );
            if let crate::v1::metadata::Json::Array(r) = m.get_mut("regions").unwrap()
                && let crate::v1::metadata::Json::Object(r) = &mut r[0]
            {
                r.insert("privilege".into(), fixture::n(1));
            }
        },
    );
    InspectedImage::parse(&file, &p).unwrap()
}
fn wire(s: &AnalysisState) -> BTreeMap<RequestId, WireIdentity> {
    let mut out = BTreeMap::new();
    for (id, c) in &s.contexts {
        for bank in std::iter::once(&c.bank).chain(c.suspended.iter().map(|u| &u.bank)) {
            for (dma, tag, q) in bank
                .resources
                .tags
                .iter()
                .enumerate()
                .map(|(tag, q)| (false, tag, q))
                .chain(
                    bank.resources
                        .dma
                        .iter()
                        .enumerate()
                        .map(|(tag, q)| (true, tag, q)),
                )
            {
                if let Some(q) = q {
                    let key = q.identity.unwrap();
                    out.insert(
                        key,
                        WireIdentity::Request {
                            owner: *id,
                            dma,
                            tag: tag as u8,
                            generation: key.0 + 1000,
                        },
                    );
                }
            }
        }
        if let Some(u) = &c.suspended {
            if let Some(q) = &u.failure {
                out.insert(
                    q.identity,
                    WireIdentity::Request {
                        owner: *id,
                        dma: q.dma,
                        tag: q.tag,
                        generation: q.identity.0 + 1000,
                    },
                );
            }
            for q in &u.discarded {
                out.insert(
                    q.identity,
                    WireIdentity::Request {
                        owner: *id,
                        dma: q.dma,
                        tag: q.tag,
                        generation: q.identity.0 + 1000,
                    },
                );
            }
        }
        for w in c
            .wait
            .iter()
            .chain(c.suspended.iter().filter_map(|u| u.wait.as_ref()))
        {
            out.insert(
                w.identity,
                WireIdentity::Wait {
                    owner: *id,
                    sequence: w.identity.0 + 5000,
                },
            );
        }
    }
    out
}
fn registers(b: &BankFacts) -> ResumeRegisters {
    ResumeRegisters {
        scalar: std::array::from_fn(|n| b.registers.scalar[n].range.singleton().unwrap()),
        vector: [[0; 4]; 32],
        predicate: std::array::from_fn(|n| b.registers.predicates[n].truth == 2),
        branch: std::array::from_fn(|n| b.registers.branch[n].range.singleton().unwrap()),
        lc: b.registers.lc.range.singleton().unwrap(),
        ec: b.registers.ec.range.singleton().unwrap(),
        rrb: b.registers.rrb,
        scalar_poison: std::array::from_fn(|n| b.registers.scalar[n].poison),
        vector_poison: std::array::from_fn(|n| b.registers.vector[n].poison),
    }
}
fn banks(s: &AnalysisState) -> BTreeMap<ResumeBankId, ResumeRegisters> {
    s.contexts
        .iter()
        .flat_map(|(id, c)| {
            std::iter::once((
                ResumeBankId {
                    context: *id,
                    suspended: false,
                },
                registers(&c.bank),
            ))
            .chain(c.suspended.iter().map(|u| {
                (
                    ResumeBankId {
                        context: *id,
                        suspended: true,
                    },
                    registers(&u.bank),
                )
            }))
        })
        .collect()
}
fn first_source(contracts: &DerivedResumeContracts) -> AnalysisState {
    contracts.runtime[0].source.clone()
}
fn capture(inputs: &AnalysisInputs<'_>, s: AnalysisState) -> ResumeCapture {
    let banks = banks(&s);
    let wire = wire(&s);
    let anchor = ResumeAnchor::from_backend(
        inputs,
        s.clone(),
        &banks,
        wire.clone(),
        0,
        7,
        &Default::default(),
    )
    .unwrap();
    ResumeCapture::from_backend(inputs, s, banks, wire, &anchor, 0, 7, &Default::default()).unwrap()
}
#[test]
fn complete_checked_return_matches_concrete_bits_and_rejects_wrong_repairs() {
    let image = image(SOURCE);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let capture = capture(&input, first_source(&contracts));
    let view = ResumeStateView::new(&capture, ID, None).unwrap();
    let result = validate_resume(&input, &contracts, &view, &Default::default()).unwrap();
    assert_eq!(result.kind(), ResumeKind::InstructionRetry);
    assert_eq!(result.pc(), 4);
    assert_eq!(result.image_epoch(), 7);
    assert_eq!(result.capture_digest(), capture.digest());
    for mutation in 0..9 {
        let mut r = view
            .bank(ResumeBankId {
                context: ID,
                suspended: true,
            })
            .unwrap()
            .clone();
        match mutation {
            0 => r.scalar_poison[8] = true,
            1 => r.vector_poison[1] = true,
            2 => r.predicate[0] = false,
            3 => r.predicate[1] = true,
            4 => r.branch[0] = 1,
            5 => r.lc = 1,
            6 => r.ec = 1,
            7 => r.rrb = 64,
            _ => r.vector[1][3] = 1,
        }
        assert!(
            validate_resume(
                &input,
                &contracts,
                &ResumeStateView::new(&capture, ID, Some(&r)).unwrap(),
                &Default::default()
            )
            .is_err(),
            "accepted repaired bank mutation {mutation}"
        );
    }
    println!("V1_REPAIRED_BANK mutations=9");
    let mut repair = view
        .bank(ResumeBankId {
            context: ID,
            suspended: true,
        })
        .unwrap()
        .clone();
    repair.scalar[8] = 123;
    let bad = ResumeStateView::new(&capture, ID, Some(&repair)).unwrap();
    assert_eq!(
        validate_resume(&input, &contracts, &bad, &Default::default())
            .unwrap_err()
            .obligation,
        "resume contract"
    );
    repair.scalar[8] = 0;
    repair.scalar[0] = 1;
    assert_eq!(
        validate_resume(
            &input,
            &contracts,
            &ResumeStateView::new(&capture, ID, Some(&repair)).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation,
        "resume registers"
    );
}
#[test]
fn wrong_epoch_phase_origin_and_saved_delay_do_not_survive_capture() {
    let image = image(SOURCE);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let s = first_source(&contracts);
    let b = banks(&s);
    let wire = BTreeMap::new();
    let anchor = ResumeAnchor::from_backend(
        &input,
        s.clone(),
        &b,
        wire.clone(),
        0,
        7,
        &Default::default(),
    )
    .unwrap();
    for kind in 0..4 {
        let mut changed = s.clone();
        let epoch = if kind == 0 { 8 } else { 7 };
        if kind == 1 {
            changed.phase = (changed.phase + 1) % 4;
        }
        if kind == 2 {
            changed
                .contexts
                .get_mut(&ID)
                .unwrap()
                .suspended
                .as_mut()
                .unwrap()
                .origin_pc = 5;
        }
        if kind == 3 {
            changed
                .contexts
                .get_mut(&ID)
                .unwrap()
                .suspended
                .as_mut()
                .unwrap()
                .execution = Execution::Delay(super::super::time::Countdown::exact(2));
        }
        assert!(
            ResumeCapture::from_backend(
                &input,
                changed,
                b.clone(),
                wire.clone(),
                &anchor,
                0,
                epoch,
                &Default::default()
            )
            .is_err(),
            "mutation {kind}"
        );
    }
}
#[test]
fn matching_budgets_bindings_and_full_vector_bits_are_checked() {
    let image = image(SOURCE);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let c = capture(&input, first_source(&contracts));
    for options in [
        VerificationOptions {
            max_retained_bytes: 1,
            ..Default::default()
        },
        VerificationOptions {
            max_transition_bytes: 1,
            ..Default::default()
        },
    ] {
        let s = first_source(&contracts);
        assert!(
            ResumeAnchor::from_backend(&input, s.clone(), &banks(&s), wire(&s), 0, 7, &options)
                .is_err()
        );
    }
    for options in [
        VerificationOptions {
            max_expansions: 1,
            ..Default::default()
        },
        VerificationOptions {
            max_retained_bytes: 1,
            ..Default::default()
        },
        VerificationOptions {
            max_transition_bytes: 1,
            ..Default::default()
        },
    ] {
        assert!(
            validate_resume(
                &input,
                &contracts,
                &ResumeStateView::new(&c, ID, None).unwrap(),
                &options
            )
            .is_err()
        );
    }
    let mut r = c
        .bank(ResumeBankId {
            context: ID,
            suspended: true,
        })
        .unwrap()
        .clone();
    r.vector[1][3] = 1;
    assert!(
        validate_resume(
            &input,
            &contracts,
            &ResumeStateView::new(&c, ID, Some(&r)).unwrap(),
            &Default::default()
        )
        .is_err()
    );
    let other =
        fixture::state_model_image(&SOURCE.replace("{eret 0,0,0}", "{halt 0,0,0}"), 0, true, 5);
    assert!(
        validate_resume(
            &AnalysisInputs::new(&other, &p).unwrap(),
            &contracts,
            &ResumeStateView::new(&c, ID, None).unwrap(),
            &Default::default()
        )
        .is_err()
    );
}
#[test]
fn capture_rejects_abstract_values_and_forged_hardware_identity_maps() {
    let image = image(SOURCE);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let s = first_source(&contracts);
    let b = banks(&s);
    let anchor = ResumeAnchor::from_backend(
        &input,
        s.clone(),
        &b,
        BTreeMap::new(),
        0,
        7,
        &Default::default(),
    )
    .unwrap();
    let mut bad = s.clone();
    bad.contexts.get_mut(&ID).unwrap().special.irq_may = 1;
    assert!(
        ResumeCapture::from_backend(
            &input,
            bad,
            b.clone(),
            BTreeMap::new(),
            &anchor,
            0,
            7,
            &Default::default()
        )
        .is_err()
    );
    let mut bad = s.clone();
    bad.contexts.get_mut(&ID).unwrap().bank.registers.scalar[8].range =
        super::super::domain::WordRange::TOP;
    assert!(
        ResumeCapture::from_backend(
            &input,
            bad,
            b.clone(),
            BTreeMap::new(),
            &anchor,
            0,
            7,
            &Default::default()
        )
        .is_err()
    );
    let bogus = BTreeMap::from([(
        RequestId(1),
        WireIdentity::Wait {
            owner: ID,
            sequence: 1,
        },
    )]);
    assert!(
        ResumeCapture::from_backend(&input, s, b, bogus, &anchor, 0, 7, &Default::default())
            .is_err()
    );
}

#[test]
fn capture_checks_every_unsigned_vector_lane_against_its_congruence() {
    let image = image(SOURCE);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let mut s = first_source(&checked_contracts(&image, &graph(&image)));
    s.contexts.get_mut(&ID).unwrap().bank.registers.vector[17].range =
        super::super::domain::WordRange::new(4, 8, 4).unwrap();
    let id = ResumeBankId {
        context: ID,
        suspended: false,
    };
    let mut captured = banks(&s);
    captured.get_mut(&id).unwrap().vector[17] = [0x00000008_00000004; 4];
    assert!(
        ResumeAnchor::from_backend(
            &input,
            s.clone(),
            &captured,
            wire(&s),
            0,
            7,
            &Default::default()
        )
        .is_ok()
    );
    captured.get_mut(&id).unwrap().vector[17][3] = 0x00000006_00000004;
    assert!(
        ResumeAnchor::from_backend(
            &input,
            s.clone(),
            &captured,
            wire(&s),
            0,
            7,
            &Default::default()
        )
        .is_err()
    );
}

#[test]
fn literal_concrete_trap_snapshot_matches_without_using_inferred_runtime_values() {
    let image = image(SOURCE);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    // A separate literal trace: startup at 0, movi at 1, mov.rs at 2, trap at
    // 3, drained handler fetch at 4. No verifier transfer constructs this point.
    let mut user = BankFacts::reset(true);
    user.registers.scalar[1] = Value::constant(6);
    let mut trap = BankFacts::reset(true);
    trap.handler = true;
    trap.registers.scalar[4] = Value::constant(520192);
    trap.registers.scalar[7] = Value::constant(524288);
    let c = ContextFacts {
        pc: 6,
        entry: EntryKind::HandlerAfterDrain,
        bank: trap,
        execution: Execution::Running,
        wait: None,
        suspended: Some(Box::new(Suspended {
            pc: 4,
            origin_pc: 4,
            handler_entry: Some(6),
            bank: user,
            execution: Execution::Running,
            wait: None,
            cause: crate::v1::diagnostic::Cause::Trap,
            failure: None,
            discarded: vec![],
            retryable: true,
            resume_entry: EntryKind::Retry,
            drain: 0,
        })),
        special: SpecialFacts {
            tvec: 6,
            epc: 4,
            retry: true,
            alternate: false,
            irq_mask: 0,
            irq_may: 0,
            irq_must: 0,
            budgets: [5; 4],
            selector: None,
        },
    };
    let core = |owner, cursor| CoreFacts {
        words: BTreeMap::new(),
        pending_words: BTreeMap::new(),
        partition_words: Default::default(),
        owner,
        cursor,
        ports: [[0; 17]; 7],
        dma_available: Some(32),
        dma_cursor: 0,
        commit_used: [false; 4],
    };
    let point = AnalysisState {
        identity: input.identity(),
        contexts: BTreeMap::from([(ID, c)]),
        cores: vec![core(None, 1), core(None, 0)],
        ownership: input
            .deployment()
            .ranges()
            .iter()
            .map(|r| OwnedObject {
                core: r.context.core,
                base: r.base,
                bytes: r.bytes,
                kind: r.kind,
                state: Ownership::Owned(r.context),
            })
            .collect(),
        mailboxes: (0..2)
            .flat_map(|core| {
                (0..4).map(move |thread| {
                    (
                        ContextId { core, thread },
                        std::collections::VecDeque::new(),
                    )
                })
            })
            .collect(),
        stage: Stage::Issue(0),
        phase: 0,
        policies: Default::default(),
        control_applied: Default::default(),
        ownership_receipts: Default::default(),
    };
    let concrete = capture(&input, point);
    let r = validate_resume(
        &input,
        &contracts,
        &ResumeStateView::new(&concrete, ID, None).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!((r.kind(), r.pc()), (ResumeKind::InstructionRetry, 4));

    use crate::v1::{
        execution::{ExecutionBinding, resume},
        install::Installer,
    };
    let approval = super::super::verify_v1(&input, &Default::default()).unwrap();
    let mut backend = ResumeBackend {
        boundary: crate::v1::install::InstallationBoundary {
            revision: 10,
            last_epoch: 6,
            current: None,
            contexts: vec![],
            shared_work_pending: false,
        },
        capture: concrete,
        applied: false,
    };
    let mut installer = Installer::new(backend).unwrap();
    let installed = installer.activate(approval.clone()).unwrap();
    backend = installer.into_backend();
    let mut repair = backend
        .capture
        .bank(ResumeBankId {
            context: ID,
            suspended: true,
        })
        .unwrap()
        .clone();
    repair.predicate[0] = false;
    assert!(
        resume(
            &mut backend,
            &installed,
            &input,
            ID,
            Some(&repair),
            &Default::default()
        )
        .is_err()
    );
    assert!(!backend.applied);
    resume(
        &mut backend,
        &installed,
        &input,
        ID,
        None,
        &Default::default(),
    )
    .unwrap();
    assert!(backend.applied);
    let mut installer = Installer::new(ResumeBackend {
        boundary: crate::v1::install::InstallationBoundary {
            revision: 12,
            last_epoch: 7,
            current: None,
            contexts: vec![],
            shared_work_pending: false,
        },
        capture: backend.capture.clone(),
        applied: false,
    })
    .unwrap();
    let next = installer.activate(approval).unwrap();
    backend = installer.into_backend();
    assert_eq!(ExecutionBinding::installed(&next).installation.epoch, 8);
    assert!(
        resume(&mut backend, &next, &input, ID, None, &Default::default())
            .unwrap_err()
            .contains("another installed epoch")
    );
    println!("V1_INSTALL_RESUME_CHECKED");
}

struct ResumeBackend {
    boundary: crate::v1::install::InstallationBoundary,
    capture: ResumeCapture,
    applied: bool,
}
impl crate::v1::install::InstallationBackend for ResumeBackend {
    fn installation_boundary(&self) -> crate::v1::install::InstallationBoundary {
        self.boundary.clone()
    }
    fn staged_code(
        &self,
        _: crate::v1::install::StageId,
    ) -> crate::Result<crate::v1::install::StagedCode> {
        Err("fixture has no staging".into())
    }
    fn commit_installation(
        &mut self,
        observed: &crate::v1::install::InstallationBoundary,
        update: crate::v1::install::InstallUpdate<'_>,
    ) -> crate::Result<()> {
        assert_eq!(observed, &self.boundary);
        let crate::v1::install::InstallUpdate::Activate { deployment, .. } = update else {
            panic!()
        };
        self.boundary.current = Some(deployment.identity());
        self.boundary.last_epoch = deployment.identity().epoch;
        self.boundary.revision += 1;
        Ok(())
    }
}
impl crate::v1::execution::ExecutionBackend for ResumeBackend {
    type Checkpoint = ();
    fn initialize_scenario(
        &mut self,
        _: crate::v1::execution::ExecutionBinding,
        _: u128,
        _: &[crate::v1::execution::MemoryBytes],
    ) -> crate::Result<()> {
        unreachable!()
    }
    fn capture_checkpoint(
        &self,
        _: crate::v1::execution::ExecutionBinding,
    ) -> crate::Result<(crate::v1::execution::Snapshot, ())> {
        unreachable!()
    }
    fn restore_isolated(
        &mut self,
        _: crate::v1::execution::ExecutionBinding,
        _: &(),
    ) -> crate::Result<()> {
        unreachable!()
    }
    fn response_slots(
        &self,
        _: crate::v1::execution::ExecutionBinding,
        _: u128,
    ) -> crate::Result<Vec<crate::v1::execution::ResponseSlot>> {
        unreachable!()
    }
    fn apply_external(
        &mut self,
        _: crate::v1::execution::ExecutionBinding,
        _: u128,
        _: u128,
        _: &[crate::v1::execution::ExternalEvent],
    ) -> crate::Result<()> {
        unreachable!()
    }
    fn capture_resume(
        &self,
        binding: crate::v1::execution::ExecutionBinding,
    ) -> crate::Result<ResumeCapture> {
        assert_eq!(Some(binding.installation), self.boundary.current);
        Ok(self.capture.clone())
    }
    fn commit_resume(
        &mut self,
        revision: u128,
        resume: &ValidatedResume,
        repair: Option<&ResumeRegisters>,
    ) -> crate::Result<()> {
        assert_eq!(revision, self.boundary.revision);
        assert_eq!(resume.image_epoch(), self.boundary.last_epoch);
        assert_eq!(resume.capture_digest(), self.capture.digest());
        assert_eq!(resume.pc(), 4);
        assert!(repair.is_none());
        self.applied = true;
        self.boundary.revision += 1;
        Ok(())
    }
}

#[test]
fn original_wait_deadlines_and_wire_generations_survive_modeled_handler_cycles() {
    let source = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{movi 2,0,1}\n{mov.rs 28,2,0}\n{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}\nhandler:\n{mov.sr 8,18,0}\n{movi 9,0,12}\n{cmp.geu 2,8,9}\n{(p3) br @stop}\n{eret 0,0,0}\nstop:\n{halt 0,0,0}";
    let image = image_mode(source, 5);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let mut s = contracts
        .runtime
        .iter()
        .map(|r| &r.source)
        .find(|s| {
            s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
                u.wait.as_ref().is_some_and(|w| {
                    w.outcome == Outcome::Pending
                        && w.failure.is_none()
                        && w.deadline.is_some_and(|t| t.lo == t.hi)
                        && w.minimum.lo == w.minimum.hi
                }) && u.bank.resources.tags[0]
                    .as_ref()
                    .is_some_and(|r| r.status.may_pending())
            })
        })
        .unwrap()
        .clone();
    let request = s
        .contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .bank
        .resources
        .tags[0]
        .as_mut()
        .unwrap();
    request.status = super::super::request::RequestStatus::PENDING;
    request.progress.confirmed = super::super::domain::WordRange::constant(0);
    let b = banks(&s);
    let keys = wire(&s);
    let anchor = ResumeAnchor::from_backend(
        &input,
        s.clone(),
        &b,
        keys.clone(),
        10,
        7,
        &Default::default(),
    )
    .unwrap();
    let valid = ResumeCapture::from_backend(
        &input,
        s.clone(),
        b.clone(),
        keys.clone(),
        &anchor,
        10,
        7,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        validate_resume(
            &input,
            &contracts,
            &ResumeStateView::new(&valid, ID, None).unwrap(),
            &Default::default()
        )
        .unwrap()
        .kind(),
        ResumeKind::OriginalWait
    );
    let mut aged = s.clone();
    aged.phase = (aged.phase + 1) % 4;
    let w = aged
        .contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .wait
        .as_mut()
        .unwrap();
    w.deadline = w
        .deadline
        .map(|t| super::super::time::Countdown::exact(t.lo.saturating_sub(1)));
    w.minimum = super::super::time::Countdown::exact(w.minimum.lo.saturating_sub(1));
    ResumeCapture::from_backend(
        &input,
        aged.clone(),
        b.clone(),
        keys.clone(),
        &anchor,
        11,
        7,
        &Default::default(),
    )
    .unwrap();
    let mut renewed = aged;
    renewed
        .contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .wait
        .as_mut()
        .unwrap()
        .deadline = Some(super::super::time::Countdown::exact(50));
    assert!(
        ResumeCapture::from_backend(
            &input,
            renewed,
            b.clone(),
            keys.clone(),
            &anchor,
            11,
            7,
            &Default::default()
        )
        .is_err()
    );
    let request = s.contexts[&ID]
        .suspended
        .as_ref()
        .unwrap()
        .bank
        .resources
        .tags[0]
        .as_ref()
        .unwrap()
        .identity
        .unwrap();
    let mut stale = keys;
    if let WireIdentity::Request { generation, .. } = stale.get_mut(&request).unwrap() {
        *generation += 1;
    }
    assert!(
        ResumeCapture::from_backend(&input, s, b, stale, &anchor, 10, 7, &Default::default())
            .is_err()
    );
}

#[test]
fn partial_external_error_recovery_matches_without_erasing_discard_history() {
    let source = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{stg 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}\nhandler:\n{mov.sr 8,18,0}\n{movi 9,0,9}\n{cmp.eq 2,8,9}\n{(p3) br @stop}\n{tag.cancel 0,0,0}\n{movi 8,0,6}\n{mov.rs 17,8,0}\n{movi 8,0,2}\n{mov.rs 22,8,0}\n{eret 0,0,0}\nstop:\n{halt 0,0,0}";
    let image = image(source);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let mut s = first_source(&contracts);
    let u = s.contexts.get_mut(&ID).unwrap().suspended.as_mut().unwrap();
    u.failure.as_mut().unwrap().progress.confirmed = super::super::domain::WordRange::constant(3);
    u.discarded[0].progress.confirmed = super::super::domain::WordRange::constant(3);
    let b = banks(&s);
    let keys = wire(&s);
    let anchor = ResumeAnchor::from_backend(
        &input,
        s.clone(),
        &b,
        keys.clone(),
        10,
        7,
        &Default::default(),
    )
    .unwrap();
    let captured = ResumeCapture::from_backend(
        &input,
        s.clone(),
        b.clone(),
        keys.clone(),
        &anchor,
        10,
        7,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        validate_resume(
            &input,
            &contracts,
            &ResumeStateView::new(&captured, ID, None).unwrap(),
            &Default::default()
        )
        .unwrap()
        .kind(),
        ResumeKind::QuietAlternate
    );
    let mut changed = s;
    changed
        .contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .discarded[0]
        .progress
        .confirmed = super::super::domain::WordRange::constant(0);
    assert!(
        ResumeCapture::from_backend(
            &input,
            changed,
            b,
            keys,
            &anchor,
            10,
            7,
            &Default::default()
        )
        .is_err()
    );
}

#[test]
fn saved_explicit_delay_is_frozen_while_capture_time_advances() {
    let src = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{movi 2,0,1}\n{mov.rs 28,2,0}\n{nop.n 0,0,8}\n{halt 0,0,0}\nhandler:\n{eret 0,0,0}";
    let image = image_mode(src, 4);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let s = contracts
        .runtime
        .iter()
        .map(|a| &a.source)
        .find(|s| {
            s.contexts[&ID]
                .suspended
                .as_ref()
                .is_some_and(|u| matches!(u.execution,Execution::Delay(t) if t.lo==t.hi&&t.lo>0))
        })
        .unwrap()
        .clone();
    let b = banks(&s);
    let keys = wire(&s);
    let anchor = ResumeAnchor::from_backend(
        &input,
        s.clone(),
        &b,
        keys.clone(),
        10,
        7,
        &Default::default(),
    )
    .unwrap();
    let cap = ResumeCapture::from_backend(
        &input,
        s.clone(),
        b.clone(),
        keys.clone(),
        &anchor,
        10,
        7,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(
        validate_resume(
            &input,
            &contracts,
            &ResumeStateView::new(&cap, ID, None).unwrap(),
            &Default::default()
        )
        .unwrap()
        .kind(),
        ResumeKind::ExplicitDelay
    );
    let mut later = s;
    later.phase = (later.phase + 1) % 4;
    ResumeCapture::from_backend(
        &input,
        later.clone(),
        b.clone(),
        keys.clone(),
        &anchor,
        11,
        7,
        &Default::default(),
    )
    .unwrap();
    if let Execution::Delay(t) = &mut later
        .contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .execution
    {
        *t = super::super::time::Countdown::exact(t.lo - 1);
    }
    assert!(
        ResumeCapture::from_backend(&input, later, b, keys, &anchor, 11, 7, &Default::default())
            .is_err()
    );
}

#[test]
fn saved_preparation_age_cannot_be_forged_or_restored_by_a_branch_repair() {
    let src = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{bprep 1,@target}\n{trap 0,0,0}\ntarget:\n{halt 0,0,0}\nhandler:\n{eret 0,0,0}";
    let image = image(src);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let s = first_source(&contracts);
    let b = banks(&s);
    let keys = wire(&s);
    let anchor = ResumeAnchor::from_backend(
        &input,
        s.clone(),
        &b,
        keys.clone(),
        0,
        7,
        &Default::default(),
    )
    .unwrap();
    let cap = ResumeCapture::from_backend(
        &input,
        s.clone(),
        b.clone(),
        keys.clone(),
        &anchor,
        0,
        7,
        &Default::default(),
    )
    .unwrap();
    validate_resume(
        &input,
        &contracts,
        &ResumeStateView::new(&cap, ID, None).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let mut repair = b[&ResumeBankId {
        context: ID,
        suspended: true,
    }]
        .clone();
    repair.branch[1] = 4;
    assert!(
        validate_resume(
            &input,
            &contracts,
            &ResumeStateView::new(&cap, ID, Some(&repair)).unwrap(),
            &Default::default()
        )
        .is_err()
    );
    let mut bad = s;
    bad.contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .bank
        .registers
        .preparations[1]
        .as_mut()
        .unwrap()
        .age = 4;
    assert!(
        ResumeCapture::from_backend(&input, bad, b, keys, &anchor, 0, 7, &Default::default())
            .is_err()
    );
}

#[test]
fn one_joint_alternative_must_cover_other_contexts_and_ownership_too() {
    let p = MachineProfile::reference();
    let base = image(SOURCE);
    let words: Vec<_> = base
        .regions()
        .iter()
        .find(|r| r.executable)
        .unwrap()
        .bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect();
    let deployment=crate::v1::metadata::parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0},{"core":0,"entry":0,"thread":1}],"mode":2,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0},{"base":65536,"bytes":32768,"core":0,"kind":"stack","thread":1},{"base":516096,"bytes":4096,"core":0,"kind":"trap","thread":1}],"wait_budgets":[5,5,5,5]}"#).unwrap().canonical();
    let file = |claims| {
        fixture::build(&words, None, b"[]", Some(&deployment), |m| {
            m.insert("handlers".into(), claims);
            if let crate::v1::metadata::Json::Array(r) = m.get_mut("regions").unwrap()
                && let crate::v1::metadata::Json::Object(r) = &mut r[0]
            {
                r.insert("privilege".into(), fixture::n(1));
            }
        })
    };
    let claims = fixture::a(
        base.handlers()
            .iter()
            .map(|h| {
                fixture::o(vec![
                    ("pc", fixture::n(h.pc as u64)),
                    ("resume_contract_digest", fixture::s(&"00".repeat(32))),
                ])
            })
            .collect(),
    );
    let draft = InspectedImage::parse(&file(claims), &p).unwrap();
    let cert = graph(&draft);
    let metadata = checked_contracts(&draft, &cert).metadata();
    let image = InspectedImage::parse(&file(metadata), &p).unwrap();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let s = contracts
        .runtime
        .iter()
        .find(|a| a.transition.context == ID)
        .unwrap()
        .source
        .clone();
    let b = banks(&s);
    let keys = wire(&s);
    let anchor = ResumeAnchor::from_backend(
        &input,
        s.clone(),
        &b,
        keys.clone(),
        0,
        7,
        &Default::default(),
    )
    .unwrap();
    let cap = ResumeCapture::from_backend(
        &input,
        s.clone(),
        b,
        keys.clone(),
        &anchor,
        0,
        7,
        &Default::default(),
    )
    .unwrap();
    validate_resume(
        &input,
        &contracts,
        &ResumeStateView::new(&cap, ID, None).unwrap(),
        &Default::default(),
    )
    .unwrap();
    for mutation in 0..2 {
        let mut bad = s.clone();
        if mutation == 0 {
            bad.contexts
                .get_mut(&ContextId { core: 0, thread: 1 })
                .unwrap()
                .bank
                .registers
                .scalar[8] = Value::constant(7);
        } else {
            bad.ownership[0].state = Ownership::Unknown;
        }
        let cap = ResumeCapture::from_backend(
            &input,
            bad.clone(),
            banks(&bad),
            keys.clone(),
            &anchor,
            0,
            7,
            &Default::default(),
        )
        .unwrap();
        assert!(
            validate_resume(
                &input,
                &contracts,
                &ResumeStateView::new(&cap, ID, None).unwrap(),
                &Default::default()
            )
            .is_err(),
            "joint mutation {mutation}"
        );
    }
}

#[test]
fn compatible_repairs_match_ranges_and_each_result_binds_its_proposed_bits() {
    let src = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{movi 2,0,63 [0]}\n{and 8,8,2}\n{ld.lsd 9,8,0}\n{nop.n 0,0,3}\n{halt 0,0,0}\nhandler:\n{mov.sr 8,18,0}\n{movi 9,0,1}\n{cmp.eq 2,8,9}\n{(p3) br @stop}\n{eret 0,0,0}\nstop:\n{halt 0,0,0}";
    let image = image(src);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let mut s = contracts
        .runtime
        .iter()
        .map(|a| &a.source)
        .find(|s| {
            s.contexts[&ID]
                .suspended
                .as_ref()
                .is_some_and(|u| u.bank.registers.scalar[8].range.max() == 63)
        })
        .unwrap()
        .clone();
    s.contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .bank
        .registers
        .scalar[8]
        .range = super::super::domain::WordRange::constant(3);
    let cap = capture(&input, s);
    let mut repair = cap
        .bank(ResumeBankId {
            context: ID,
            suspended: true,
        })
        .unwrap()
        .clone();
    let mut digests = Vec::new();
    for value in [8, 16] {
        repair.scalar[8] = value;
        let result = validate_resume(
            &input,
            &contracts,
            &ResumeStateView::new(&cap, ID, Some(&repair)).unwrap(),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(result.capture_digest(), cap.digest());
        digests.push(result.state_digest());
    }
    assert_ne!(digests[0], digests[1]);
}

#[test]
fn complete_unknown_vector_words_are_bound_in_valid_repair_results() {
    let source = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{vadd 2,0,0 [3]}\n{nop.n 0,0,16}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{eret 0,0,0}";
    let image = image(source);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let cap = capture(&input, first_source(&contracts));
    let mut r = cap
        .bank(ResumeBankId {
            context: ID,
            suspended: true,
        })
        .unwrap()
        .clone();
    let mut digests = Vec::new();
    for high in [1, 2] {
        r.vector[2] = [5, 6, 7, high];
        digests.push(
            validate_resume(
                &input,
                &contracts,
                &ResumeStateView::new(&cap, ID, Some(&r)).unwrap(),
                &Default::default(),
            )
            .unwrap()
            .state_digest(),
        );
    }
    assert_ne!(digests[0], digests[1]);
}

#[test]
fn independent_recovery_policy_rejects_forged_causes_flags_drains_and_sites() {
    let image = image(SOURCE);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let alt = &contracts.runtime[0];
    assert_eq!(contracts.recovery_policy().identity(), input.identity());
    assert!(!contracts.recovery_policy().returns().is_empty());
    for mutation in 0..12 {
        let mut s = alt.source.clone();
        let mut t = alt.transition;
        let c = s.contexts.get_mut(&ID).unwrap();
        match mutation {
            0 => c.special.retry = false,
            1 => c.suspended.as_mut().unwrap().retryable = false,
            2 => c.suspended.as_mut().unwrap().cause = crate::v1::diagnostic::Cause::External,
            3 => c.bank.supervisor = false,
            4 => c.suspended.as_mut().unwrap().origin_pc = 9999,
            5 => {
                c.bank
                    .registers
                    .ready
                    .insert(crate::v1::Register::new(crate::v1::Bank::Scalar, 8), 1);
            }
            6 => t.issue_pc += 1,
            7 => t.handler_entry += 1,
            8 => {
                t.epc = 9999;
                t.alternate = true;
                c.special.epc = 9999;
                c.special.alternate = true;
            }
            9 => {
                c.suspended
                    .as_mut()
                    .unwrap()
                    .bank
                    .resources
                    .commit_remaining = 1
            }
            10 => c.execution = Execution::DoubleFault,
            11 => {
                c.pc = 5;
                t.issue_pc = 5;
            }
            _ => unreachable!(),
        }
        assert!(
            policy::classify(&s, t, &input).is_err(),
            "recovery mutation {mutation}"
        );
    }
    println!("V1_RECOVERY_POLICY mutations=12");
}

#[test]
fn host_retry_is_a_checked_fetch_transition_and_accepts_compatible_address_repair() {
    let src = "{movi 3,0,3}\n{st.lsb 3,0,0}\n{ld.lsb.u 8,0,0}\n{movi 2,0,63 [0]}\n{nop.n 0,0,1}\n{and 8,8,2}\n{ld.lsd 9,8,0}\n{nop.n 0,0,3}\n{halt 0,0,0}";
    let image = fixture::state_model_image(src, 0, false, 5);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    assert!(contracts.host_contract_count() > 0);
    let mut s = contracts
        .runtime_host
        .iter()
        .map(|a| &a.source)
        .find(|s| {
            s.contexts[&ID]
                .suspended
                .as_ref()
                .is_some_and(|u| u.bank.registers.scalar[8].range.max() == 63)
        })
        .unwrap()
        .clone();
    s.contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .bank
        .registers
        .scalar[8]
        .range = super::super::domain::WordRange::constant(3);
    let cap = capture(&input, s);
    let mut repair = cap
        .bank(ResumeBankId {
            context: ID,
            suspended: true,
        })
        .unwrap()
        .clone();
    repair.scalar[8] = 8;
    let result = validate_resume(
        &input,
        &contracts,
        &ResumeStateView::new(&cap, ID, Some(&repair)).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(result.kind(), ResumeKind::InstructionRetry);
    let report = super::super::analyze_v1(&image, &p, &Default::default()).unwrap();
    assert!(
        report
            .dynamic_checks
            .iter()
            .any(|c| c.kind == super::super::DynamicCheckKind::ResumeContract)
    );
    for (_, _, digest, bytes) in contracts.host_contracts() {
        assert_eq!(crate::v1::metadata::sha256(bytes), digest);
    }
    // The host transition itself changes no clock/phase and the explicit fetch
    // remains one cycle. No instruction or external command is replayed here.
    let fact = &contracts.runtime_host[0].source;
    let edge =
        super::super::kernel::successors(fact, &input, &mut Names::default(), 32 * 1024 * 1024)
            .unwrap()
            .into_iter()
            .find(|t| t.host_resume.is_some())
            .unwrap();
    assert_eq!(edge.state.phase, fact.phase);
    assert_eq!(edge.state.stage, fact.stage);
    assert!(
        matches!(edge.state.contexts[&ID].execution,Execution::ResumeFetch(t) if t==super::super::time::Countdown::exact(1))
    );
    println!(
        "V1_HOST_RESUME checked_contracts={}",
        contracts.host_contract_count()
    );
}

#[test]
fn returned_waits_publish_or_fault_at_the_fetch_completion_boundary() {
    use super::super::{
        kernel,
        tests::boundary_oracle::{self, Latch},
    };
    let source = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{movi 2,0,1}\n{mov.rs 28,2,0}\n{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}\nhandler:\n{mov.sr 8,18,0}\n{movi 9,0,12}\n{cmp.geu 2,8,9}\n{(p3) br @stop}\n{mov.rs 28,0,0}\n{nop.n 0,0,8}\n{eret 0,0,0}\nstop:\n{halt 0,0,0}";
    let image = image_mode(source, 5);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = graph(&image);
    let contracts = checked_contracts(&image, &cert);
    let mut cases = 0;
    for (response_at, error) in [(0, false), (8, false), (4, true), (9, false)] {
        let (at, latched) = boundary_oracle::resumed_wait(8, response_at, error, 12);
        assert_eq!(at, 13); // Exactly one fetch, even after the original W.
        let outcome = match latched {
            Latch::Success => Outcome::Success,
            Latch::Error => Outcome::External,
            Latch::Deadline => Outcome::Deadline,
            Latch::Pending => unreachable!(),
        };
        let fact = contracts
            .runtime
            .iter()
            .map(|a| &a.source)
            .find(|s| {
                s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
                    u.wait
                        .as_ref()
                        .is_some_and(|w| w.outcome == outcome && w.publication.zero())
                })
            })
            .unwrap_or_else(|| panic!("missing checked interrupted {outcome:?}"));
        let wait = fact.contexts[&ID]
            .suspended
            .as_ref()
            .unwrap()
            .wait
            .as_ref()
            .unwrap();
        let continuation = wait.continuation;
        let original = wait.original_budget;
        let eret = kernel::successors(fact, &input, &mut Names::default(), 32 * 1024 * 1024)
            .unwrap()
            .into_iter()
            .find(|e| e.resume.is_some())
            .unwrap();
        let mut states = vec![eret.state];
        let mut completed = vec![];
        for _ in 0..32 {
            let mut next = vec![];
            for s in states {
                for e in
                    kernel::successors(&s, &input, &mut Names::default(), 32 * 1024 * 1024).unwrap()
                {
                    if e.state.stage == Stage::Issue(0) {
                        completed.push(e.state);
                    } else {
                        next.push(e.state);
                    }
                }
            }
            states = next;
            if states.is_empty() {
                break;
            }
        }
        assert!(states.is_empty() && !completed.is_empty());
        for s in completed {
            assert_eq!(s.phase, (fact.phase + 1) % 4);
            let c = &s.contexts[&ID];
            if outcome == Outcome::Success {
                assert_eq!(c.pc, continuation);
                assert!(c.wait.is_none() && c.suspended.is_none());
                assert!(c.bank.resources.tags[0].is_none());
            } else {
                let u = c
                    .suspended
                    .as_ref()
                    .expect("latched error must fault before exposure");
                assert_eq!(u.wait.as_ref().unwrap().original_budget, original);
                assert_eq!(u.wait.as_ref().unwrap().outcome, outcome);
                assert!(u.bank.resources.tags[0].is_some());
            }
        }
        cases += 1;
    }
    println!("V1_RESUMED_WAIT_ORACLE cases={cases}");
}
#[test]
fn concrete_joint_returns_bind_other_images_and_select_same_pc_handlers_by_core() {
    use crate::v1::{deployment_image::InspectedDeployment, metadata::Json};
    let p = MachineProfile::reference();
    let original = fixture::state_model_image(SOURCE, 0, true, 5);
    let mut deployment =
        crate::v1::metadata::parse_canonical(original.deployment().bytes()).unwrap();
    if let Json::Object(m) = &mut deployment {
        for key in ["contexts", "ranges"] {
            if let Json::Array(items) = m.get_mut(key).unwrap() {
                let mut copy = items.clone();
                for item in &mut copy {
                    if let Json::Object(item) = item {
                        item.insert("core".into(), Json::Number(1));
                    }
                }
                items.extend(copy);
            }
        }
    }
    let bytes = deployment.canonical();
    let make = |claims: Option<&DerivedResumeContracts>| {
        let mut files = vec![];
        for core in [0, 1] {
            let words: Vec<_> = original.regions()[0]
                .bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| u32::from_le_bytes(*b))
                .collect();
            let file = fixture::build_profile(&words, None, b"[]", Some(&bytes), &p, |m| {
                if let Json::Array(r) = m.get_mut("regions").unwrap()
                    && let Json::Object(r) = &mut r[0]
                {
                    r.insert("privilege".into(), Json::Number(1));
                }
                m.insert(
                    "handlers".into(),
                    claims.map_or_else(
                        || {
                            fixture::a(vec![fixture::o(vec![
                                ("pc", fixture::n(6)),
                                ("resume_contract_digest", fixture::s(&"00".repeat(32))),
                            ])])
                        },
                        |c| c.metadata_for_core(Some(core)),
                    ),
                );
            });
            files.push((core, file));
        }
        InspectedDeployment::from_files(files, &p).unwrap()
    };
    let draft = make(None);
    let derived = super::super::analyze_state_model(
        &AnalysisInputs::deployment_inputs(&draft, &p).unwrap(),
        &Default::default(),
    )
    .unwrap()
    .checked
    .resume_contracts;
    let joint = make(Some(&derived));
    let inputs = AnalysisInputs::deployment_inputs(&joint, &p).unwrap();
    let contracts = super::super::approval::check_v1(&inputs, &Default::default())
        .unwrap()
        .resume_contracts;
    for core in [0, 1] {
        let id = ContextId { core, thread: 0 };
        let source = contracts
            .runtime
            .iter()
            .find(|a| a.transition.context == id)
            .unwrap()
            .source
            .clone();
        let cap = capture(&inputs, source.clone());
        let view = ResumeStateView::new(&cap, id, None).unwrap();
        let matched = validate_resume(&inputs, &contracts, &view, &Default::default()).unwrap();
        let own = contracts
            .contracts()
            .iter()
            .find(|h| h.core() == Some(core))
            .unwrap();
        assert_eq!(matched.contract_digest(), own.digest());
        let mut changed = source;
        changed
            .contexts
            .get_mut(&ContextId {
                core: 1 - core,
                thread: 0,
            })
            .unwrap()
            .bank
            .registers
            .scalar[8] = Value::constant(17);
        let cap = capture(&inputs, changed);
        let view = ResumeStateView::new(&cap, id, None).unwrap();
        assert!(validate_resume(&inputs, &contracts, &view, &Default::default()).is_err());
    }
    // The pre-installation exact binding cannot validate an installed capture.
    let cap = capture(&inputs, contracts.runtime[0].source.clone());
    let id = contracts.runtime[0].transition.context;
    assert!(
        validate_resume(
            &AnalysisInputs::deployment_inputs(&draft, &p).unwrap(),
            &derived,
            &ResumeStateView::new(&cap, id, None).unwrap(),
            &Default::default()
        )
        .is_err()
    );
    println!("V1_JOINT_RESUME positives=2 other_context_rejections=2 stale_rejections=1");
}
