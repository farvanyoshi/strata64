//! Adversarial certificates and lifecycle coverage all use the production driver.
use super::{analysis::*, checker::check, inputs::*, kernel, model::*, request::*, state::*, *};
use crate::v1::{deployment::ContextId, image::InspectedImage, profile::MachineProfile};
use std::collections::BTreeSet;
#[path = "../../../tests/support/v1_image.rs"]
pub(in crate::v1) mod fixture;
const ID: ContextId = ContextId { core: 0, thread: 0 };
fn graph(source: &str, mode: u64, handler: bool, budget: u64) -> (InspectedImage, Certificate) {
    let image = fixture::state_model_image(source, mode, handler, budget);
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let mut limits = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let c = infer(&inputs, &mut limits, &mut names).unwrap();
    check(&c, &inputs, &mut limits, &mut names).unwrap();
    (image, c)
}
fn recheck(c: &Certificate, image: &InspectedImage) -> VerificationResult<()> {
    let profile = MachineProfile::reference();
    check(
        c,
        &AnalysisInputs::new(image, &profile)?,
        &mut Budget::new(&Default::default())?,
        &mut Names::default(),
    )
    .map(|_| ())
}
fn handler(body: &str, repair: &str) -> String {
    format!("{{movi 1,0,0 [0,0]}}\n{{mov.rs 16,1,0}}\n{body}\n{{halt 0,0,0}}\nhandler:\n{repair}")
}

