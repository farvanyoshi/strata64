//! These fixtures deliberately cross the unchecked/checked boundary. Mutations
//! never use normalization, joins or widening to repair the proposed certificate.
use super::super::tests::fixture;
use super::super::{
    domain::WordRange,
    request::{RequestId, RequestStatus},
    time::Countdown,
};
use super::include::included;
use super::*;
use crate::v1::{assembly, image::InspectedImage, profile::MachineProfile};
const ID: ContextId = ContextId { core: 0, thread: 0 };
fn inspect(source: &str) -> InspectedImage {
    let p = MachineProfile::reference();
    let words = assembly::assemble(source, Default::default()).unwrap();
    InspectedImage::parse(&fixture::analysis_image(&words, b"[]", None, &p), &p).unwrap()
}
fn inferred(image: &InspectedImage) -> Certificate {
    super::super::analysis::infer(
        &AnalysisInputs::new(image, &MachineProfile::reference()).unwrap(),
        &mut Budget::new(&Default::default()).unwrap(),
        &mut Names::default(),
    )
    .unwrap()
}
fn run<'a>(c: &'a Certificate, image: &InspectedImage) -> Result<CheckedInvariants<'a>> {
    check(
        c,
        &AnalysisInputs::new(image, &MachineProfile::reference()).unwrap(),
        &mut Budget::new(&Default::default()).unwrap(),
        &mut Names::default(),
    )
}
fn reindex(c: &mut Certificate) {
    c.facts = std::mem::take(&mut c.facts)
        .into_values()
        .map(|s| (s.key(), s))
        .collect();
}
fn bank(s: &mut AnalysisState) -> &mut BankFacts {
    s.contexts.get_mut(&ID).unwrap().user_bank_mut()
}
#[test]
fn hand_constructed_certificate_checks_without_worklist_inference() {
    let image = inspect("{halt 0,0,0}");
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    // Literal five-state trace: startup idle, time boundary, then quiet halt.
    // The undeployed second core's effect-free issue stage is folded.
    let root = AnalysisState::bootstrap(&input).unwrap();
    let mut idle = root.clone();
    idle.stage = Stage::Advance;
    let mut boundary = idle.clone();
    boundary.phase = 1;
    boundary.stage = Stage::Fixed;
    let mut ready = boundary.clone();
    ready.stage = Stage::Issue(0);
    ready.contexts.get_mut(&ID).unwrap().execution = Execution::Running;
    let mut halted = ready.clone();
    halted.stage = Stage::Advance;
    halted.contexts.get_mut(&ID).unwrap().execution = Execution::Halted;
    halted.cores[0].owner = None;
    halted.cores[0].cursor = 1;
    let states = [root, idle, boundary, ready, halted];
    let c = Certificate {
        facts: states.into_iter().map(|s| (s.key(), s)).collect(),
    };
    let checked = run(&c, &image).unwrap();
    assert_eq!(checked.edges(), 4);
    assert!(checked.entries().iter().any(|e| e.execution() == "halted"));
    // Forgetting ordinary register information is a valid conservative invariant.
    let mut weaker = c.clone();
    for s in weaker.facts.values_mut() {
        bank(s).registers.scalar[8].range = WordRange::TOP;
    }
    run(&weaker, &image).unwrap();
}
#[test]
fn return_provenance_is_checked_against_decoded_predecessors_and_fetch_state() {
    let source =
        "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{eret 0,0,0}";
    let image = fixture::state_model_image(source, 0, true, 5);
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let c = inferred(&image);
    run(&c, &image).unwrap();
    let fact = c
        .facts
        .values()
        .find(|s| {
            kernel::issuing_context(s, &inputs).is_some_and(|id| {
                inputs.program().bundles()[&s.contexts[&id].pc].instructions[0].opcode
                    == crate::v1::Opcode::Eret
            })
        })
        .unwrap();
    let edge = kernel::successors(fact, &inputs, &mut Names::default(), 32 * 1024 * 1024)
        .unwrap()
        .into_iter()
        .find(|e| e.resume.is_some())
        .unwrap();
    check_resume_edge(fact, &edge, &inputs).unwrap();
    for mutation in 0..5 {
        let mut forged = edge.clone();
        match mutation {
            0 => forged.resume = None,
            1 => forged.resume.as_mut().unwrap().epc += 1,
            2 => forged.resume.as_mut().unwrap().handler_entry += 1,
            3 => forged.resume.as_mut().unwrap().alternate = true,
            _ => {
                forged
                    .state
                    .contexts
                    .get_mut(&ID)
                    .unwrap()
                    .suspended
                    .as_mut()
                    .unwrap()
                    .origin_pc = 0
            }
        }
        assert!(
            check_resume_edge(fact, &forged, &inputs).is_err(),
            "return mutation {mutation}"
        );
    }
    println!("V1_RESUME_EDGES mutations=5");
}
#[test]
fn host_return_edges_preserve_the_entire_stopped_joint_state() {
    let image = inspect(
        "{ldg.async 0,0,0}\n{movi 1,0,3}\n{ld.lsd 8,1,0}\n{nop.n 0,0,3}\n{ldg.wait 9,0,0}\n{halt 0,0,0}",
    );
    let p = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &p).unwrap();
    let c = inferred(&image);
    let checked = run(&c, &image).unwrap();
    let fact = checked
        .host_resumes()
        .iter()
        .map(|e| e.source)
        .find(|s| {
            s.contexts[&ID]
                .suspended
                .as_ref()
                .is_some_and(|u| u.bank.resources.tags[0].is_some())
        })
        .unwrap();
    let edge = kernel::successors(fact, &inputs, &mut Names::default(), 32 * 1024 * 1024)
        .unwrap()
        .into_iter()
        .find(|e| e.host_resume.is_some())
        .unwrap();
    check_host_edge(
        fact,
        &edge,
        &inputs,
        &mut Budget::new(&Default::default()).unwrap(),
    )
    .unwrap();
    for mutation in 0..10 {
        let mut bad = edge.clone();
        match mutation {
            0 => bad.host_resume = None,
            1 => bad.host_resume.as_mut().unwrap().epc += 1,
            2 => bad.host_resume.as_mut().unwrap().context.thread = 1,
            3 => bad.state.phase = (bad.state.phase + 1) % 4,
            4 => bad.state.stage = Stage::Advance,
            5 => {
                bad.state.contexts.get_mut(&ID).unwrap().execution =
                    Execution::ResumeFetch(Countdown::exact(0))
            }
            6 => {
                bad.state
                    .contexts
                    .get_mut(&ID)
                    .unwrap()
                    .suspended
                    .as_mut()
                    .unwrap()
                    .bank
                    .resources
                    .tags[0] = None
            }
            7 => {
                bad.state
                    .contexts
                    .get_mut(&ID)
                    .unwrap()
                    .suspended
                    .as_mut()
                    .unwrap()
                    .execution = Execution::Delay(Countdown::exact(4))
            }
            8 => bad.state.contexts.get_mut(&ID).unwrap().special.retry = false,
            _ => {
                bad.state
                    .contexts
                    .get_mut(&ID)
                    .unwrap()
                    .suspended
                    .as_mut()
                    .unwrap()
                    .bank
                    .registers
                    .rrb = 1
            }
        }
        let r = std::panic::catch_unwind(|| {
            check_host_edge(
                fact,
                &bad,
                &inputs,
                &mut Budget::new(&Default::default()).unwrap(),
            )
        });
        assert!(r.is_ok(), "host mutation {mutation} panicked");
        assert!(r.unwrap().is_err(), "accepted host mutation {mutation}");
    }
    for cause in [
        crate::v1::diagnostic::Cause::External,
        crate::v1::diagnostic::Cause::Deadline,
        crate::v1::diagnostic::Cause::DoubleFault,
    ] {
        let mut bad = fact.clone();
        bad.contexts
            .get_mut(&ID)
            .unwrap()
            .suspended
            .as_mut()
            .unwrap()
            .cause = cause;
        assert!(
            check_host_edge(
                &bad,
                &edge,
                &inputs,
                &mut Budget::new(&Default::default()).unwrap()
            )
            .is_err()
        );
    }
    println!("V1_HOST_EDGES mutations=13");
}
#[test]
fn malformed_shapes_return_diagnostics_without_panics() {
    type Mutation = fn(&mut AnalysisState);
    let cases: [(&str, Mutation); 18] = [
        ("missing context", |s| {
            s.contexts.clear();
        }),
        ("missing core", |s| {
            s.cores.clear();
        }),
        ("missing mailbox", |s| {
            s.mailboxes.clear();
        }),
        ("invalid phase", |s| s.phase = 4),
        ("invalid stage", |s| s.stage = Stage::Publish(99)),
        ("changed r0", |s| {
            bank(s).registers.scalar[0] = Value::constant(1)
        }),
        ("changed p0", |s| bank(s).registers.predicates[0].truth = 1),
        ("invalid mapping", |s| bank(s).registers.rrb = 64),
        ("empty predicate", |s| {
            bank(s).registers.predicates[3].truth = 0
        }),
        ("empty timer", |s| {
            s.contexts.get_mut(&ID).unwrap().execution = Execution::Delay(Countdown {
                lo: 1,
                hi: 2,
                residues: 0,
            })
        }),
        ("invalid destination", |s| {
            bank(s)
                .registers
                .ready
                .insert(crate::v1::Register::new(crate::v1::Bank::Scalar, 64), 1);
        }),
        ("zero affine", |s| {
            bank(s).registers.scalar[8].affine = Some(Affine {
                scale: 1,
                symbol: 0,
                offset: 0,
            })
        }),
        ("overflowing affine", |s| {
            bank(s).registers.scalar[8].affine = Some(Affine {
                scale: 1,
                symbol: 1,
                offset: i128::MAX,
            })
        }),
        ("invalid scheduler", |s| s.cores[0].owner = Some(3)),
        ("invalid service", |s| {
            s.cores[0].dma_available = Some(u32::MAX)
        }),
        ("invalid ownership", |s| {
            s.ownership.clear();
        }),
        ("orphan receipt", |s| {
            s.ownership_receipts.insert(RequestId(88));
        }),
        ("forged handler", |s| bank(s).handler = true),
    ];
    let image = inspect("{halt 0,0,0}");
    let cert = inferred(&image);
    for (name, mutate) in cases {
        let mut bad = cert.clone();
        mutate(bad.facts.values_mut().next().unwrap());
        let result = std::panic::catch_unwind(|| run(&bad, &image));
        assert!(result.is_ok(), "panic on {name}");
        let err = result
            .unwrap()
            .err()
            .unwrap_or_else(|| panic!("accepted {name}"));
        assert!(!err.remedy.is_empty());
    }
}

