use super::super::tests::fixture;
use super::super::{
    analysis::{Certificate, infer},
    checker::check,
    domain::WordRange,
    model::*,
    request::{Names, RequestId, RequestStatus},
    state::*,
    time::Countdown,
};
use super::*;
use crate::v1::{Bank, Register, image::InspectedImage, profile::MachineProfile};
const ID: ContextId = ContextId { core: 0, thread: 0 };
const SOURCE: &str = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}\nhandler:\n{halt 0,0,0}";
fn graph() -> (InspectedImage, Certificate) {
    let image = fixture::state_model_image(SOURCE, 1, true, 5);
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let cert = infer(&inputs, &mut budget, &mut names).unwrap();
    check(&cert, &inputs, &mut budget, &mut names).unwrap();
    (image, cert)
}
fn user(s: &mut AnalysisState) -> &mut BankFacts {
    s.contexts.get_mut(&ID).unwrap().user_bank_mut()
}
fn wait(s: &mut AnalysisState) -> &mut WaitFacts {
    s.contexts.get_mut(&ID).unwrap().waiting_mut().unwrap()
}
fn footprint() -> Footprint {
    Footprint {
        space: Space::Local(0),
        starts: WordRange::constant(16),
        bytes: 8,
        write: false,
        affine: None,
    }
}
fn bytes(s: &AnalysisState) -> Vec<u8> {
    encode::state(s).unwrap().canonical()
}
#[test]
fn complete_joint_fact_encoding_binds_every_component() {
    let (_, cert) = graph();
    let base = cert
        .facts
        .values()
        .find(|s| {
            s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
                u.wait.is_some()
                    && u.bank.resources.tags[0]
                        .as_ref()
                        .is_some_and(|q| q.status.may_pending())
            })
        })
        .unwrap();
    let original = bytes(base);
    type Mutation = (&'static str, fn(&mut AnalysisState));
    let mutations: &[Mutation] = &[
        ("scalar range", |s| {
            user(s).registers.scalar[8].range = WordRange::new(0, 8, 2).unwrap()
        }),
        ("vector poison", |s| {
            user(s).registers.vector[1].poison = true
        }),
        ("branch range", |s| {
            user(s).registers.branch[1].range = WordRange::constant(7)
        }),
        ("predicate truth", |s| {
            user(s).registers.predicates[2].truth = 3
        }),
        ("predicate condition", |s| {
            user(s).registers.predicates[2].condition = Some(Condition {
                opcode: crate::v1::Opcode::CmpLtu,
                left: 8,
                right: 9,
                positive: true,
                pc: 0,
            })
        }),
        ("predicate dependencies", |s| {
            user(s).registers.predicates[2].dependencies.insert(0);
        }),
        ("exclusive", |s| {
            user(s).registers.exclusive.insert((2, 3));
        }),
        ("exhaustive", |s| {
            user(s).registers.exhaustive.insert((2, 3));
        }),
        ("pending", |s| {
            user(s)
                .registers
                .ready
                .insert(Register::new(Bank::Scalar, 8), 2);
        }),
        ("writeback calendar", |s| user(s).registers.ports[0][2] = 1),
        ("preparation", |s| {
            user(s).registers.preparations[1] = Some(Preparation {
                targets: BTreeSet::from([0]),
                age: 3,
            })
        }),
        ("LC", |s| {
            user(s).registers.lc.range = WordRange::constant(1)
        }),
        ("EC", |s| {
            user(s).registers.ec.range = WordRange::constant(1)
        }),
        ("RRB", |s| user(s).registers.rrb = 1),
        ("request status", |s| {
            user(s).resources.tags[0].as_mut().unwrap().status = RequestStatus::SUCCESS
        }),
        ("request progress", |s| {
            user(s).resources.tags[0]
                .as_mut()
                .unwrap()
                .progress
                .irreversible = true
        }),
        ("request eligibility", |s| {
            let q = user(s).resources.tags[0].as_mut().unwrap();
            q.eligible = !q.eligible;
        }),
        ("request extent", |s| {
            user(s).resources.tags[0].as_mut().unwrap().extent = WordRange::constant(1)
        }),
        ("request operands", |s| {
            user(s).resources.tags[0].as_mut().unwrap().operands[0] = Value::constant(32)
        }),
        ("request lease", |s| {
            user(s).resources.tags[0]
                .as_mut()
                .unwrap()
                .leases
                .push(footprint())
        }),
        ("request action", |s| {
            user(s).resources.tags[0].as_mut().unwrap().action = TagAction::Flush
        }),
        ("cache", |s| {
            user(s).resources.cache = Some(Cache {
                base: 4096,
                line: 64,
                sets: 1,
                ways: 1,
                resident: BTreeSet::from([1]),
                absent: Default::default(),
                fresh: Default::default(),
                remote: Default::default(),
                occupied: BTreeMap::from([(0, 1)]),
                pinned: BTreeSet::from([1]),
                dirty: BTreeSet::from([0]),
                busy: BTreeMap::from([(0, 255)]),
            })
        }),
        ("ACT", |s| {
            user(s).resources.act.push(Act {
                origin: None,
                destination: 8,
                footprint: footprint(),
                valid: true,
            })
        }),
        ("speculation", |s| {
            user(s).resources.speculation.insert(
                0,
                Speculation {
                    slot: 0,
                    order: 1,
                    alias: false,
                    bounds: BTreeSet::new(),
                    checks: BTreeSet::new(),
                    load: 0,
                    destination: 8,
                    footprint: footprint(),
                    checked: false,
                    bounded: true,
                    recovered: false,
                },
            );
        }),
        ("store epoch", |s| {
            user(s).resources.stores.push(footprint())
        }),
        ("commit", |s| {
            user(s).resources.commit.push(footprint());
            user(s).resources.commit_remaining = 16;
        }),
        ("wait original budget", |s| {
            wait(s).original_budget = Some(6)
        }),
        ("wait deadline", |s| {
            wait(s).deadline = Some(Countdown::exact(1))
        }),
        ("wait minimum", |s| wait(s).minimum = Countdown::exact(1)),
        ("wait publication", |s| {
            wait(s).publication = Countdown::exact(8)
        }),
        ("wait request", |s| wait(s).request = None),
        ("wait fence", |s| {
            let id = wait(s).request.unwrap();
            wait(s).fence.insert(id);
        }),
        ("wait continuation", |s| wait(s).continuation += 1),
        ("wait destination", |s| {
            wait(s).destination = Some(Register::new(Bank::Scalar, 9))
        }),
        ("saved delay", |s| {
            s.contexts
                .get_mut(&ID)
                .unwrap()
                .suspended
                .as_mut()
                .unwrap()
                .execution = Execution::Delay(Countdown::exact(3))
        }),
        ("saved cause", |s| {
            s.contexts
                .get_mut(&ID)
                .unwrap()
                .suspended
                .as_mut()
                .unwrap()
                .cause = crate::v1::diagnostic::Cause::Data
        }),
        ("original handler", |s| {
            s.contexts
                .get_mut(&ID)
                .unwrap()
                .suspended
                .as_mut()
                .unwrap()
                .handler_entry = None
        }),
        ("original fault PC", |s| {
            s.contexts
                .get_mut(&ID)
                .unwrap()
                .suspended
                .as_mut()
                .unwrap()
                .origin_pc = 0;
        }),
        ("mailbox", |s| {
            s.mailboxes.get_mut(&ID).unwrap().push_back(Message {
                identity: RequestId(909),
                release: None,
                sender: Some(ID),
                value: Value::constant(9),
            });
        }),
        ("ownership transfer receipt", |s| {
            let request = user(s).resources.tags[0]
                .as_ref()
                .unwrap()
                .identity
                .unwrap();
            s.ownership[0].state = Ownership::Transferring {
                from: ID,
                to: ID,
                request,
            };
            s.ownership_receipts.insert(request);
        }),
        ("control intentions", |s| {
            s.control_applied.insert(0);
        }),
        ("handler repair selector", |s| {
            s.contexts.get_mut(&ID).unwrap().special.selector = Some(8);
        }),
        ("saved external failure", |s| {
            let q = user(s).resources.tags[0].as_ref().unwrap().clone();
            let wait_pc = wait(s).pc;
            s.contexts
                .get_mut(&ID)
                .unwrap()
                .suspended
                .as_mut()
                .unwrap()
                .failure = Some(FailedRequest {
                identity: q.identity.unwrap(),
                dma: false,
                tag: 0,
                site: q.site,
                wait_pc,
                operation: q.operation,
                bytes: q.bytes,
                max_progress: q.progress_bound(),
                progress: q.progress,
            });
        }),
        ("discarded command history", |s| {
            let q = user(s).resources.tags[0].as_ref().unwrap().clone();
            s.contexts
                .get_mut(&ID)
                .unwrap()
                .suspended
                .as_mut()
                .unwrap()
                .discarded
                .push(DiscardedRequest {
                    identity: q.identity.unwrap(),
                    dma: false,
                    tag: 0,
                    site: q.site,
                    discard_pc: 0,
                    operation: q.operation,
                    bytes: q.bytes,
                    max_progress: q.progress_bound(),
                    status: RequestStatus::ERROR,
                    progress: q.progress,
                });
        }),
        ("retry restriction", |s| {
            let u = s.contexts.get_mut(&ID).unwrap().suspended.as_mut().unwrap();
            u.retryable = !u.retryable;
        }),
        ("scheduler owner", |s| s.cores[0].owner = Some(0)),
        ("scheduler cursor", |s| {
            s.cores[0].cursor = (s.cores[0].cursor + 1) % 4
        }),
        ("DMA service", |s| {
            s.cores[0].dma_available = s.cores[0].dma_available.map(|n| n - 1)
        }),
        ("shared writeback", |s| s.cores[0].ports[0][1] = 1),
        ("commit service", |s| s.cores[0].commit_used[0] = true),
        ("ownership", |s| s.ownership[0].state = Ownership::Unknown),
        ("other core", |s| s.cores[1].ports[0][1] = 1),
        ("other context", |s| {
            let mut c = s.contexts[&ID].clone();
            c.bank.registers.scalar[8] = Value::constant(9);
            s.contexts.insert(ContextId { core: 0, thread: 1 }, c);
        }),
        ("phase", |s| s.phase = (s.phase + 1) % 4),
        ("boundary", |s| s.stage = Stage::Advance),
        ("policy", |s| {
            s.policies.insert("required recovery proof".into());
        }),
    ];
    for (name, mutate) in mutations {
        let mut changed = base.clone();
        mutate(&mut changed);
        assert_ne!(original, bytes(&changed), "omitted {name}");
    }
    println!("V1_RESUME_ENCODING mutations={}", mutations.len());
}
#[test]
fn canonical_facts_ignore_consistent_nominal_and_affine_renaming() {
    let (_, cert) = graph();
    let base = cert
        .facts
        .values()
        .find(|s| s.contexts[&ID].waiting().is_some())
        .unwrap();
    let mut first = base.clone();
    for (index, offset) in [(8, 10), (9, 18)] {
        user(&mut first).registers.scalar[index].affine = Some(Affine {
            symbol: 7,
            scale: 1,
            offset,
        });
    }
    let mut renamed = first.clone();
    let ids: Vec<_> = renamed.live_ids().into_iter().collect();
    let map = ids
        .iter()
        .enumerate()
        .map(|(n, id)| (*id, RequestId((ids.len() - n) as u128 + 500)))
        .collect();
    renamed.test_rename(&map);
    for index in [8, 9] {
        let a = user(&mut renamed).registers.scalar[index]
            .affine
            .as_mut()
            .unwrap();
        a.symbol = 999;
        a.offset -= 1000;
    }
    assert_eq!(bytes(&first), bytes(&renamed));
    user(&mut renamed).registers.scalar[9]
        .affine
        .as_mut()
        .unwrap()
        .offset += 1;
    assert_ne!(bytes(&first), bytes(&renamed));
}
#[test]
fn renamed_checked_certificates_produce_the_same_contracts_without_normalization() {
    let (image, cert) = graph();
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let mut limits = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let checked = check(&cert, &inputs, &mut limits, &mut names).unwrap();
    let first = derive(&checked, &inputs, &mut limits).unwrap();
    let mut renamed = cert.clone();
    for state in renamed.facts.values_mut() {
        let ids: Vec<_> = state.live_ids().into_iter().collect();
        state.test_rename(
            &ids.iter()
                .enumerate()
                .map(|(n, id)| (*id, RequestId((ids.len() - n) as u128 + 500)))
                .collect(),
        );
    }
    renamed.facts = renamed.facts.into_values().map(|s| (s.key(), s)).collect();
    let mut limits = Budget::new(&Default::default()).unwrap();
    let checked = check(&renamed, &inputs, &mut limits, &mut names).unwrap();
    let second = derive(&checked, &inputs, &mut limits).unwrap();
    assert_eq!(first.metadata(), second.metadata());
    assert_eq!(first.facts, second.facts);
}
#[test]
fn contract_derivation_charges_work_and_retained_memory_and_never_returns_partial_evidence() {
    let (image, cert) = graph();
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let checked = check(
        &cert,
        &inputs,
        &mut Budget::new(&Default::default()).unwrap(),
        &mut Names::default(),
    )
    .unwrap();
    for case in 0..3 {
        let mut options = super::super::VerificationOptions::default();
        match case {
            0 => options.max_expansions = 1,
            1 => options.max_transition_bytes = 1024,
            _ => options.max_retained_bytes = 1,
        }
        let error = derive(&checked, &inputs, &mut Budget::new(&options).unwrap()).unwrap_err();
        assert!(
            error
                .obligation
                .contains(if case == 0 { "budget" } else { "memory" }),
            "{error}"
        );
    }
}
#[test]
fn checked_contract_derivation_rejects_other_input_bindings_and_forged_origins() {
    let (image, cert) = graph();
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let checked = check(
        &cert,
        &inputs,
        &mut Budget::new(&Default::default()).unwrap(),
        &mut Names::default(),
    )
    .unwrap();
    let other = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let error = derive(
        &checked,
        &AnalysisInputs::new(&other, &profile).unwrap(),
        &mut Budget::new(&Default::default()).unwrap(),
    )
    .unwrap_err();
    assert!(error.obligation.contains("binding"));
    for origin in [true, false] {
        let mut forged = cert.clone();
        let s = forged
            .facts
            .values_mut()
            .find(|s| {
                matches!(s.contexts[&ID].execution, Execution::Running)
                    && s.contexts[&ID].suspended.is_some()
            })
            .unwrap();
        let u = s.contexts.get_mut(&ID).unwrap().suspended.as_mut().unwrap();
        if origin {
            u.origin_pc = 0;
        } else {
            u.handler_entry = None;
        }
        forged.facts = forged.facts.into_values().map(|s| (s.key(), s)).collect();
        assert!(
            check(
                &forged,
                &inputs,
                &mut Budget::new(&Default::default()).unwrap(),
                &mut Names::default()
            )
            .is_err()
        );
    }
}
#[test]
fn scaled_alias_encoding_is_translation_invariant_and_binds_coefficients() {
    let (_, cert) = graph();
    let mut a = cert.facts.values().next().unwrap().clone();
    let mut b = a.clone();
    for (r, scale) in [(8, 1), (9, 8)] {
        user(&mut a).registers.scalar[r].affine = Some(Affine {
            symbol: 7,
            scale,
            offset: 0,
        });
        user(&mut b).registers.scalar[r].affine = Some(Affine {
            symbol: 900,
            scale,
            offset: 5 * scale as i128,
        });
    }
    assert_eq!(bytes(&a), bytes(&b));
    user(&mut b).registers.scalar[9]
        .affine
        .as_mut()
        .unwrap()
        .scale = 7;
    assert_ne!(bytes(&a), bytes(&b));
    println!("V1_BE_AFFINE_ENCODING positives=1 coefficient_mutations=1");
}
#[test]
fn origin_encoding_is_invariant_under_a_nonmonotone_identity_renaming() {
    let image = fixture::state_model_image(
        "{ld.a 8,0,0;ld.a 9,0,0}\n{nop.n 0,0,2}\n{add 10,8,9}\n{halt 0,0,0}",
        0,
        false,
        600,
    );
    let p = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &p).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let cert = infer(&inputs, &mut budget, &mut names).unwrap();
    check(&cert, &inputs, &mut budget, &mut names).unwrap();
    let a = cert
        .facts
        .values()
        .find(|s| s.contexts[&ID].bank.r(10).dependencies.len() == 2)
        .unwrap();
    let mut b = a.clone();
    let ids = user(&mut b)
        .resources
        .speculation
        .keys()
        .map(|id| (*id, 1000 - *id))
        .collect();
    user(&mut b).rename_origins(&ids);
    assert_eq!(bytes(a), bytes(&b));
    println!("V1_BE_ORIGIN_ENCODING renamings=1");
}