#[test]
fn guarded_control_reads_use_the_pre_issue_bank_even_when_predicates_change() {
    // Four guard snapshots x two I-slot orders. Compare both the literal
    // pre-issue decision and the checked graph, without using transfer helpers.
    let mut cases = 0;
    for initially_true in [false, true] {
        for overwritten_true in [false, true] {
            for read_first in [false, true] {
                let setup = if initially_true {
                    "{cmp.eq 2,0,0}"
                } else {
                    "{cmp.ne 2,0,0}"
                };
                let overwrite = if overwritten_true {
                    "cmp.eq 2,0,0"
                } else {
                    "cmp.ne 2,0,0"
                };
                let read = "(p2) mov.sr 8,28,0";
                let bundle = if read_first {
                    format!("{{{read}; {overwrite}}}")
                } else {
                    format!("{{{overwrite}; {read}}}")
                };
                let body = format!(
                    "{{movi 9,0,5}}\n{{mov.rs 28,9,0}}\n{{movi 8,0,7}}\n{setup}\n{bundle}\n{{halt 0,0,0}}"
                );
                let (_, cert) = graph(&handler("{trap 0,0,0}", &body), 0, true, 5);
                let terminal: Vec<_> = cert
                    .facts
                    .values()
                    .filter(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
                    .collect();
                assert!(!terminal.is_empty());
                for state in terminal {
                    let bank = &state.contexts[&ID].bank;
                    assert_eq!(
                        bank.r(8).range.singleton(),
                        Some(if initially_true { 5 } else { 7 })
                    );
                    assert_eq!(
                        bank.registers.predicates[2].truth,
                        if overwritten_true { 2 } else { 1 }
                    );
                }
                cases += 1;
            }
        }
    }
    println!("V1_CONTROL_SNAPSHOT guard_slot_cases={cases}");
}

#[test]
fn common_control_reads_use_current_budgets_and_pre_repair_saved_values_in_any_slot() {
    let body = "{movi 8,0,9}\n{mov.rs 24,8,0}\n{mov.sr 9,24,0; mov.sr 10,18,0}\n{movi 8,0,8}\n{mov.rs 32,8,0}\n{movi 8,0,17}\n{mov.rs 33,8,0}\n{mov.sr 11,33,0; add 12,0,0}\n{halt 0,0,0}";
    let (_, cert) = graph(&handler("{trap 0,0,0}", body), 0, true, 5);
    let terminal: Vec<_> = cert
        .facts
        .values()
        .filter(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
        .collect();
    assert!(!terminal.is_empty());
    for s in terminal {
        let bank = &s.contexts[&ID].bank;
        for (r, value) in [(9, 9), (10, 10), (11, 17)] {
            assert_eq!(bank.r(r).range.singleton(), Some(value));
            assert!(!bank.r(r).poison && bank.r(r).dependencies.is_empty());
        }
    }
    // An inactive repair-window read does not require a selector or suspension.
    graph(
        "{movi 8,0,7}\n{(p1) mov.sr 8,33,0}\n{halt 0,0,0}",
        0,
        false,
        5,
    );
}

#[test]
fn unknown_guards_preserve_both_special_read_results_and_actionable_hazard_paths() {
    let body = "{movi 9,0,5}\n{mov.rs 28,9,0}\n{movi 8,0,7}\n{ld.lsd 10,4,0}\n{nop.n 0,0,3}\n{cmp.eq 2,10,0}\n{(p2) mov.sr 8,28,0}\n{halt 0,0,0}";
    let (_, cert) = graph(&handler("{trap 0,0,0}", body), 0, true, 5);
    let mut covered = BTreeSet::new();
    for s in cert
        .facts
        .values()
        .filter(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
    {
        let range = s.contexts[&ID].bank.r(8).range;
        for v in [5, 7] {
            if range.contains(v) {
                covered.insert(v);
            }
        }
    }
    assert_eq!(covered, BTreeSet::from([5, 7]));
    // If a false read were spuriously published, comparing the old value would
    // erase this reachable multiply/call quiet-point violation.
    let invalid = handler(
        "{trap 0,0,0}",
        "{movi 8,0,7}\n{(p1) mov.sr 8,28,0}\n{movi 9,0,7}\n{cmp.eq 2,8,9}\n{(p3) br @safe}\n{mul 10,0,0}\n{br.call @helper}\nsafe:\n{halt 0,0,0}\nhelper:\n{br.ret 0,0,0}",
    );
    let i = fixture::state_model_image(&invalid, 0, true, 5);
    assert_eq!(
        analyze_state_model(
            &AnalysisInputs::new(&i, &MachineProfile::reference()).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation,
        "quiet point"
    );
}

#[test]
fn a_control_read_cannot_erase_its_speculative_guard_dependency() {
    let source = "{ld.s 8,0,0}\n{nop.n 0,0,3}\n{cmp.eq 2,8,0}\n{(p2) mov.sr 9,6,0}\n{movi 8,0,0}\n{cmp.eq 4,9,0}\n{(p4) br @done}\n{halt 0,0,0}\ndone:\n{halt 0,0,0}";
    let image = fixture::state_model_image(source, 0, false, 5);
    let p = MachineProfile::reference();
    let e = analyze_state_model(
        &AnalysisInputs::new(&image, &p).unwrap(),
        &Default::default(),
    )
    .unwrap_err();
    assert_eq!(e.obligation, "speculative control", "{e}");
}
#[test]
fn independent_checker_rejects_forged_bootstrap_and_missing_predecessor_coverage() {
    let (image, cert) = graph("{movi 8,0,7}\n{halt 0,0,0}", 0, false, 5);
    let mut forged = cert.clone();
    let p = MachineProfile::reference();
    let key = AnalysisState::bootstrap(&AnalysisInputs::new(&image, &p).unwrap())
        .unwrap()
        .key();
    forged
        .facts
        .get_mut(&key)
        .unwrap()
        .contexts
        .get_mut(&ID)
        .unwrap()
        .bank
        .registers
        .scalar[8] = Value::constant(9);
    assert!(
        recheck(&forged, &image)
            .unwrap_err()
            .obligation
            .contains("initialization")
    );
    let mut forged = cert.clone();
    let key = forged
        .facts
        .iter()
        .find(|(_, s)| s.contexts[&ID].entry == EntryKind::ControlFlow)
        .unwrap()
        .0
        .clone();
    forged.facts.remove(&key);
    assert!(recheck(&forged, &image).is_err());
    let other = fixture::state_model_image("{movi 8,0,6}\n{halt 0,0,0}", 0, false, 5);
    assert!(recheck(&cert, &other).is_err());
}
#[test]
fn request_status_joins_preserve_errors_leases_and_irreversible_progress() {
    let (image, cert) = graph(
        "{movi 1,0,16}\n{movi 2,0,16}\n{dma.put 1,0,2 [0]}\n{nop.n 0,0,4}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
        0,
        false,
        5,
    );
    let requests: Vec<_> = cert
        .facts
        .values()
        .filter_map(|s| s.contexts[&ID].user_bank().resources.dma[0].as_ref())
        .collect();
    assert!(requests.iter().any(|r| r.status.may_pending()));
    assert!(requests.iter().any(|r| r.status.may_success()));
    assert!(
        requests
            .iter()
            .any(|r| r.status.may_error() && r.progress.irreversible)
    );
    assert!(requests.iter().all(|r| !r.leases.is_empty()));
    assert!(requests.iter().any(|r| r.progress.confirmed.max() == 16));
    let mut forged = cert.clone();
    let key = forged
        .facts
        .iter()
        .find(|(_, s)| {
            s.contexts[&ID].user_bank().resources.dma[0]
                .as_ref()
                .is_some_and(|r| r.status.may_error())
        })
        .unwrap()
        .0
        .clone();
    let state = forged.facts.get_mut(&key).unwrap();
    state
        .contexts
        .get_mut(&ID)
        .unwrap()
        .user_bank_mut()
        .resources
        .dma[0]
        .as_mut()
        .unwrap()
        .status = RequestStatus::SUCCESS;
    assert!(recheck(&forged, &image).is_err());
}
#[test]
fn fault_cancellation_retains_user_bank_fixed_writes_commit_and_open_epoch() {
    let source = handler(
        "{movi 8,0,7}\n{mul 9,8,8}\n{ld.lsd 11,8,0;movi 10,0,9;bprep 1,@tail}\ntail:\n{nop.n 0,0,4}",
        "{halt 0,0,0}",
    );
    let (_, cert) = graph(&source, 0, true, 5);
    assert!(
        cert.facts
            .values()
            .any(|s| s.contexts[&ID]
                .suspended
                .as_ref()
                .is_some_and(|u| u.bank.registers.scalar[10].range.singleton() == Some(0)
                    && !u.bank.registers.ready.is_empty()
                    && u.bank.registers.preparations[1].is_none()))
    );
    assert!(cert.facts.values().any(|s| {
        s.contexts[&ID].entry == EntryKind::HandlerAfterDrain
            && s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
                u.bank.registers.ready.is_empty()
                    && u.bank.registers.scalar[9].range.singleton() == Some(49)
            })
    }));
    let (_, cert) = graph(
        &handler(
            "{st.s 0,0,0}\n{scommit 0,0,0}\n{trap 0,0,0}",
            "{halt 0,0,0}",
        ),
        0,
        true,
        5,
    );
    assert!(cert.facts.values().any(|s| {
        s.contexts[&ID]
            .suspended
            .as_ref()
            .is_some_and(|u| u.bank.resources.commit_remaining > 0)
    }));
    assert!(cert.facts.values().any(|s| s.cores[0].commit_used[0]));
    assert!(
        cert.facts
            .values()
            .filter(|s| s.contexts[&ID].entry == EntryKind::HandlerAfterDrain
                && s.contexts[&ID].suspended.as_ref().unwrap().cause
                    == crate::v1::diagnostic::Cause::Trap)
            .all(|s| s.contexts[&ID]
                .suspended
                .as_ref()
                .unwrap()
                .bank
                .resources
                .commit_remaining
                == 0)
    );
    let (_, cert) = graph(
        &handler("{st.s 0,0,0}\n{trap 0,0,0}", "{halt 0,0,0}"),
        0,
        true,
        5,
    );
    assert!(
        cert.facts
            .values()
            .filter(|s| s.contexts[&ID].entry == EntryKind::HandlerAfterDrain
                && s.contexts[&ID].suspended.as_ref().unwrap().cause
                    == crate::v1::diagnostic::Cause::Trap)
            .all(|s| s.contexts[&ID]
                .suspended
                .as_ref()
                .unwrap()
                .bank
                .resources
                .stores
                .len()
                == 1)
    );
}
#[test]
fn handler_cycles_age_preparations_requests_and_deadlines_but_freeze_saved_delay() {
    let source = handler(
        "{movi 2,0,1}\n{mov.rs 28,2,0}\n{bprep 1,@tail}\n{nop.n 0,0,7}\ntail:\n{nop.n 0,0,2}",
        "{movi 2,0,1}\n{mov.rs 29,2,0}\n{nop.n 0,0,4}\n{eret 0,0,0}",
    );
    let (_, cert) = graph(&source, 4, true, 5);
    let saved: Vec<_> = cert
        .facts
        .values()
        .filter_map(|s| s.contexts[&ID].suspended.as_ref())
        .collect();
    assert!(
        saved
            .iter()
            .any(|u| matches!(u.execution,Execution::Delay(t) if t.hi>1))
    );
    assert!(saved.iter().any(|u| {
        u.bank.registers.preparations[1]
            .as_ref()
            .is_some_and(|p| p.age == 4)
    }));
    // Any unchanged suspension-origin/delay partition must retain exactly the
    // same delay while handler instructions execute, independently of prep age.
    for u in &saved {
        if let Execution::Delay(t) = u.execution {
            assert!(t.lo == t.hi && t.lo <= 7);
        }
    }
    assert!(
        cert.facts
            .values()
            .any(|s| s.contexts[&ID].entry == EntryKind::Retry
                && matches!(s.contexts[&ID].execution,Execution::Delay(t) if t.hi>1))
    );
}
#[test]
fn alpha_names_and_stale_completion_rejection_survive_tag_reuse_loops() {
    let (_, cert) = graph(
        "loop:\n{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{br @loop}",
        0,
        false,
        5,
    );
    assert!(cert.facts.len() < 1000);
    let state = cert
        .facts
        .values()
        .find(|s| {
            s.contexts[&ID].bank.resources.tags[0]
                .as_ref()
                .is_some_and(|r| r.eligible && r.status.may_pending())
        })
        .unwrap();
    let mut rebased = state.clone();
    let old = rebased.contexts[&ID].bank.resources.tags[0]
        .as_ref()
        .unwrap()
        .identity
        .unwrap();
    let mut names = Names::default();
    for _ in 0..1000 {
        names.fresh().unwrap();
    }
    rebased.rebase(&mut names).unwrap();
    assert!(
        kernel::complete(&mut rebased, ID, old, true, domain::WordRange::constant(8))
            .unwrap_err()
            .obligation
            .contains("stale")
    );
    rebased.canonicalize();
    assert_eq!(rebased, *state);
}
#[test]
fn forged_suspensions_cannot_establish_handler_or_retry_assumptions() {
    let (image, cert) = graph(&handler("{trap 0,0,0}", "{eret 0,0,0}"), 0, true, 5);
    let mut forged = cert.clone();
    let key = forged
        .facts
        .iter()
        .find(|(_, s)| s.contexts[&ID].entry == EntryKind::HandlerAfterDrain)
        .unwrap()
        .0
        .clone();
    forged
        .facts
        .get_mut(&key)
        .unwrap()
        .contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .bank
        .registers
        .scalar[9] = Value::constant(123);
    assert!(recheck(&forged, &image).is_err());
}
#[test]
fn saved_physical_repairs_invalidate_preparations_before_concrete_validation() {
    // CTXSEL b1=bank3,index1 (193); 193 = 1 + 3*64.
    let source = handler(
        "{bprep 1,@tail}\n{trap 0,0,0}\ntail:\n{nop.n 0,0,4}",
        "{movi 2,0,1 [3]}\n{mov.rs 32,2,0}\n{mov.rs 33,0,0}\n{halt 0,0,0}",
    );
    let (image, cert) = graph(&source, 0, true, 5);
    assert!(cert.facts.values().any(|s| {
        s.contexts[&ID].bank.registers.scalar[2].range.singleton() == Some(193)
            && s.contexts[&ID]
                .suspended
                .as_ref()
                .is_some_and(|u| u.bank.registers.preparations[1].is_none())
    }));
    assert!(analyze_v1(&image, &MachineProfile::reference(), &Default::default()).is_err());
}
#[test]
fn ready_before_wait_fences_and_timed_publication_have_distinct_lifecycles() {
    let (_, cert) = graph(
        "{ldg.async 0,0,0}\n{nop.n 0,0,5}\n{fence 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
        1,
        false,
        3,
    );
    assert!(cert.facts.values().any(|s| {
        s.contexts[&ID].bank.resources.tags[0]
            .as_ref()
            .is_some_and(|r| r.status.may_success())
            && s.contexts[&ID].pc == 2
    }));
    assert!(cert.facts.values().any(|s| {
        s.contexts[&ID]
            .wait
            .as_ref()
            .is_some_and(|w| w.kind == WaitKind::Async)
            && s.contexts[&ID].bank.resources.tags[0].is_some()
    }));
    for s in cert.facts.values() {
        if let Some(w) = s.contexts[&ID].waiting() {
            assert_eq!(w.original_budget, Some(3));
            if w.outcome == Outcome::Success {
                assert!(w.deadline.unwrap().zero());
            }
        }
    }
}
#[test]
fn driver_joins_do_not_erase_status_progress_or_suspend_and_ownership_shapes() {
    let (_, cert) = graph(
        &handler(
            "{movi 2,0,16}\n{dma.put 0,0,2 [0]}\n{trap 0,0,0}",
            "{halt 0,0,0}",
        ),
        0,
        true,
        5,
    );
    let state = cert
        .facts
        .values()
        .find(|s| {
            s.contexts[&ID].suspended.is_some()
                && s.contexts[&ID].user_bank().resources.dma[0]
                    .as_ref()
                    .is_some_and(|r| r.eligible)
        })
        .unwrap();
    let mut a = state.clone();
    let mut b = state.clone();
    a.contexts
        .get_mut(&ID)
        .unwrap()
        .user_bank_mut()
        .resources
        .dma[0]
        .as_mut()
        .unwrap()
        .status = RequestStatus::SUCCESS;
    b.contexts
        .get_mut(&ID)
        .unwrap()
        .user_bank_mut()
        .resources
        .dma[0]
        .as_mut()
        .unwrap()
        .status = RequestStatus::ERROR;
    b.contexts
        .get_mut(&ID)
        .unwrap()
        .user_bank_mut()
        .resources
        .dma[0]
        .as_mut()
        .unwrap()
        .progress
        .irreversible = true;
    let mut joined = a.clone();
    joined
        .join(
            &b,
            Widening {
                values: true,
                time: true,
            },
        )
        .unwrap();
    assert!(
        super::checker::inclusion(&a, &joined, &mut Budget::new(&Default::default()).unwrap())
            .is_ok()
            && super::checker::inclusion(
                &b,
                &joined,
                &mut Budget::new(&Default::default()).unwrap()
            )
            .is_ok()
    );
    let r = joined.contexts[&ID].user_bank().resources.dma[0]
        .as_ref()
        .unwrap();
    assert!(r.status.may_success() && r.status.may_error() && r.progress.irreversible);
    let mut incompatible = state.clone();
    incompatible.ownership[0].state = Ownership::Unknown;
    assert!(
        joined
            .join(
                &incompatible,
                Widening {
                    values: false,
                    time: false
                }
            )
            .is_err()
    );
    let mut incompatible = state.clone();
    incompatible
        .contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .pc += 1;
    assert!(
        joined
            .join(
                &incompatible,
                Widening {
                    values: false,
                    time: false
                }
            )
            .is_err()
    );
}
#[test]
fn tag_discard_releases_only_a_completed_or_error_allocation() {
    // The handler reads no user data; the graph explores pending/success/error
    // requests. An unconditional cancel must reject its pending predecessor.
    let source = handler(
        "{ldg.async 0,0,0}\n{trap 0,0,0}",
        "{tag.cancel 0,0,0}\n{halt 0,0,0}",
    );
    let image = fixture::state_model_image(&source, 0, true, 5);
    assert!(
        analyze_state_model(
            &AnalysisInputs::new(&image, &MachineProfile::reference()).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .to_string()
        .contains("tag cancellation")
    );
}
#[path = "../../../tests/support/v1_boundary_oracle.rs"]
pub(super) mod boundary_oracle;
#[test]
fn independent_boundary_oracle_challenges_deadline_interrupt_and_consumption_order() {
    use boundary_oracle::{Latch, Response};
    let source = handler(
        "{movi 2,0,1}\n{mov.rs 28,2,0}\n{ldg.async 0,0,0}\n{ldg.wait 8,0,0}",
        "{halt 0,0,0}",
    );
    let (_, cert) = graph(&source, 5, true, 3);
    let wait_pc = crate::v1::assembly::assemble(
        source.split("{ldg.wait").next().unwrap(),
        Default::default(),
    )
    .unwrap()
    .len();
    let mut challenged = 0;
    for at in 0..=5 {
        for error in [false, true] {
            for irq in [None, Some(1), Some(2), Some(3)] {
                for o in boundary_oracle::wait(3, at, error, irq) {
                    let covered = cert.facts.values().any(|s| {
                        if s.stage != Stage::Issue(0) || s.phase as u64 != (6 + o.cycle) % 4 {
                            return false;
                        }
                        let c = &s.contexts[&ID];
                        if o.consumed {
                            return c.waiting().is_none()
                                && c.pc == wait_pc + 1
                                && c.bank.resources.tags[0].is_none();
                        }
                        let Some(w) = c.waiting().filter(|w| w.pc == wait_pc) else {
                            return false;
                        };
                        let actual = match o.latched {
                            Latch::Pending => Outcome::Pending,
                            Latch::Success => Outcome::Success,
                            Latch::Error => Outcome::External,
                            Latch::Deadline => Outcome::Deadline,
                        };
                        w.original_budget == Some(3)
                            && w.deadline.is_some_and(|t| t.contains(o.remaining))
                            && w.outcome == actual
                            && c.suspended.is_some() == o.suspended
                            && s.request(ID, w.request.unwrap())
                                .is_some_and(|r| match o.response {
                                    Response::Pending => r.status.may_pending(),
                                    Response::Success => r.status.may_success(),
                                    Response::Error => r.status.may_error(),
                                })
                    });
                    assert!(
                        covered,
                        "missing concrete boundary {o:?}, response at {at}, error={error}, irq={irq:?}"
                    );
                    challenged += 1;
                }
            }
        }
    }
    assert!(challenged >= 90);
    eprintln!("V1_BOUNDARY_ORACLE scenarios=48 observations={challenged}");
}
fn two_thread_image(source: &str, mode: u64) -> InspectedImage {
    two_thread_image_with_budget(source, mode, 5)
}
fn two_thread_image_with_budget(source: &str, mode: u64, budget: u64) -> InspectedImage {
    two_actor_image(
        source,
        mode,
        budget,
        &MachineProfile::reference(),
        ContextId { core: 0, thread: 1 },
    )
}
fn two_actor_image(
    source: &str,
    mode: u64,
    budget: u64,
    p: &MachineProfile,
    other: ContextId,
) -> InspectedImage {
    use fixture::{a, n, o, s};
    let first = source.split("second:\n").next().unwrap();
    let second = crate::v1::assembly::assemble(first, Default::default())
        .unwrap()
        .len();
    let ranges = [ID, other]
        .into_iter()
        .flat_map(|id| {
            let core = id.core as u64;
            let thread = id.thread as u64;
            [
                o(vec![
                    ("base", n(32768 + thread * 32768)),
                    ("bytes", n(32768)),
                    ("core", n(core)),
                    ("kind", s("stack")),
                    ("thread", n(thread)),
                ]),
                o(vec![
                    ("base", n(524288 - (thread + 1) * 4096)),
                    ("bytes", n(4096)),
                    ("core", n(core)),
                    ("kind", s("trap")),
                    ("thread", n(thread)),
                ]),
            ]
        })
        .collect();
    let deployment = o(vec![
        (
            "contexts",
            a(vec![
                o(vec![("core", n(0)), ("entry", n(0)), ("thread", n(0))]),
                o(vec![
                    ("core", n(other.core as u64)),
                    ("entry", n(second as u64)),
                    ("thread", n(other.thread as u64)),
                ]),
            ]),
        ),
        ("mode", n(mode)),
        ("ranges", a(ranges)),
        ("wait_budgets", a(vec![n(budget); 4])),
    ])
    .canonical();
    let words = crate::v1::assembly::assemble(source, Default::default()).unwrap();
    InspectedImage::parse(
        &fixture::analysis_image(&words, b"[]", Some(&deployment), p),
        p,
    )
    .unwrap()
}
fn image_graph(image: &InspectedImage) -> Certificate {
    let p = MachineProfile::reference();
    let inputs = AnalysisInputs::new(image, &p).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let c = infer(&inputs, &mut budget, &mut names).unwrap();
    check(&c, &inputs, &mut budget, &mut names).unwrap();
    c
}
#[test]
fn fixed_interleave_keeps_idle_opportunities_and_switch_wait_wakeup_does_not_preempt() {
    let image = two_thread_image(
        "{movi 8,0,1}\n{halt 0,0,0}\nsecond:\n{movi 9,0,2}\n{halt 0,0,0}",
        2,
    );
    let cert = image_graph(&image);
    let p = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &p).unwrap();
    assert!(cert.facts.values().any(|s| s.stage == Stage::Issue(0)
        && s.phase == 2
        && kernel::issuing_context(s, &inputs).is_none()));
    assert!(
        cert.facts
            .values()
            .all(|s| kernel::issuing_context(s, &inputs).is_none_or(|id| id.thread == s.phase))
    );
    let image = two_thread_image(
        "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{movi 9,0,7}\n{halt 0,0,0}\nsecond:\n{nop.n 0,0,7}\n{halt 0,0,0}",
        0,
    );
    let cert = image_graph(&image);
    assert!(cert.facts.values().any(|s| s.cores[0].owner == Some(1)
        && matches!(s.contexts[&ID].execution, Execution::Running)
        && s.contexts[&ID].pc == 2));
    assert!(cert.facts.values().any(|s| s.cores[0].owner==Some(1) && matches!(s.contexts[&ContextId{core:0,thread:1}].execution,Execution::Delay(t) if t.hi>1)));
}
#[test]
fn completed_error_discard_is_reached_through_checked_handler_control_flow() {
    let source = handler(
        "{stg 0,0,0}\n{ldg.wait 8,0,0}",
        "{mov.sr 8,18,0}\n{movi 9,0,9}\n{cmp.eq 2,8,9}\n{(p3) br @done}\n{tag.cancel 0,0,0}\ndone:\n{halt 0,0,0}",
    );
    let (_, cert) = graph(&source, 0, true, 5);
    assert!(cert.facts.values().any(|s| {
        s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
            u.bank.resources.tags[0].is_none()
                && u.discarded.iter().any(|d| {
                    d.tag == 0 && d.operation == crate::v1::Opcode::Stg && d.status.may_error()
                })
        })
    }));
}
#[test]
fn ownership_transfer_is_explicit_retains_allocation_and_requires_consuming_success() {
    let source = "{movi 1,0,0}\n{movi 2,0,16}\n{dma.get 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let image = fixture::state_model_image_with_owned(source, 0, false, 5, true);
    let p = MachineProfile::reference();
    let proposals = [
        ControlProposal {
            context: ID,
            at_pc: 4,
            intent: ControlIntent::BeginOwnership {
                base: 0,
                target: ID,
                dma: true,
                tag: 0,
            },
        },
        ControlProposal {
            context: ID,
            at_pc: 5,
            intent: ControlIntent::PublishOwnership { base: 0 },
        },
    ];
    let inputs = AnalysisInputs::new(&image, &p)
        .unwrap()
        .with_control_proposals(&proposals)
        .unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let cert = infer(&inputs, &mut budget, &mut names).unwrap();
    check(&cert, &inputs, &mut budget, &mut names).unwrap();
    assert!(cert.facts.values().any(|s| s.ownership.iter().any(
        |o| matches!(o.state,Ownership::Transferring{request,..} if s.request(ID,request).is_some())
    )));
    assert!(cert.facts.values().any(|s| {
        s.control_applied.len() == 2
            && s.ownership
                .iter()
                .any(|o| o.base == 0 && o.state == Ownership::Owned(ID))
    }));
    let bad = [
        proposals[0],
        ControlProposal {
            at_pc: 4,
            ..proposals[1]
        },
    ];
    let inputs = AnalysisInputs::new(&image, &p)
        .unwrap()
        .with_control_proposals(&bad)
        .unwrap();
    assert!(
        analyze_state_model(&inputs, &Default::default())
            .unwrap_err()
            .obligation
            .contains("ownership publication")
    );
}