#[test]
fn whole_payload_structure_is_checked_before_any_proposed_key_is_used() {
    let image = inspect("{halt 0,0,0}");
    let mut certificate = inferred(&image);
    let keys: Vec<_> = certificate.facts.keys().cloned().collect();
    let first = certificate.facts.get_mut(&keys[0]).unwrap();
    first.phase = (first.phase + 1) % 4; // Valid payload, mismatching proposed key.
    certificate
        .facts
        .get_mut(keys.last().unwrap())
        .unwrap()
        .cores
        .clear();
    let error = run(&certificate, &image).err().unwrap();
    assert_eq!(error.obligation, "certificate structure");
    assert!(error.detail.contains("context/core membership"), "{error}");
}
#[test]
fn field_mutations_cannot_strengthen_reachable_invariants() {
    type Mutation = fn(&mut BankFacts);
    let image = inspect(
        "{movi 1,0,16}\n{movi 2,0,16}\n{dma.put 1,0,2 [0]}\n{nop.n 0,0,4}\n{dma.wait 0,0,0}\n{halt 0,0,0}",
    );
    let c = inferred(&image);
    run(&c, &image).unwrap();
    let key = c
        .facts
        .iter()
        .find(|(_, s)| {
            s.contexts[&ID].user_bank().resources.dma[0]
                .as_ref()
                .is_some_and(|r| r.status.may_pending() && r.status.may_error())
        })
        .unwrap()
        .0
        .clone();
    let cases: [(&str, Mutation); 8] = [
        ("erase errors", |b| {
            b.resources.dma[0].as_mut().unwrap().status = RequestStatus::SUCCESS
        }),
        ("erase lease", |b| {
            b.resources.dma[0].as_mut().unwrap().leases.clear()
        }),
        ("erase irreversible progress", |b| {
            b.resources.dma[0].as_mut().unwrap().progress.irreversible = false
        }),
        ("forge progress", |b| {
            b.resources.dma[0].as_mut().unwrap().progress.confirmed = WordRange::constant(999)
        }),
        ("range narrowing", |b| {
            b.registers.scalar[2].range = WordRange::constant(1)
        }),
        ("forge validation", |b| {
            b.resources.act.push(Act {
                origin: None,
                destination: 8,
                valid: true,
                footprint: Footprint {
                    space: Space::Local(0),
                    starts: WordRange::constant(0),
                    bytes: 8,
                    write: false,
                    affine: None,
                },
            })
        }),
        ("forge predicate exclusion", |b| {
            b.registers.exclusive.insert((1, 2));
        }),
        ("forge cache", |b| {
            b.resources.cache = Some(Cache {
                base: 0,
                line: 0,
                sets: 0,
                ways: 0,
                resident: BTreeSet::new(),
                absent: Default::default(),
                fresh: Default::default(),
                remote: Default::default(),
                occupied: BTreeMap::new(),
                pinned: BTreeSet::new(),
                dirty: BTreeSet::new(),
                busy: BTreeMap::new(),
            })
        }),
    ];
    for (name, mutate) in cases {
        let mut bad = c.clone();
        mutate(bank(bad.facts.get_mut(&key).unwrap()));
        reindex(&mut bad);
        assert!(run(&bad, &image).is_err(), "accepted {name}");
    }
}
#[test]
fn nominal_and_affine_aliases_are_checked_without_normalization() {
    let image = inspect("{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}");
    let c = inferred(&image);
    let mut renamed = c.clone();
    let mut names = Names::default();
    for _ in 0..500 {
        names.fresh().unwrap();
    }
    for s in renamed.facts.values_mut() {
        s.rebase(&mut names).unwrap();
    }
    // Indexing is alpha-insensitive; no canonicalization is used here.
    reindex(&mut renamed);
    run(&renamed, &image).unwrap();
    let mut bad = c.clone();
    let s = bad
        .facts
        .values_mut()
        .find(|s| s.contexts[&ID].waiting().is_some())
        .unwrap();
    s.contexts
        .get_mut(&ID)
        .unwrap()
        .waiting_mut()
        .unwrap()
        .request = Some(RequestId(9999));
    reindex(&mut bad);
    assert!(run(&bad, &image).is_err());
    let mut a =
        bootstrap::derive(&AnalysisInputs::new(&image, &MachineProfile::reference()).unwrap());
    let mut b = a.clone();
    for (idx, off) in [(8, 0), (9, 8)] {
        bank(&mut a).registers.scalar[idx] = Value {
            affine: Some(Affine {
                scale: 1,
                symbol: 7,
                offset: off,
            }),
            ..Value::unknown()
        };
        bank(&mut b).registers.scalar[idx] = Value {
            affine: Some(Affine {
                scale: 1,
                symbol: 999,
                offset: off + 100,
            }),
            ..Value::unknown()
        };
    }
    included(&a, &b, &mut Budget::new(&Default::default()).unwrap()).unwrap();
    bank(&mut b).registers.scalar[9]
        .affine
        .as_mut()
        .unwrap()
        .offset = 109;
    assert!(included(&a, &b, &mut Budget::new(&Default::default()).unwrap()).is_err());
    // A maximal label is safe; fresh allocation uses unused names, not max+1.
    bank(&mut a).registers.scalar[8]
        .affine
        .as_mut()
        .unwrap()
        .symbol = u32::MAX;
    assert!(bank(&mut a).fresh().is_ok());
}
#[test]
fn disconnected_cycles_and_circular_invariants_cannot_initialize_themselves() {
    let image = inspect("{halt 0,0,0}\nloop:\n{br @loop}");
    let mut c = inferred(&image);
    let p = MachineProfile::reference();
    let mut island = AnalysisState::bootstrap(&AnalysisInputs::new(&image, &p).unwrap()).unwrap();
    island.contexts.get_mut(&ID).unwrap().pc = 1;
    island.contexts.get_mut(&ID).unwrap().execution = Execution::Running;
    island.contexts.get_mut(&ID).unwrap().entry = EntryKind::ControlFlow;
    c.facts.insert(island.key(), island);
    assert!(run(&c, &image).is_err());
    let image = inspect("loop:\n{addi 8,8,1}\n{br @loop}");
    let mut c = inferred(&image);
    for s in c.facts.values_mut() {
        bank(s).registers.scalar[8].range = WordRange::new(1, 100, 1).unwrap();
    }
    assert!(run(&c, &image).is_err());
}
#[test]
fn reduced_oracle_exhaustively_challenges_range_inclusion_and_wrapping() {
    let mut ranges = vec![];
    for lo in 0..16 {
        for hi in lo..16 {
            for stride in 1..=4 {
                ranges.push(WordRange::new(lo, hi, stride).unwrap());
            }
        }
    }
    for a in &ranges {
        for b in &ranges {
            let concrete = (0..16).all(|n| !a.contains(n) || b.contains(n));
            assert_eq!(include::range(*a, *b), concrete, "{a:?} -> {b:?}");
        }
    }
    for a in &ranges {
        for b in &ranges {
            for x in 0..16 {
                if !a.contains(x) {
                    continue;
                }
                for y in 0..16 {
                    if b.contains(y) {
                        assert!(a.wrapping_add(*b).contains(x.wrapping_add(y)));
                        assert!(a.wrapping_sub(*b).contains(x.wrapping_sub(y)));
                    }
                }
            }
        }
    }
    eprintln!(
        "V1_CHECKER_ORACLE ranges={} inclusion_pairs={}",
        ranges.len(),
        ranges.len() * ranges.len()
    );
}
#[test]
fn checker_charges_its_own_validation_and_memory_work() {
    let image = inspect("{halt 0,0,0}");
    let c = inferred(&image);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    for options in [
        super::super::VerificationOptions {
            max_expansions: 1,
            ..Default::default()
        },
        super::super::VerificationOptions {
            max_retained_bytes: 1,
            ..Default::default()
        },
        super::super::VerificationOptions {
            max_transition_bytes: 1,
            ..Default::default()
        },
    ] {
        assert!(
            check(
                &c,
                &input,
                &mut Budget::new(&options).unwrap(),
                &mut Names::default()
            )
            .is_err()
        );
    }
}
#[test]
fn poison_dependencies_preparations_and_pending_writes_cannot_be_erased() {
    type Change = fn(&mut BankFacts);
    type Fixture = (&'static str, &'static str, fn(&BankFacts) -> bool, Change);
    let fixtures: [Fixture; 5] = [
        (
            "poison",
            "{movi 1,0,1}\n{ld.s 8,1,0}\n{nop.n 0,0,3}\n{movi 8,0,0}\n{halt 0,0,0}",
            |b| b.registers.scalar[8].poison,
            |b| b.registers.scalar[8].poison = false,
        ),
        (
            "dependencies",
            "{ld.s 8,0,0}\n{nop.n 0,0,3}\n{movi 8,0,0}\n{halt 0,0,0}",
            |b| !b.registers.scalar[8].dependencies.is_empty(),
            |b| b.registers.scalar[8].dependencies.clear(),
        ),
        (
            "pending write",
            "{mul 8,0,0}\n{nop.n 0,0,3}\n{halt 0,0,0}",
            |b| !b.registers.ready.is_empty(),
            |b| b.registers.ready.clear(),
        ),
        (
            "writeback service",
            "{mul 8,0,0}\n{nop.n 0,0,3}\n{halt 0,0,0}",
            |b| !b.registers.ready.is_empty(),
            |b| b.registers.ports = [[0; 17]; 7],
        ),
        (
            "preparation age",
            "{bprep 1,@target}\n{nop.n 0,0,4}\n{br.reg 1,0,0}\ntarget:\n{halt 0,0,0}",
            |b| {
                b.registers.preparations[1]
                    .as_ref()
                    .is_some_and(|p| p.age == 0)
            },
            |b| b.registers.preparations[1].as_mut().unwrap().age = 4,
        ),
    ];
    for (name, source, select, change) in fixtures {
        let image = inspect(source);
        let mut c = inferred(&image);
        let state = c
            .facts
            .values_mut()
            .find(|s| select(s.contexts[&ID].user_bank()))
            .unwrap();
        change(bank(state));
        reindex(&mut c);
        assert!(run(&c, &image).is_err(), "accepted erased {name}");
    }
}
#[test]
fn duplicate_generations_and_orders_are_not_repaired_by_normalization() {
    let image = inspect(
        "{ldg.async 0,0,0}\n{ldg.async 1,0,0}\n{ldg.wait 8,0,0}\n{ldg.wait 9,1,0}\n{halt 0,0,0}",
    );
    let c = inferred(&image);
    for identity in [true, false] {
        let mut bad = c.clone();
        let s = bad
            .facts
            .values_mut()
            .find(|s| s.contexts[&ID].bank.resources.tags[1].is_some())
            .unwrap();
        let x = &mut bank(s).resources;
        if identity {
            x.tags[1].as_mut().unwrap().identity = x.tags[0].as_ref().unwrap().identity;
        } else {
            x.tags[1].as_mut().unwrap().order = x.tags[0].as_ref().unwrap().order;
        }
        reindex(&mut bad);
        assert!(run(&bad, &image).is_err());
    }
}
#[test]
fn original_waits_and_suspensions_are_checked_on_every_predecessor() {
    let p = MachineProfile::reference();
    let image = fixture::state_model_image(
        "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
        1,
        false,
        5,
    );
    let c = inferred(&image);
    for change in 0..3 {
        let mut bad = c.clone();
        let s = bad
            .facts
            .values_mut()
            .find(|s| {
                s.contexts[&ID].waiting().is_some_and(|w| {
                    w.outcome == Outcome::Pending && w.deadline == Some(Countdown::exact(5))
                })
            })
            .unwrap();
        let w = s.contexts.get_mut(&ID).unwrap().waiting_mut().unwrap();
        match change {
            0 => w.original_budget = Some(100),
            1 => w.deadline = Some(Countdown::exact(1)),
            _ => w.outcome = Outcome::Success,
        };
        reindex(&mut bad);
        assert!(run(&bad, &image).is_err());
    }
    let image = fixture::state_model_image(
        "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{eret 0,0,0}",
        0,
        true,
        5,
    );
    let c = inferred(&image);
    for change in 0..3 {
        let mut bad = c.clone();
        let s = bad
            .facts
            .values_mut()
            .find(|s| s.contexts[&ID].suspended.is_some())
            .unwrap();
        let u = s.contexts.get_mut(&ID).unwrap().suspended.as_mut().unwrap();
        match change {
            0 => u.execution = Execution::Delay(Countdown::exact(7)),
            1 => u.bank.registers.rrb = 1,
            _ => u.retryable = false,
        };
        reindex(&mut bad);
        assert!(
            check(
                &bad,
                &AnalysisInputs::new(&image, &p).unwrap(),
                &mut Budget::new(&Default::default()).unwrap(),
                &mut Names::default()
            )
            .is_err()
        );
    }
}
#[test]
fn commit_calendars_epoch_membership_and_ownership_are_inductive_obligations() {
    let image = inspect("{st.s 0,0,0}\n{scommit 0,0,0}\n{nop.n 0,0,15}\n{halt 0,0,0}");
    let c = inferred(&image);
    for change in 0..3 {
        let mut bad = c.clone();
        let s = bad
            .facts
            .values_mut()
            .find(|s| s.contexts[&ID].bank.resources.commit_remaining != 0)
            .unwrap();
        match change {
            0 => bank(s).resources.commit.clear(),
            1 => bank(s).resources.commit_remaining = 0,
            _ => s.cores[0].commit_used = [false; 4],
        };
        reindex(&mut bad);
        if change == 2 {
            // Select a boundary where commit service is genuinely reserved.
            let Some((key, _)) = c.facts.iter().find(|(_, s)| s.cores[0].commit_used[0]) else {
                panic!("missing service");
            };
            bad = c.clone();
            bad.facts.get_mut(key).unwrap().cores[0].commit_used = [false; 4];
            reindex(&mut bad);
        }
        assert!(run(&bad, &image).is_err());
    }
    let p = MachineProfile::reference();
    let mut a = bootstrap::derive(&AnalysisInputs::new(&image, &p).unwrap());
    let mut b = a.clone();
    a.ownership[0].state = Ownership::Unknown;
    assert!(included(&a, &b, &mut Budget::new(&Default::default()).unwrap()).is_err());
    b.identity = AnalysisInputs::new(&inspect("{movi 8,0,1}\n{halt 0,0,0}"), &p)
        .unwrap()
        .identity();
    assert!(included(&a, &b, &mut Budget::new(&Default::default()).unwrap()).is_err());
}
#[test]
fn cache_residency_pins_dirty_state_and_reservations_are_checked_independently() {
    let p = MachineProfile::reference();
    let deployment=crate::v1::metadata::parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":4096,"bytes":64,"core":0,"kind":"cache","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap().canonical();
    let source = "{movi 1,0,0 [0x40]}\n{movi 2,0,6 [0x20]}\n{sc.cfg 0,1,2}\n{sc.fill 0,0,0 [0]}\n{dma.wait 0,0,0}\n{sc.pin 0,0,0}\n{sc.unpin 0,0,0}\n{sc.std 0,0,2}\n{nop.n 0,0,3}\n{sc.flush 0,0,0 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let words = assembly::assemble(source, Default::default()).unwrap();
    let image = InspectedImage::parse(
        &fixture::analysis_image(&words, b"[]", Some(&deployment), &p),
        &p,
    )
    .unwrap();
    let c = inferred(&image);
    run(&c, &image).unwrap();
    for what in 0..4 {
        let mut bad = c.clone();
        let state = bad
            .facts
            .values_mut()
            .find(|s| {
                s.contexts[&ID]
                    .bank
                    .resources
                    .cache
                    .as_ref()
                    .is_some_and(|c| match what {
                        0 => !c.pinned.is_empty(),
                        1 => !c.dirty.is_empty(),
                        2 => !c.busy.is_empty(),
                        _ => c.resident.is_empty(),
                    })
            })
            .unwrap();
        let cache = bank(state).resources.cache.as_mut().unwrap();
        match what {
            0 => cache.pinned.clear(),
            1 => cache.dirty.clear(),
            2 => cache.busy.clear(),
            _ => {
                cache.resident.insert(999);
            }
        }
        reindex(&mut bad);
        assert!(run(&bad, &image).is_err(), "accepted cache mutation {what}");
    }
}
#[test]
fn scaled_affine_aliases_require_consistent_coefficients_and_translations() {
    let image = inspect("{halt 0,0,0}");
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let mut a = bootstrap::derive(&input);
    let mut b = a.clone();
    for (register, scale) in [(8, 1), (9, 8)] {
        bank(&mut a).registers.scalar[register] = Value {
            range: WordRange::new(0, 120, 1).unwrap(),
            affine: Some(Affine {
                symbol: 7,
                scale,
                offset: 0,
            }),
            ..Value::unknown()
        };
        bank(&mut b).registers.scalar[register] = Value {
            range: WordRange::new(0, 120, 1).unwrap(),
            affine: Some(Affine {
                symbol: 99,
                scale,
                offset: 5 * scale as i128,
            }),
            ..Value::unknown()
        };
    }
    included(&a, &b, &mut Budget::new(&Default::default()).unwrap()).unwrap();
    bank(&mut b).registers.scalar[9]
        .affine
        .as_mut()
        .unwrap()
        .scale = 7;
    assert!(included(&a, &b, &mut Budget::new(&Default::default()).unwrap()).is_err());
    bank(&mut b).registers.scalar[9]
        .affine
        .as_mut()
        .unwrap()
        .scale = 8;
    bank(&mut b).registers.scalar[9]
        .affine
        .as_mut()
        .unwrap()
        .offset = 41;
    assert!(included(&a, &b, &mut Budget::new(&Default::default()).unwrap()).is_err());
    println!("V1_BE_AFFINE_CHECK positives=1 forged_rejections=2");
}