#[test]
fn alternate_permission_bit_does_not_reclassify_an_unchanged_retry() {
    let (_, cert) = graph(
        &handler(
            "{trap 0,0,0}",
            "{movi 2,0,3}\n{mov.rs 22,2,0}\n{eret 0,0,0}",
        ),
        0,
        true,
        5,
    );
    assert!(
        cert.facts
            .values()
            .any(|s| s.contexts[&ID].entry == EntryKind::Retry)
    );
    assert!(
        cert.facts
            .values()
            .all(|s| s.contexts[&ID].entry != EntryKind::AlternateQuiet)
    );
}
#[test]
fn mailbox_delivery_and_consumption_keep_identity_and_value_through_owner_switches() {
    let image = two_thread_image(
        "{movi 1,0,1}\n{movi 2,0,7}\n{mbox.send 0,1,2}\n{ldg.wait 8,0,0}\n{halt 0,0,0}\nsecond:\n{mbox.recv 9,0,0}\n{halt 0,0,0}",
        0,
    );
    let cert = image_graph(&image);
    let receiver = ContextId { core: 0, thread: 1 };
    assert!(cert.facts.values().any(|s| {
        s.mailboxes[&receiver]
            .front()
            .is_some_and(|m| m.value.range.contains(7))
    }));
    assert!(cert.facts.values().any(|s| {
        s.contexts[&receiver].bank.registers.scalar[9]
            .range
            .singleton()
            == Some(7)
            && s.mailboxes[&receiver].is_empty()
    }));
    for s in cert
        .facts
        .values()
        .filter(|s| !s.mailboxes[&receiver].is_empty())
    {
        let mut copy = s.clone();
        let mut names = Names::default();
        for _ in 0..256 {
            names.fresh().unwrap();
        }
        copy.rebase(&mut names).unwrap();
        copy.canonicalize();
        assert_eq!(&copy, s);
    }
}
#[test]
fn interrupted_branch_bubbles_resume_the_saved_target_delay() {
    let source = handler(
        "{movi 2,0,1}\n{mov.rs 28,2,0}\n{br @tail}\ntail:\n{nop.n 0,0,2}",
        "{mov.rs 28,0,0}\n{movi 2,0,1}\n{mov.rs 29,2,0}\n{nop.n 0,0,4}\n{eret 0,0,0}",
    );
    let (_, cert) = graph(&source, 4, true, 5);
    assert!(cert.facts.values().any(|s| {
        s.contexts[&ID]
            .suspended
            .as_ref()
            .is_some_and(|u| matches!(u.execution,Execution::Delay(t) if t.lo==2))
    }));
    assert!(
        cert.facts
            .values()
            .any(|s| s.contexts[&ID].entry == EntryKind::Retry
                && matches!(s.contexts[&ID].execution,Execution::Delay(t) if t.lo==2))
    );
}
#[test]
fn a_guaranteed_dynamic_fault_cannot_hide_later_static_obligations() {
    let p = MachineProfile::reference();
    let sources = [
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{mul 8,0,0}\n{ld.lsd 9,1,0;mov 10,8,0}\n{nop.n 0,0,4}\n{halt 0,0,0}",
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{ldg.async 0,0,0}\n{ld.lsd 9,1,0;ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{ld.lsd 9,1,0;movi 8,0,1;movi 8,0,2}\n{nop.n 0,0,4}\n{halt 0,0,0}",
    ];
    for source in sources {
        let image = fixture::state_model_image(source, 0, false, 5);
        assert!(
            analyze_v1(&image, &p, &Default::default()).is_err(),
            "accepted hidden static hazard: {source}"
        );
    }
    let (_, c) = graph(
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{ld.lsd 9,1,0;movi 8,0,1}\n{halt 0,0,0}",
        0,
        false,
        5,
    );
    assert!(c.facts.values().any(|s| {
        s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
            u.cause == crate::v1::diagnostic::Cause::Data
                && u.bank.registers.scalar[8].range.singleton() == Some(0)
        })
    }));
}
#[test]
fn inactive_memory_and_nontrapping_arithmetic_do_not_invent_issue_faults() {
    for source in [
        "{(p1) ld.lsd 8,0,0}\n{nop.n 0,0,3}\n{halt 0,0,0}",
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{add 8,1,1}\n{cmp.eq 2,8,0}\n{halt 0,0,0}",
    ] {
        let (_, c) = graph(source, 0, false, 5);
        assert!(
            c.facts
                .values()
                .all(|s| s.contexts[&ID].suspended.is_none())
        );
    }
    let (_, c) = graph(
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{ld.s 8,1,0}\n{nop.n 0,0,3}\n{movi 8,0,0}\n{halt 0,0,0}",
        0,
        false,
        5,
    );
    assert!(
        c.facts
            .values()
            .all(|s| s.contexts[&ID].suspended.is_none()),
        "speculated access failure must be poison, not a Data trap"
    );
}
#[test]
fn suppressed_access_still_faults_on_a_poisoned_base() {
    let source = handler(
        "{trap 0,0,0}\n{ld.s 9,8,0}\n{nop.n 0,0,3}\n{movi 8,0,0}\n{movi 9,0,0}",
        "{mov.sr 8,18,0}\n{movi 9,0,10}\n{cmp.eq 2,8,9}\n{(p3) br @done}\n{movi 2,0,8}\n{mov.rs 32,2,0}\n{movi 2,0,1}\n{mov.rs 34,2,0}\n{movi 2,0,5}\n{mov.rs 17,2,0}\n{movi 2,0,2}\n{mov.rs 22,2,0}\n{eret 0,0,0}\ndone:\n{halt 0,0,0}",
    );
    let (_, c) = graph(&source, 0, true, 5);
    assert!(c.facts.values().any(|s| {
        s.contexts[&ID]
            .suspended
            .as_ref()
            .is_some_and(|u| u.cause == crate::v1::diagnostic::Cause::Poison)
    }));
    assert!(c.facts.values().all(|s| {
        s.contexts[&ID]
            .suspended
            .as_ref()
            .is_none_or(|u| u.cause != crate::v1::diagnostic::Cause::Data)
    }));
}
#[test]
fn privilege_and_known_invalid_control_values_cancel_before_effects() {
    for (source, cause) in [
        (
            "{mov.rs 23,0,0}\n{mov.sr 8,18,0}\n{halt 0,0,0}",
            crate::v1::diagnostic::Cause::Privilege,
        ),
        (
            "{mov.rs 0,0,0}\n{halt 0,0,0}",
            crate::v1::diagnostic::Cause::Privilege,
        ),
        (
            "{movi 8,0,63 [0xfffffff,0xfffffff]}\n{mov.rs 4,8,0}\n{halt 0,0,0}",
            crate::v1::diagnostic::Cause::Illegal,
        ),
    ] {
        let (image, c) = graph(source, 0, false, 5);
        assert!(c.facts.values().any(|s| {
            s.contexts[&ID]
                .suspended
                .as_ref()
                .is_some_and(|u| u.cause == cause)
        }));
        let report = analyze_v1(&image, &MachineProfile::reference(), &Default::default()).unwrap();
        assert!(!report.dynamic_checks.is_empty());
    }
}
#[test]
fn parsing_faults_are_architectural_and_do_not_become_numeric_overflow_faults() {
    let (_, c) = graph(
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{varint.d 8,1,1}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        0,
        false,
        5,
    );
    assert!(c.facts.values().any(|s| {
        s.contexts[&ID]
            .suspended
            .as_ref()
            .is_some_and(|u| u.cause == crate::v1::diagnostic::Cause::Varint)
    }));
    assert!(c.facts.values().all(|s| {
        s.contexts[&ID]
            .suspended
            .as_ref()
            .is_none_or(|u| u.cause == crate::v1::diagnostic::Cause::Varint)
    }));
    let (_, c) = graph("{varint.d 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}", 0, false, 5);
    assert!(
        c.facts
            .values()
            .all(|s| s.contexts[&ID].suspended.is_none())
    );
}
#[test]
fn zero_byte_dma_finishes_without_external_error_or_deadline() {
    let (_, c) = graph(
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{dma.get 1,1,0 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
        1,
        false,
        1,
    );
    assert!(
        c.facts
            .values()
            .any(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
    );
    assert!(
        c.facts
            .values()
            .all(|s| s.contexts[&ID].suspended.is_none())
    );
}
#[test]
fn local_no_work_completion_does_not_require_an_older_fabric_response() {
    // A zero-byte command has no fabric linearization event. Its consuming
    // wait can finish while an unrelated older async request is still pending.
    let source =
        "{ldg.async 0,0,0}\n{dma.get 0,0,0 [0]}\n{dma.wait 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}";
    for mode in 0..4 {
        let (_, cert) = graph(source, mode, false, 1);
        assert!(
            cert.facts.values().any(|state| {
                let c = &state.contexts[&ID];
                c.pc == 4
                    && c.bank.resources.dma[0].is_none()
                    && c.bank.resources.tags[0]
                        .as_ref()
                        .is_some_and(|r| r.status.may_pending())
            }),
            "mode {mode} lost the local no-work completion path"
        );
    }
}
#[test]
fn discarded_suspended_waits_cannot_be_retried_or_reissued() {
    let source = handler(
        "{stg 0,0,0}\n{ldg.wait 8,0,0}",
        "{mov.sr 8,18,0}\n{movi 9,0,9}\n{cmp.eq 2,8,9}\n{(p3) br @done}\n{tag.cancel 0,0,0}\n{movi 2,0,1}\n{mov.rs 22,2,0}\n{eret 0,0,0}\ndone:\n{halt 0,0,0}",
    );
    let image = fixture::state_model_image(&source, 0, true, 5);
    let p = MachineProfile::reference();
    let result = std::panic::catch_unwind(|| {
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default(),
        )
    });
    assert!(result.is_ok());
    assert!(
        result
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("discarded allocation")
    );
}
#[test]
fn fault_policy_covers_the_closed_catalog_and_nontrapping_families() {
    use super::faults::{Policy, policy};
    assert_eq!(crate::v1::catalog::OPS.len(), 163);
    for op in crate::v1::catalog::OPS {
        if op.class == 2 {
            assert_eq!(policy(op.opcode), Policy::None, "{}", op.name);
        }
    }
    for source in [
        "{fadd 8,0,0 [0]}",
        "{vadd 8,0,0 [3]}",
        "{aesenc 8,0,0}",
        "{varint.len 8,0,0}",
    ] {
        let text = format!("{source}\n{{nop.n 0,0,8}}\n{{halt 0,0,0}}");
        let (_, c) = graph(&text, 0, false, 5);
        assert!(
            c.facts
                .values()
                .all(|s| s.contexts[&ID].suspended.is_none()),
            "invented numeric fault for {source}"
        );
    }
}
#[test]
fn known_first_fault_has_bundle_priority_and_cancels_later_parsing() {
    let (_, c) = graph(
        "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{ld.lsd 9,1,0;varint.d 8,1,1}\n{nop.n 0,0,4}\n{halt 0,0,0}",
        0,
        false,
        5,
    );
    assert!(
        c.facts
            .values()
            .any(|s| s.contexts[&ID].suspended.is_some())
    );
    assert!(
        c.facts
            .values()
            .filter_map(|s| s.contexts[&ID].suspended.as_ref())
            .all(|u| u.cause == crate::v1::diagnostic::Cause::Data)
    );
}

#[test]
fn nontrapping_varint_helpers_retain_zero_result_recovery_paths() {
    for op in ["varint.len", "varint.elen"] {
        let rb = if op == "varint.len" { 1 } else { 0 };
        let source = format!(
            "{{movi 1,0,63 [0xfffffff,0xfffffff]}}\n{{{op} 8,1,{rb}}}\n{{nop.n 0,0,3}}\n{{cmp.eq 2,8,0}}\n{{mul 9,0,0}}\n{{(p2) mov 10,9,0}}\n{{nop.n 0,0,4}}\n{{halt 0,0,0}}"
        );
        let image = fixture::state_model_image(&source, 0, false, 5);
        let error =
            analyze_v1(&image, &MachineProfile::reference(), &Default::default()).unwrap_err();
        assert!(
            error.to_string().contains("readiness"),
            "lost zero-result recovery path for {op}: {error}"
        );
    }
}

#[test]
fn bounded_variable_dma_uses_actual_extent_and_captures_all_parameters() {
    let source = "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{movi 9,0,8}\n{cmp.leu 2,8,9}\n{(p3) br @done}\n{movi 1,0,16}\n{dma.get 1,0,8 [0]}\n{movi 1,0,32;movi 8,0,0}\n{dma.wait 0,0,0}\ndone:\n{halt 0,0,0}";
    let (_, c) = graph(source, 0, false, 5);
    let mut found = false;
    for q in c
        .facts
        .values()
        .filter_map(|s| s.contexts[&ID].user_bank().resources.dma[0].as_ref())
    {
        assert_eq!(q.bytes, 8);
        assert!(q.extent.contains(0) && q.extent.contains(8));
        assert_eq!(q.operands.len(), 3);
        assert_eq!(q.operands[2].range.singleton(), Some(16));
        assert!(q.operands[1].range.contains(8));
        assert!(q.progress.confirmed.max() <= 8);
        found = true;
    }
    assert!(found);
    let source = "{movi 1,0,16}\n{movi 2,0,16}\n{movi 3,0,2}\n{movi 4,0,8}\n{movi 5,0,56}\n{dma.get2d 1,2,3 [0xa20]}\n{movi 1,0,48;movi 4,0,0}\n{movi 3,0,0;movi 5,0,0}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let (_, c) = graph(source, 0, false, 5);
    for q in c
        .facts
        .values()
        .filter_map(|s| s.contexts[&ID].user_bank().resources.dma[0].as_ref())
    {
        let values: Vec<_> = q
            .operands
            .iter()
            .map(|v| v.range.singleton().unwrap())
            .collect();
        assert_eq!(values, vec![16, 2, 16, 8, (-8i64) as u64]);
    }
}

#[test]
fn zero_block_with_unknown_count_avoids_list_and_endpoint_obligations() {
    for op in ["dma.get2d", "dma.gather", "dma.scatter"] {
        let descriptor = if op == "dma.get2d" { "0xa20" } else { "0x20" };
        let source = format!(
            "{{ld.lsd 8,0,0}}\n{{nop.n 0,0,2}}\n{{movi 1,0,63 [0xfffffff,0xfffffff]}}\n{{{op} 1,1,8 [{descriptor}]}}\n{{dma.wait 0,0,0}}\n{{halt 0,0,0}}"
        );
        let (_, c) = graph(&source, 1, false, 1);
        assert!(
            c.facts
                .values()
                .any(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
        );
        assert!(c.facts.values().all(|s| {
            s.contexts[&ID]
                .suspended
                .as_ref()
                .is_none_or(|u| u.pc == 0 && u.cause == crate::v1::diagnostic::Cause::Data)
        }));
        for q in c
            .facts
            .values()
            .filter_map(|s| s.contexts[&ID].user_bank().resources.dma[0].as_ref())
        {
            assert!(q.leases.is_empty());
            assert_eq!(q.extent.singleton(), Some(0));
            assert_eq!(q.bytes, 0);
            assert!(!q.status.may_error());
        }
    }
}

#[test]
fn variable_extent_and_implicit_capture_claims_are_independently_checked() {
    let source = "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{movi 9,0,8}\n{cmp.leu 2,8,9}\n{(p3) br @done}\n{movi 1,0,16}\n{dma.get 1,0,8 [0]}\n{dma.wait 0,0,0}\ndone:\n{halt 0,0,0}";
    let (image, c) = graph(source, 0, false, 5);
    let key = c
        .facts
        .iter()
        .find(|(_, s)| s.contexts[&ID].user_bank().resources.dma[0].is_some())
        .unwrap()
        .0
        .clone();
    for mutation in 0..3 {
        let mut forged = c.clone();
        let q = forged
            .facts
            .get_mut(&key)
            .unwrap()
            .contexts
            .get_mut(&ID)
            .unwrap()
            .user_bank_mut()
            .resources
            .dma[0]
            .as_mut()
            .unwrap();
        match mutation {
            0 => q.extent = super::domain::WordRange::constant(8),
            1 => q.extent = super::domain::WordRange::new(0, 9, 1).unwrap(),
            _ => {
                q.operands.pop();
            }
        }
        assert!(
            recheck(&forged, &image).is_err(),
            "accepted forged variable request {mutation}"
        );
    }
}

#[test]
fn cas_expected_operand_is_captured_before_its_source_is_rewritten() {
    let (_, c) = graph(
        "{movi 2,0,7}\n{movi 3,0,9}\n{amo.cas 0,0,2 [3]}\n{movi 3,0,11}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
        0,
        false,
        5,
    );
    let requests: Vec<_> = c
        .facts
        .values()
        .filter_map(|s| s.contexts[&ID].user_bank().resources.tags[0].as_ref())
        .collect();
    assert!(!requests.is_empty());
    for q in requests {
        assert_eq!(
            q.operands
                .iter()
                .map(|v| v.range.singleton().unwrap())
                .collect::<Vec<_>>(),
            vec![0, 7, 9]
        );
    }
}

#[test]
fn resident_fills_and_clean_flushes_keep_leases_without_external_work() {
    let source = "{movi 1,0,0 [0x40]}\n{movi 2,0,6 [0x20]}\n{sc.cfg 0,1,2}\n{sc.flush 0,0,0 [0]}\n{dma.wait 0,0,0}\n{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let p = MachineProfile::reference();
    let d=crate::v1::metadata::parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":4096,"bytes":64,"core":0,"kind":"cache","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap().canonical();
    let words = crate::v1::assembly::assemble(source, Default::default()).unwrap();
    let image =
        InspectedImage::parse(&fixture::analysis_image(&words, b"[]", Some(&d), &p), &p).unwrap();
    let c = image_graph(&image);
    let flush_pc = *image
        .structure()
        .bundles()
        .iter()
        .find(|(_, b)| {
            b.instructions
                .iter()
                .any(|i| i.opcode == crate::v1::Opcode::ScFlush)
        })
        .unwrap()
        .0;
    assert!(c.facts.values().all(|s| {
        s.contexts[&ID]
            .suspended
            .as_ref()
            .is_none_or(|u| u.pc != flush_pc)
    }));
    let mut operations = std::collections::BTreeSet::new();
    for q in c
        .facts
        .values()
        .filter_map(|s| s.contexts[&ID].user_bank().resources.dma[0].as_ref())
        .filter(|q| q.bytes == 0)
    {
        operations.insert(q.operation);
        assert!(!q.leases.is_empty());
        assert_eq!(q.extent.singleton(), Some(0));
        assert!(!q.status.may_error());
        assert_eq!(q.progress.confirmed.max(), 0);
    }
    assert_eq!(
        operations,
        std::collections::BTreeSet::from([crate::v1::Opcode::ScFill, crate::v1::Opcode::ScFlush])
    );
}

#[test]
fn shared_act_invalidation_scopes_affine_names_to_their_register_bank() {
    let image = two_thread_image("{halt 0,0,0}\nsecond:\n{halt 0,0,0}", 0);
    let p = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &p).unwrap();
    let mut state = AnalysisState::bootstrap(&inputs).unwrap();
    let other = ContextId { core: 0, thread: 1 };
    let write = Footprint {
        space: Space::Local(0),
        starts: super::domain::WordRange::new(0, 32, 1).unwrap(),
        bytes: 8,
        write: true,
        affine: Some(Affine {
            scale: 1,
            symbol: 7,
            offset: 0,
        }),
    };
    let mut record = write.clone();
    record.write = false;
    record.affine = Some(Affine {
        scale: 1,
        symbol: 7,
        offset: 16,
    });
    for id in [ID, other] {
        state
            .contexts
            .get_mut(&id)
            .unwrap()
            .bank
            .resources
            .act
            .push(Act {
                origin: None,
                destination: 8,
                footprint: record.clone(),
                valid: true,
            });
    }
    kernel::invalidate_memory(&mut state, (ID, false), &write);
    assert!(state.contexts[&ID].bank.resources.act[0].valid);
    assert!(!state.contexts[&other].bank.resources.act[0].valid);
    // Two independently chosen concrete origins can alias despite the equal
    // symbolic number. In one bank their common-origin offset proves separation.
    for first in 0..=16u64 {
        for second in 0..=16u64 {
            let a = first..first + 8;
            let b = second..second + 8;
            if a.start < b.end && b.start < a.end {
                assert!(!state.contexts[&other].bank.resources.act[0].valid);
            }
        }
    }
}

#[test]
fn commit_has_no_address_failure_after_its_epoch_is_checked() {
    let (_, c) = graph(
        "{st.s 0,0,0}\n{scommit 0,0,0}\n{nop.n 0,0,15}\n{halt 0,0,0}",
        0,
        false,
        5,
    );
    assert!(
        c.facts
            .values()
            .all(|s| s.contexts[&ID].suspended.as_ref().is_none_or(|u| u.pc != 1))
    );
    assert!(
        c.facts
            .values()
            .any(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
    );
}

#[test]
fn external_failure_evidence_survives_discard_and_keeps_generation_bits_unknown() {
    let source = handler(
        "{stg 0,0,0}\n{ldg.wait 8,0,0}",
        "{mov.sr 8,18,0}\n{movi 9,0,9}\n{cmp.eq 2,8,9}\n{(p3) br @done}\n{mov.sr 10,38,0}\n{mov.sr 11,39,0}\n{tag.cancel 0,0,0}\n{mov.sr 12,38,0}\n{mov.sr 13,39,0}\ndone:\n{halt 0,0,0}",
    );
    let (image, c) = graph(&source, 0, true, 5);
    let mut retained = false;
    let mut read_after_discard = false;
    for s in c.facts.values() {
        let Some(u) = s.contexts[&ID]
            .suspended
            .as_ref()
            .filter(|u| u.cause == crate::v1::diagnostic::Cause::External)
        else {
            continue;
        };
        let f = u.failure.as_ref().unwrap();
        assert!(!f.dma && f.tag == 0 && f.operation == crate::v1::Opcode::Stg);
        assert_eq!(u.wait.as_ref().unwrap().failure, Some(f.identity));
        if u.bank.resources.tags[0].is_none() {
            retained = true;
            let mut copy = s.clone();
            let mut names = Names::default();
            for _ in 0..256 {
                names.fresh().unwrap();
            }
            copy.rebase(&mut names).unwrap();
            copy.canonicalize();
            assert_eq!(&copy, s);
            if s.contexts[&ID].bank.registers.scalar[12].range.min() == 1 {
                read_after_discard = true;
                let tag = s.contexts[&ID].bank.registers.scalar[12].range;
                assert_eq!(tag.stride(), 64);
                assert!(tag.contains(1) && tag.contains(u64::MAX - 62));
            }
        }
    }
    assert!(retained && read_after_discard);
    let p = MachineProfile::reference();
    let report = analyze_state_model(
        &AnalysisInputs::new(&image, &p).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert!(
        report
            .checked
            .entries
            .iter()
            .filter_map(|e| e.fault())
            .filter_map(|f| f.failed_request())
            .any(|f| f.tag() == 0 && f.may_have_irreversible_effects())
    );
    for mutation in 0..6 {
        let mut forged = c.clone();
        let state = forged
            .facts
            .values_mut()
            .find(|s| {
                s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
                    u.failure.as_ref().is_some_and(|f| f.progress.irreversible)
                        && u.bank.resources.tags[0].is_none()
                })
            })
            .unwrap();
        let u = state
            .contexts
            .get_mut(&ID)
            .unwrap()
            .suspended
            .as_mut()
            .unwrap();
        match mutation {
            0 => u.failure = None,
            1 => u.failure.as_mut().unwrap().identity = u.wait.as_ref().unwrap().identity,
            2 => {
                u.failure.as_mut().unwrap().progress.confirmed =
                    super::domain::WordRange::constant(8)
            }
            3 => u.failure.as_mut().unwrap().progress.irreversible = false,
            4 => u.failure.as_mut().unwrap().tag = 1,
            _ => u.wait.as_mut().unwrap().failure = None,
        }
        assert!(
            recheck(&forged, &image).is_err(),
            "accepted forged failure {mutation}"
        );
    }
}

#[test]
fn fenced_errors_explore_each_tag_and_dma_errors_keep_progress_units() {
    let (_, c) = graph(
        &handler(
            "{stg 0,0,0}\n{stg 1,0,0}\n{fence 0,0,0}\n{ldg.wait 8,0,0}\n{ldg.wait 9,1,0}",
            "{halt 0,0,0}",
        ),
        0,
        true,
        5,
    );
    let tags: std::collections::BTreeSet<_> = c
        .facts
        .values()
        .filter_map(|s| s.contexts[&ID].suspended.as_ref())
        .filter_map(|u| u.failure.as_ref())
        .map(|f| f.tag)
        .collect();
    assert_eq!(tags, std::collections::BTreeSet::from([0, 1]));
    for (command, blocks, max_progress) in [
        ("{dma.put 0,1,4 [3]}", false, 16),
        ("{dma.scatter 1,0,2 [0x1b]}", true, 2),
    ] {
        let body = format!(
            "{{st.lsd 0,0,0}}\n{{st.lsd 0,0,0 [0,8]}}\n{{movi 1,0,16}}\n{{movi 2,0,2}}\n{{movi 3,0,8}}\n{{movi 4,0,16}}\n{command}\n{{dma.wait 3,0,0}}"
        );
        let (_, c) = graph(
            &handler(&body, "{mov.sr 10,38,0}\n{mov.sr 11,39,0}\n{halt 0,0,0}"),
            0,
            true,
            5,
        );
        let failures: Vec<_> = c
            .facts
            .values()
            .filter_map(|s| s.contexts[&ID].suspended.as_ref())
            .filter_map(|u| u.failure.as_ref())
            .collect();
        assert!(!failures.is_empty());
        assert!(failures.iter().all(|f| f.dma
            && f.tag == 3
            && f.progress.blocks == blocks
            && f.max_progress == max_progress
            && f.bytes == 16));
        assert!(failures.iter().any(|f| f.progress.irreversible));
    }
}

#[test]
fn independent_status_oracle_covers_later_completions_after_merged_prefixes() {
    let source = handler(
        "{stg 0,0,0}\n{stg 1,0,0}\n{fence 0,0,0}\n{ldg.wait 8,0,0}\n{ldg.wait 9,1,0}",
        "{halt 0,0,0}",
    );
    let (image, c) = graph(&source, 0, true, 5);
    let before = c
        .facts
        .values()
        .find(|s| {
            s.contexts[&ID].suspended.is_none()
                && (0..2).all(|tag| {
                    s.contexts[&ID].bank.resources.tags[tag]
                        .as_ref()
                        .is_some_and(|q| q.eligible)
                })
        })
        .unwrap();
    let p = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &p).unwrap();
    let status = |mask: u8| {
        let mut parts = vec![];
        if mask & 1 != 0 {
            parts.push(RequestStatus::PENDING)
        }
        if mask & 2 != 0 {
            parts.push(RequestStatus::SUCCESS)
        }
        if mask & 4 != 0 {
            parts.push(RequestStatus::ERROR)
        }
        parts.into_iter().reduce(RequestStatus::join).unwrap()
    };
    for a in 1..8u8 {
        for b in 1..8u8 {
            let mut state = before.clone();
            state.stage = Stage::External(0);
            state.contexts.get_mut(&ID).unwrap().bank.resources.tags[0]
                .as_mut()
                .unwrap()
                .status = status(a);
            state.contexts.get_mut(&ID).unwrap().bank.resources.tags[1]
                .as_mut()
                .unwrap()
                .status = status(b);
            let mut expected = std::collections::BTreeSet::new();
            // Enumerate concrete P/S/E combinations independently. A completed later
            // request cannot precede a still-pending earlier operation.
            for first in 0..3 {
                for second in 0..3 {
                    if a & (1 << first) == 0 || b & (1 << second) == 0 || first == 0 && second != 0
                    {
                        continue;
                    }
                    if first == 0 {
                        expected.insert(0);
                    } else if second == 0 {
                        expected.insert(1);
                    }
                }
            }
            let edges =
                kernel::successors(&state, &inputs, &mut Names::default(), 32 * 1024 * 1024)
                    .unwrap();
            let observed: std::collections::BTreeSet<_> = edges
                .iter()
                .filter(|e| e.label.starts_with("external:"))
                .map(|e| e.label.rsplit(':').nth(1).unwrap().parse::<u8>().unwrap() - 1)
                .collect();
            assert!(
                expected.is_subset(&observed),
                "status masks {a}/{b}: missing {:?}",
                expected.difference(&observed).collect::<Vec<_>>()
            );
            if a == 1 {
                assert!(!observed.contains(&1));
            }
        }
    }
    println!("V1_REQUEST_STATUS_ORACLE mask_pairs=49");
}

#[test]
fn all_successful_fence_paths_still_require_consuming_their_tags() {
    let p = MachineProfile::reference();
    let source = "{stg 0,0,0}\n{stg 1,0,0}\n{fence 0,0,0}\n{halt 0,0,0}";
    let image = fixture::state_model_image(source, 0, false, 5);
    assert!(
        analyze_v1(&image, &p, &Default::default())
            .unwrap_err()
            .to_string()
            .contains("quiet point")
    );
    let good = source.replace(
        "{halt 0,0,0}",
        "{ldg.wait 8,0,0}\n{ldg.wait 9,1,0}\n{halt 0,0,0}",
    );
    graph(&good, 0, false, 5);
}

#[test]
fn joined_wait_readiness_covers_both_switch_owner_decisions() {
    let image = two_thread_image(
        "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}\nsecond:\n{nop.n 0,0,3}\n{halt 0,0,0}",
        0,
    );
    let cert = image_graph(&image);
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let start = cert
        .facts
        .values()
        .find(|s| {
            s.stage == Stage::Issue(0)
                && s.cores[0].owner == Some(0)
                && s.contexts[&ID].pc == 1
                && matches!(s.contexts[&ID].execution, Execution::Running)
                && s.contexts[&ID].suspended.is_none()
                && matches!(
                    s.contexts[&ContextId { core: 0, thread: 1 }].execution,
                    Execution::Running
                )
                && s.contexts[&ID].bank.resources.tags[0].is_some()
        })
        .unwrap();
    for mask in 1..8u8 {
        let statuses = [
            RequestStatus::PENDING,
            RequestStatus::SUCCESS,
            RequestStatus::ERROR,
        ];
        let mut state = start.clone();
        state.contexts.get_mut(&ID).unwrap().bank.resources.tags[0]
            .as_mut()
            .unwrap()
            .status = statuses
            .iter()
            .enumerate()
            .filter(|(n, _)| mask & (1 << n) != 0)
            .map(|(_, status)| *status)
            .reduce(RequestStatus::join)
            .unwrap();
        let edges =
            kernel::successors(&state, &inputs, &mut Names::default(), 32 * 1024 * 1024).unwrap();
        let owners: std::collections::BTreeSet<_> =
            edges.iter().map(|e| e.state.cores[0].owner).collect();
        // Success already at issue or a pending response at the first boundary
        // may give D=1. An eager yield remains a conservative alternative.
        assert_eq!(owners.contains(&Some(0)), mask & 3 != 0, "{mask}");
        assert_eq!(owners.contains(&Some(1)), mask & 5 != 0, "{mask}");
        for e in edges.iter().filter(|e| e.state.cores[0].owner == Some(0)) {
            assert_eq!(
                e.state.contexts[&ID].bank.resources.tags[0]
                    .as_ref()
                    .unwrap()
                    .status,
                state.contexts[&ID].bank.resources.tags[0]
                    .as_ref()
                    .unwrap()
                    .status
            );
        }
    }
    assert!(
        cert.facts
            .values()
            .any(|s| s.cores[0].owner == Some(0) && s.contexts[&ID].pc == 2)
    );
    assert!(
        cert.facts
            .values()
            .any(|s| s.cores[0].owner == Some(1) && s.contexts[&ID].pc == 2)
    );
    println!("V1_WAIT_OWNER_ORACLE masks=7");
}