#[test]
fn certificate_rejects_an_abstract_dma_remainder_while_a_response_can_use_it() {
    let image = inspect("{movi 2,0,0 [1]}\n{dma.get 0,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}");
    let mut certificate = inferred(&image);
    run(&certificate, &image).unwrap();
    let state = certificate
        .facts
        .values_mut()
        .find(|s| matches!(s.stage, Stage::External(_)) && s.can_admit_inbound(0))
        .unwrap();
    state.cores[0].dma_available = None;
    reindex(&mut certificate);
    let err = run(&certificate, &image).err().unwrap();
    assert_eq!(err.obligation, "certificate structure");
    assert!(err.detail.contains("service capacity"), "{err}");
}

#[test]
fn refined_point_and_ranges_keep_a_shared_affine_base() {
    let image = inspect("{halt 0,0,0}");
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let mut facts = AnalysisState::bootstrap(&inputs).unwrap();
    let scalar = &mut facts.contexts.get_mut(&ID).unwrap().bank.registers.scalar;
    let alias = Some(Affine {
        symbol: 1,
        scale: 1,
        offset: 0,
    });
    scalar[16] = Value {
        affine: alias,
        ..Value::constant(1)
    };
    scalar[18] = Value {
        affine: alias,
        range: WordRange::new(0, 1, 1).unwrap(),
        ..Value::unknown()
    };
    let mut renamed = facts.clone();
    for register in [16, 18] {
        renamed.contexts.get_mut(&ID).unwrap().bank.registers.scalar[register]
            .affine
            .as_mut()
            .unwrap()
            .symbol = 7;
    }
    assert!(
        included(
            &facts,
            &renamed,
            &mut Budget::new(&Default::default()).unwrap()
        )
        .is_ok()
    );
    renamed.contexts.get_mut(&ID).unwrap().bank.registers.scalar[18]
        .affine
        .as_mut()
        .unwrap()
        .offset = 1;
    assert!(
        included(
            &facts,
            &renamed,
            &mut Budget::new(&Default::default()).unwrap()
        )
        .is_err()
    );
}