#[test]
fn variable_zero_publication_preserves_the_nonblocking_wait_path() {
    let image = two_thread_image(
        "{ldg.async 0,0,0}\n{ldg.wait 2,0,0}\n{movi 3,0,1}\n{and 2,2,3}\n{movi 1,0,0 [0x200]}\n{dma.get 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}\nsecond:\n{nop.n 0,0,3}\n{halt 0,0,0}",
        0,
    );
    let cert = image_graph(&image);
    // The request can have zero actual bytes despite a positive lease envelope.
    // Its completed zero-size path keeps owner 0. Positive publication yields.
    assert!(cert.facts.values().any(|s| {
        s.cores[0].owner == Some(0)
            && s.contexts[&ID]
                .wait
                .as_ref()
                .is_some_and(|w| w.kind == WaitKind::Dma && w.publication.zero())
    }));
    assert!(cert.facts.values().any(|s| {
        s.cores[0].owner == Some(1)
            && s.contexts[&ID]
                .wait
                .as_ref()
                .is_some_and(|w| w.kind == WaitKind::Dma && w.publication.hi > 0)
    }));
}

#[test]
fn pending_response_at_the_first_wait_boundary_can_keep_the_issuing_owner() {
    for mode in [0, 1] {
        let image = two_thread_image_with_budget(
            "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{movi 9,0,7}\n{halt 0,0,0}\nsecond:\n{nop.n 0,0,3}\n{halt 0,0,0}",
            mode,
            1,
        );
        let cert = image_graph(&image);
        let profile = MachineProfile::reference();
        let inputs = AnalysisInputs::new(&image, &profile).unwrap();
        let mut start = cert
            .facts
            .values()
            .find(|s| {
                s.stage == Stage::Issue(0)
                    && s.cores[0].owner == Some(0)
                    && s.contexts[&ID].pc == 1
                    && matches!(s.contexts[&ID].execution, Execution::Running)
                    && s.contexts[&ID].suspended.is_none()
                    && matches!(
                        s.contexts[&ContextId { core: 0, thread: 1 }].execution,
                        Execution::Running
                    )
            })
            .unwrap()
            .clone();
        start.contexts.get_mut(&ID).unwrap().bank.resources.tags[0]
            .as_mut()
            .unwrap()
            .status = RequestStatus::PENDING;
        for arrives in [false, true] {
            let mut states = vec![start.clone()];
            let mut completed = vec![];
            let mut names = Names::default();
            for _ in 0..32 {
                let mut next = vec![];
                for state in states {
                    for edge in
                        kernel::successors(&state, &inputs, &mut names, 32 * 1024 * 1024).unwrap()
                    {
                        if edge.label.starts_with("external:")
                            && (!arrives || !edge.label.ends_with(":true"))
                        {
                            continue;
                        }
                        if arrives
                            && edge.label.starts_with("external-none:")
                            && edge.state.contexts[&ID].bank.resources.tags[0]
                                .as_ref()
                                .is_some_and(|q| q.status.may_pending())
                        {
                            continue;
                        }
                        if edge.state.stage == Stage::Issue(0) {
                            completed.push(edge.state);
                        } else {
                            next.push(edge.state);
                        }
                    }
                }
                states = next;
                if states.is_empty() {
                    break;
                }
            }
            assert!(states.is_empty(), "one boundary did not terminate");
            // Independent concrete rule: a first-boundary response gives D=1;
            // otherwise the next ready context issues. Later wakeups cannot preempt.
            let expected = if arrives { 0 } else { 1 };
            assert!(
                completed.iter().any(|s| kernel::issuing_context(s, &inputs)
                    == Some(ContextId {
                        core: 0,
                        thread: expected
                    })
                    && (!arrives || s.contexts[&ID].pc == 2)),
                "arrives={arrives}"
            );
        }
    }
    println!("V1_ONE_CYCLE_OWNER modes=2 schedules=4");
}

#[test]
fn recovery_views_distinguish_double_fault_from_the_preserved_original_cause() {
    let source = handler(
        "{trap 0,0,0}",
        "{movi 8,0,63 [0xfffffff,0xfffffff]}\n{ld.lsd 9,8,0}\n{nop.n 0,0,3}\n{halt 0,0,0}",
    );
    let image = fixture::state_model_image(&source, 0, true, 5);
    let p = MachineProfile::reference();
    let report = analyze_state_model(
        &AnalysisInputs::new(&image, &p).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let views: Vec<_> = report
        .checked
        .entries
        .iter()
        .filter(|e| e.execution() == "double-fault")
        .filter_map(|e| e.fault())
        .collect();
    assert!(!views.is_empty());
    assert!(
        views
            .iter()
            .all(|v| v.cause_code() == 11 && v.original_cause_code() == 10)
    );
}

#[test]
fn unproved_error_csr_contents_cannot_erase_a_scheduled_path() {
    for register in [38, 39] {
        let source = format!(
            "{{mov.sr 8,{register},0}}\n{{cmp.ne 2,8,0}}\n{{mul 9,0,0}}\n{{(p2) mov 10,9,0}}\n{{nop.n 0,0,3}}\n{{halt 0,0,0}}"
        );
        let image = fixture::state_model_image(&source, 0, false, 5);
        let error =
            analyze_v1(&image, &MachineProfile::reference(), &Default::default()).unwrap_err();
        assert!(error.to_string().contains("readiness"), "{error}");
    }
}

#[test]
fn discard_history_retains_unreported_errors_and_rejects_forged_effects() {
    let source = handler(
        "{stg 0,0,0}\n{stg 1,0,0}\n{fence 0,0,0}\n{ldg.wait 8,0,0}\n{ldg.wait 9,1,0}",
        "{mov.sr 8,18,0}\n{movi 9,0,9}\n{cmp.eq 2,8,9}\n{(p3) br @done}\n{mov.sr 8,17,0}\n{movi 9,0,6}\n{cmp.eq 2,8,9}\n{(p3) br @done}\n{mov.sr 10,38,0}\n{movi 11,0,63 [0]}\n{and 10,10,11}\n{movi 11,0,5}\n{cmp.eq 2,10,11}\n{(p3) br @done}\n{tag.cancel 0,0,0}\n{tag.cancel 1,0,0}\ndone:\n{halt 0,0,0}",
    );
    let (image, cert) = graph(&source, 0, true, 5);
    let state = cert
        .facts
        .values()
        .find(|s| {
            s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
                u.discarded.len() == 2
                    && u.discarded[0].status.may_error()
                    && u.discarded[0].progress.irreversible
                    && u.discarded[0].progress.confirmed.max() > 0
            })
        })
        .unwrap();
    let saved = state.contexts[&ID].suspended.as_ref().unwrap();
    assert_eq!(saved.failure.as_ref().unwrap().tag, 1);
    assert_eq!(saved.discarded[0].tag, 0);
    assert_eq!(saved.discarded[1].tag, 1);
    assert!(saved.bank.resources.tags.iter().all(Option::is_none));
    let mut renamed = state.clone();
    let mut names = Names::default();
    for _ in 0..256 {
        names.fresh().unwrap();
    }
    renamed.rebase(&mut names).unwrap();
    renamed.canonicalize();
    assert_eq!(&renamed, state);
    let view = entry::EntryFacts::view(state, ID);
    let discarded = view.fault().unwrap().discarded_requests();
    assert_eq!(discarded.len(), 2);
    assert!(discarded[0].may_have_failed() && discarded[0].may_have_irreversible_effects());
    for mutation in 0..8 {
        let mut forged = cert.clone();
        let s = forged.facts.get_mut(&state.key()).unwrap();
        let u = s.contexts.get_mut(&ID).unwrap().suspended.as_mut().unwrap();
        match mutation {
            0 => u.discarded.clear(),
            1 => u.discarded[0].progress.irreversible = false,
            2 => u.discarded[0].progress.confirmed = domain::WordRange::constant(0),
            3 => u.discarded[0].status = RequestStatus::SUCCESS,
            4 => u.discarded[0].identity = u.discarded[1].identity,
            5 => u.discarded[0].discard_pc = u.discarded[0].site,
            6 => u.discarded[0].tag = 7,
            _ => u.discarded.push(u.discarded[0].clone()),
        }
        assert!(
            recheck(&forged, &image).is_err(),
            "discard mutation {mutation}"
        );
    }
    println!("V1_RECOVERY_HISTORY mutations=8");
}

#[test]
fn discarded_suspended_fences_never_gain_vacuous_success_or_a_new_deadline() {
    let source = handler(
        "{stg 0,0,0}\n{fence 0,0,0}\n{ldg.wait 8,0,0}",
        "{mov.sr 8,18,0}\n{movi 9,0,9}\n{cmp.eq 2,8,9}\n{(p3) br @done}\n{tag.cancel 0,0,0}\ndone:\n{halt 0,0,0}",
    );
    let (image, cert) = graph(&source, 0, true, 5);
    let mut state = cert
        .facts
        .values()
        .find(|s| {
            s.contexts[&ID]
                .suspended
                .as_ref()
                .is_some_and(|u| !u.discarded.is_empty())
        })
        .unwrap()
        .clone();
    state.stage = Stage::Latch(0);
    let w = state
        .contexts
        .get_mut(&ID)
        .unwrap()
        .suspended
        .as_mut()
        .unwrap()
        .wait
        .as_mut()
        .unwrap();
    // A discarded wait may also have been interrupted before it latched. This
    // local relation test exercises that abstract shape without authorizing an
    // arbitrary handler or giving it a new request identity/deadline.
    w.outcome = Outcome::Pending;
    w.failure = None;
    w.original_budget = Some(1);
    w.deadline = Some(time::Countdown::exact(0));
    w.minimum = time::Countdown::exact(0);
    let inputs_profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &inputs_profile).unwrap();
    let edges =
        kernel::successors(&state, &inputs, &mut Names::default(), 32 * 1024 * 1024).unwrap();
    assert!(!edges.is_empty());
    assert!(edges.iter().all(
        |e| e.state.contexts[&ID].waiting().is_some_and(
            |w| w.outcome == Outcome::Pending && w.deadline == Some(time::Countdown::exact(0))
        )
    ));
}

#[test]
fn second_fault_stop_is_an_explicit_runtime_requirement_from_checked_states() {
    let image = fixture::state_model_image(
        "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{movi 1,0,1 [8128]}\n{ld.lsd 8,1,0}\n{halt 0,0,0}",
        0,
        true,
        5,
    );
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let report = analyze_state_model(&input, &Default::default()).unwrap();
    let (image, cert) = graph(
        "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{movi 1,0,1 [8128]}\n{ld.lsd 8,1,0}\n{halt 0,0,0}",
        0,
        true,
        5,
    );
    let terminal: Vec<_> = cert
        .facts
        .values()
        .filter(|s| matches!(s.contexts[&ID].execution, Execution::DoubleFault))
        .collect();
    assert!(!terminal.is_empty());
    for state in terminal {
        let context = &state.contexts[&ID];
        assert_eq!(context.suspended.as_ref().unwrap().origin_pc, 4);
        assert_eq!(
            context
                .suspended
                .as_ref()
                .unwrap()
                .bank
                .r(1)
                .range
                .singleton(),
            Some(6)
        );
        assert!(report.checked.dynamic_checks.contains(&DynamicCheck {
            context: ID,
            pc: context.pc,
            kind: DynamicCheckKind::DoubleFaultStop
        }));
    }
    let simple = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let simple = analyze_v1(&simple, &p, &Default::default()).unwrap();
    assert!(
        !simple
            .dynamic_checks
            .iter()
            .any(|d| d.kind == DynamicCheckKind::DoubleFaultStop)
    );
    // A forged terminal handler cannot erase its original suspended bank.
    let mut changed = cert.clone();
    for state in changed.facts.values_mut() {
        if matches!(state.contexts[&ID].execution, Execution::DoubleFault) {
            state
                .contexts
                .get_mut(&ID)
                .unwrap()
                .suspended
                .as_mut()
                .unwrap()
                .bank
                .registers
                .scalar[1] = Value::constant(520193);
        }
    }
    assert!(recheck(&changed, &image).is_err());
    let mut forged = cert.clone();
    for state in forged.facts.values_mut() {
        if matches!(state.contexts[&ID].execution, Execution::DoubleFault) {
            state.contexts.get_mut(&ID).unwrap().suspended = None;
        }
    }
    assert!(recheck(&forged, &image).is_err());
    println!("V1_DOUBLE_FAULT_REQUIREMENT positives=1 ordinary_exclusions=1 forged_rejections=2");
}

#[test]
fn independent_bundle_overlap_oracle_requires_cancellation_before_any_effect() {
    // Literal byte sets, not the verifier's footprint/disjointness functions.
    let mut cases = 0;
    for (load, width) in [
        ("ld.lsb.u", 1),
        ("ld.lsh.u", 2),
        ("ld.lsw.u", 4),
        ("ld.lsd", 8),
        ("vld", 32),
    ] {
        for offset in [0, 32, 64] {
            for write in [false, true] {
                for enabled in [false, true] {
                    let left = if write {
                        "st.lsd 0,0,0"
                    } else {
                        "ld.lsd 10,0,0"
                    };
                    let source = format!(
                        "{{cmp.{} 2,0,0}}\n{{{left}; (p2) {load} 9,0,0 [0,{offset}]; movi 12,0,9}}\n{{nop.n 0,0,16}}\n{{halt 0,0,0}}",
                        if enabled { "eq" } else { "ne" }
                    );
                    let image = fixture::state_model_image(&source, 0, false, 5);
                    let p = MachineProfile::reference();
                    let input = AnalysisInputs::new(&image, &p).unwrap();
                    let mut budget = Budget::new(&Default::default()).unwrap();
                    let mut names = Names::default();
                    let cert = infer(&input, &mut budget, &mut names).unwrap();
                    let checked = check(&cert, &input, &mut budget, &mut names).unwrap();
                    let overlap =
                        enabled && write && (offset..offset + width).any(|b| (0..8).contains(&b));
                    let pc = 1;
                    let mut cancelled = false;
                    let mut succeeded = false;
                    for state in checked.joint().filter(|s| {
                        kernel::issuing_context(s, &input) == Some(ID) && s.contexts[&ID].pc == pc
                    }) {
                        for edge in
                            kernel::successors(state, &input, &mut names, budget.working_limit)
                                .unwrap()
                        {
                            let next = &edge.state.contexts[&ID];
                            if let Some(saved) = &next.suspended {
                                if saved.cause == crate::v1::diagnostic::Cause::Data {
                                    cancelled = true;
                                    assert_eq!(saved.bank.r(12).range.singleton(), Some(0));
                                    assert!(!edge.state.cores[0].pending_words.contains_key(&0));
                                    assert!(edge.evidence.dynamic.contains(&DynamicCheck {
                                        context: ID,
                                        pc,
                                        kind: DynamicCheckKind::BundleMemoryOverlap,
                                    }));
                                }
                            } else if next.pc == input.program().bundles()[&pc].end {
                                succeeded = true;
                            }
                        }
                    }
                    assert_eq!(
                        cancelled, overlap,
                        "missing/unexpected Data cancellation: {source}"
                    );
                    assert_eq!(
                        succeeded, !overlap,
                        "forbidden/suppressed successful issue: {source}"
                    );
                    if overlap && load == "ld.lsb.u" {
                        let mut forged = cert.clone();
                        forged.facts.retain(|_, s| {
                            s.contexts[&ID]
                                .suspended
                                .as_ref()
                                .is_none_or(|u| u.origin_pc != pc)
                        });
                        assert!(
                            recheck(&forged, &image).is_err(),
                            "omitted overlap fault path passed checking"
                        );
                    }
                    cases += 1;
                }
            }
        }
    }
    println!("V1_BUNDLE_OVERLAP_ORACLE cases={cases} writes_cancelled_atomically=true");
}

#[test]
fn possible_bundle_overlap_keeps_both_paths_but_complementary_guards_exclude_it() {
    let p = MachineProfile::reference();
    for complement in [false, true] {
        let guard = if complement { 3 } else { 2 };
        let source = format!(
            "{{ldg.async 0,0,0}}\n{{ldg.wait 8,0,0}}\n{{cmp.eq 2,8,0}}\n{{(p2) st.lsd 0,0,0; (p{guard}) ld.lsd 9,0,0; movi 12,0,9}}\n{{nop.n 0,0,16}}\n{{halt 0,0,0}}"
        );
        let (image, cert) = graph(&source, 1, false, 3);
        let report = analyze_v1(&image, &p, &Default::default()).unwrap();
        assert_eq!(
            report.dynamic_checks.contains(&DynamicCheck {
                context: ID,
                pc: 3,
                kind: DynamicCheckKind::BundleMemoryOverlap,
            }),
            !complement
        );
        assert_eq!(
            cert.facts.values().any(|s| {
                s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
                    u.origin_pc == 3
                        && u.cause == crate::v1::diagnostic::Cause::Data
                        && u.bank.r(12).range.singleton() == Some(0)
                })
            }),
            !complement
        );
        assert!(cert.facts.values().any(|s| {
            let c = &s.contexts[&ID];
            matches!(c.execution, Execution::Halted) && c.bank.r(12).range.singleton() == Some(9)
        }));
    }
}

#[test]
fn special_waits_and_discards_emit_exact_generation_requirements() {
    let p = MachineProfile::reference();
    for (source, expected) in [
        (
            "{ldg.async 0,0,0}\n{fence 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
            vec![0, 1, 2],
        ),
        (
            "{movi 2,0,8}\n{dma.get 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
            vec![1, 3],
        ),
        ("{fence 0,0,0}\n{halt 0,0,0}", vec![]),
    ] {
        let image = fixture::state_model_image(source, 1, false, 3);
        let report = analyze_v1(&image, &p, &Default::default()).unwrap();
        assert_eq!(
            report
                .dynamic_checks
                .iter()
                .filter(|d| d.kind == DynamicCheckKind::TagGeneration)
                .map(|d| d.pc)
                .collect::<Vec<_>>(),
            expected
        );
    }
    let source = handler(
        "{stg 0,0,0}\n{ldg.wait 8,0,0}",
        "{tag.cancel 0,0,0}\n{halt 0,0,0}",
    );
    let image = fixture::state_model_image(&source, 0, true, 3);
    // The symbolic fixture authors resume claims in the non-authoritative
    // state-model path; this test measures the checked handler edge itself.
    let report = analyze_state_model(
        &AnalysisInputs::new(&image, &p).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert!(report.checked.dynamic_checks.contains(&DynamicCheck {
        context: ID,
        pc: 7,
        kind: DynamicCheckKind::TagGeneration,
    }));
}

#[test]
fn issue_requirements_are_attached_to_the_active_boundary_not_the_previous_bundle() {
    use crate::v1::Opcode;
    use DynamicCheckKind::*;
    let p = MachineProfile::reference();
    for (kind, at, source, excluded) in [
        (
            OperandPoison,
            Opcode::LdLsd,
            "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
            Some("{(p1) ld.lsd 8,0,0}\n{halt 0,0,0}"),
        ),
        (
            ParsingValidity,
            Opcode::VarintE,
            "{movi 1,0,0 [0,4194304]}\n{varint.e 8,1,0}\n{halt 0,0,0}",
            Some("{varint.e 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}"),
        ),
        (
            LocalBoundsAlignment,
            Opcode::LdLsd,
            "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
            Some("{(p1) ld.lsd 8,0,0}\n{halt 0,0,0}"),
        ),
        (
            GlobalBoundsAlignment,
            Opcode::LdgAsync,
            "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
            Some("{br @end}\n{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\nend:\n{halt 0,0,0}"),
        ),
        (
            ReturnMembership,
            Opcode::BrRet,
            "{br.call @callee}\n{halt 0,0,0}\ncallee:\n{br.ret 0,0,0}",
            None,
        ),
        (
            PreparedTargetMembership,
            Opcode::BrReg,
            "{bprep 1,@end}\n{nop.n 0,0,4}\n{br.reg 1,0,0}\nend:\n{halt 0,0,0}",
            Some("{bprep 1,@end}\n{nop.n 0,0,4}\n{(p1) br.reg 1,0,0}\nend:\n{halt 0,0,0}"),
        ),
        (
            ActIdentityAddressWidth,
            Opcode::ChkA,
            "{ld.a 8,0,0}\n{nop.n 0,0,2}\n{chk.a 8,@end}\nend:\n{halt 0,0,0}",
            Some("{ld.a 8,0,0}\n{nop.n 0,0,2}\n{(p1) chk.a 8,@end}\nend:\n{halt 0,0,0}"),
        ),
        (
            ParsingValidity,
            Opcode::VarintD,
            "{movi 1,0,63 [0xfffffff,0xfffffff]}\n{varint.d 8,1,1}\n{halt 0,0,0}",
            Some("{varint.d 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}"),
        ),
        (
            SupervisorAccess,
            Opcode::MovSr,
            "{mov.rs 23,0,0}\n{mov.sr 8,18,0}\n{halt 0,0,0}",
            Some("{mov.sr 8,18,0}\n{halt 0,0,0}"),
        ),
        (
            IssueValueConstraints,
            Opcode::MovRs,
            "{movi 1,0,0 [1]}\n{mov.rs 4,1,0}\n{halt 0,0,0}",
            Some("{mov.rs 4,0,0}\n{halt 0,0,0}"),
        ),
    ] {
        let has_check = |source: &str| {
            let image = fixture::state_model_image(source, 0, false, 5);
            let input = AnalysisInputs::new(&image, &p).unwrap();
            let pc = *input
                .program()
                .bundles()
                .iter()
                .find(|(_, b)| b.instructions.iter().any(|i| i.opcode == at))
                .unwrap()
                .0;
            analyze_v1(&image, &p, &Default::default())
                .unwrap()
                .dynamic_checks
                .contains(&DynamicCheck {
                    context: ID,
                    pc,
                    kind: kind.clone(),
                })
        };
        assert!(has_check(source), "missing {kind:?}: {source}");
        if let Some(source) = excluded {
            assert!(!has_check(source), "invented {kind:?}: {source}");
        }
    }
}

#[test]
fn invalid_native_return_cancels_before_transfer_and_preserves_b0() {
    let p = MachineProfile::reference();
    for corrupt in [false, true] {
        let overwrite = if corrupt { "{bset 0,0,0}\n" } else { "" };
        let source =
            format!("{{br.call @callee}}\n{{halt 0,0,0}}\ncallee:\n{overwrite}{{br.ret 0,0,0}}");
        let (image, cert) = graph(&source, 0, false, 5);
        let report = analyze_v1(&image, &p, &Default::default()).unwrap();
        assert!(report.dynamic_checks.contains(&DynamicCheck {
            context: ID,
            pc: if corrupt { 3 } else { 2 },
            kind: DynamicCheckKind::ReturnMembership,
        }));
        assert_eq!(
            cert.facts
                .values()
                .any(|s| matches!(s.contexts[&ID].execution, Execution::Halted)),
            !corrupt
        );
        if corrupt {
            assert!(
                cert.facts
                    .values()
                    .any(|s| s.contexts[&ID].suspended.as_ref().is_some_and(|u| {
                        u.origin_pc == 3
                            && u.cause == crate::v1::diagnostic::Cause::Fetch
                            && u.bank.registers.branch[0].range.singleton() == Some(0)
                    }))
            );
        }
    }
}

#[test]
fn indirect_entry_checks_quietness_before_wait_or_trap_dispatch() {
    let p = MachineProfile::reference();
    for tail in ["{dma.wait 0,0,0}\n{halt 0,0,0}", "{trap 0,0,0}"] {
        let source = format!(
            "{{bprep 1,@target}}\n{{movi 2,0,8}}\n{{dma.get 1,0,2 [0]}}\n{{br.reg 1,0,0}}\ntarget:\n{tail}"
        );
        let image = fixture::state_model_image(&source, 0, false, 5);
        let Err(err) = analyze_v1(&image, &p, &Default::default()) else {
            panic!("nonquiet indirect entry accepted");
        };
        assert_eq!(err.obligation, "quiet entry");
    }
}
#[test]
fn cross_core_timed_waits_cover_independent_external_response_orders() {
    let p = MachineProfile::reference();
    let other = ContextId { core: 1, thread: 0 };
    let source = "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}\nsecond:\n{ldg.async 1,0,0}\n{ldg.wait 9,1,0}\n{halt 0,0,0}";
    let mut schedules = 0;
    for mode in [1, 3] {
        let image = two_actor_image(source, mode, 2, &p, other);
        let cert = image_graph(&image);
        // Independent timelines start at each wait, not at allocation.
        // Response 0 is already ready; response 2 meets the original deadline.
        let choices: Vec<_> = (0..4)
            .flat_map(|at| [false, true].into_iter().map(move |error| (at, error)))
            .collect();
        use boundary_oracle::{Latch, Observation, Response};
        let matches_observation = |s: &AnalysisState, id, halt_pc, o: Observation| {
            let c = &s.contexts[&id];
            if o.consumed {
                return c.pc == halt_pc
                    && c.wait.is_none()
                    && c.suspended.is_none()
                    && c.bank.resources.tags.iter().all(Option::is_none);
            }
            let Some(w) = c.waiting() else {
                return false;
            };
            let outcome = match o.latched {
                Latch::Pending => Outcome::Pending,
                Latch::Success => Outcome::Success,
                Latch::Error => Outcome::External,
                Latch::Deadline => Outcome::Deadline,
            };
            w.outcome == outcome
                && w.original_budget == Some(2)
                && w.deadline.is_some_and(|t| t.contains(o.remaining))
                && c.suspended.is_some() == o.suspended
                && s.request(id, w.request.unwrap())
                    .is_some_and(|r| match o.response {
                        Response::Pending => r.status.may_pending(),
                        Response::Success => r.status.may_success(),
                        Response::Error => r.status.may_error(),
                    })
        };
        let wait_issue = if mode == 1 { 2 } else { 8 };
        for &a in &choices {
            for &b in &choices {
                let left = boundary_oracle::wait(2, a.0, a.1, None);
                let right = boundary_oracle::wait(2, b.0, b.1, None);
                assert_eq!((left.len(), right.len()), (2, 2));
                for (x, y) in left.into_iter().zip(right) {
                    assert!(
                        cert.facts.values().any(|s| s.stage == Stage::Issue(0)
                            && s.phase as u64 == (wait_issue + x.cycle) % 4
                            && matches_observation(s, ID, 2, x)
                            && matches_observation(s, other, 5, y)),
                        "missing joint boundary: mode={mode}, core0={a:?} {x:?}, core1={b:?} {y:?}"
                    );
                }
                schedules += 1;
            }
        }
    }
    println!("V1_JOINT_WAIT_ORACLE schedules={schedules} schedulers=2");
}

#[test]
fn wait_result_uses_its_dedicated_port_during_full_scalar_writeback() {
    use crate::v1::metadata::{Json, parse_json};
    let mut json = parse_json(MachineProfile::reference().bytes()).unwrap();
    let Json::Object(ref mut fields) = json else {
        unreachable!()
    };
    let Json::Object(ports) = fields.get_mut("writeback_ports").unwrap() else {
        unreachable!()
    };
    ports.insert("scalar".into(), Json::Number(1));
    let p = MachineProfile::parse(&json.canonical()).unwrap();
    let other = ContextId { core: 0, thread: 1 };
    // t0 async at c4, wait at c8, result at c9. t1's c5 mulhu
    // also writes at c9, exhausting the sole ordinary scalar port.
    let source = "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}\nsecond:\n{movi 9,0,1}\n{mulhu 10,9,9}\n{halt 0,0,0}";
    let image = two_actor_image(source, 3, 1, &p, other);
    let inputs = AnalysisInputs::new(&image, &p).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let cert = infer(&inputs, &mut budget, &mut names).unwrap();
    let checked = check(&cert, &inputs, &mut budget, &mut names).unwrap();
    assert!(checked.joint().any(|s| {
        let a = &s.contexts[&ID];
        let b = &s.contexts[&other];
        s.stage == Stage::Issue(0)
            && s.phase == 1
            && a.pc == 2
            && a.wait.is_none()
            && a.bank.resources.tags[0].is_none()
            && a.suspended.is_none()
            && b.bank.registers.ports[0][0] == 1
    }));
    let bad = source.replace("{mulhu 10,9,9}", "{mulhu 10,9,9; mulhu 11,9,9}");
    let image = two_actor_image(&bad, 3, 1, &p, other);
    assert!(
        analyze_v1(&image, &p, &Default::default())
            .unwrap_err()
            .obligation
            .contains("writeback")
    );
}

#[test]
fn commit_dma_and_ordinary_memory_use_separate_services_at_fixed_boundaries() {
    let p = MachineProfile::reference();
    let other = ContextId { core: 0, thread: 1 };
    // t0 commit at c12, publishes at c28. t1 has a DMA allocation from
    // c9, a disjoint ordinary load at c13, and its timed wait publishes at c28.
    let source = "{movi 1,0,0 [512]}\n{st.s 0,1,0}\n{scommit 0,0,0}\n{nop.n 0,0,12}\n{ld.lsd 8,1,0}\n{nop.n 0,0,4}\n{halt 0,0,0}\nsecond:\n{movi 1,0,0 [1024]}\n{movi 2,0,8}\n{dma.get 1,0,2 [0]}\n{ld.lsd 9,1,0 [0,8]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let image = two_actor_image(source, 3, 11, &p, other);
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let cert = image_graph(&image);
    assert!(
        cert.facts.values().any(|s| {
            let c = &s.contexts[&other];
            s.phase == 1
                && kernel::issuing_context(s, &input) == Some(other)
                && input.program().bundles()[&c.pc].instructions[0].opcode
                    == crate::v1::Opcode::LdLsd
                && s.cores[0].commit_used[0]
                && c.bank.resources.dma[0].is_some()
        }),
        "no disjoint ordinary M issue with a live DMA request during commit"
    );
    assert!(
        cert.facts.values().any(|s| {
            let a = &s.contexts[&ID];
            let b = &s.contexts[&other];
            s.phase == 0
                && kernel::issuing_context(s, &input) == Some(ID)
                && input.program().bundles()[&a.pc].instructions[0].opcode
                    == crate::v1::Opcode::LdLsd
                && s.cores[0].commit_used[0]
                && a.bank.resources.commit_remaining == 0
                && s.cores[0].dma_available.is_some_and(|bytes| bytes < 32)
                && b.suspended.is_none()
                && b.wait.is_none()
                && b.bank.resources.dma[0].is_none()
        }),
        "DMA publication and completed commit did not reach the same issue boundary"
    );
    let bad = two_actor_image(
        &source.replace("{nop.n 0,0,12}", "{nop.n 0,0,8}"),
        3,
        11,
        &p,
        other,
    );
    assert!(
        analyze_v1(&bad, &p, &Default::default())
            .unwrap_err()
            .obligation
            .contains("commit")
    );
}
