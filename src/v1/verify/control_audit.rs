//! Encoded control-flow and privilege witnesses with independent timing/rotation expectations.
use super::{
    analysis::{Budget, infer},
    checker,
    inputs::AnalysisInputs,
    kernel,
    local_memory_audit::check_image_issue,
    request::Names,
    request_audit::checked_graph,
    state::{Execution, Stage},
    tests::fixture,
    time::Countdown,
    *,
};
use crate::v1::{
    Bank, Instruction, Opcode, Register, assembly, deployment::ContextId, diagnostic::Cause,
    profile::MachineProfile,
};
use std::collections::BTreeSet;

const ID: ContextId = ContextId { core: 0, thread: 0 };
const HALT: &str = "{halt 0,0,0}";

fn check_at(source: &str, opcode: Opcode, assertions: impl FnOnce(&[kernel::Transition])) {
    let p = MachineProfile::reference();
    let image = fixture::state_model_image(source, 0, false, 5);
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let pc = input
        .program()
        .bundles()
        .values()
        .find(|b| b.instructions.iter().any(|i| i.opcode == opcode))
        .unwrap()
        .pc;
    check_image_issue(&input, pc, |edges| {
        assert!(!edges.is_empty());
        assertions(edges);
    });
}

fn rejects(source: &str, obligation: &str) {
    let profile = MachineProfile::reference();
    let image = fixture::state_model_image(source, 0, false, 5);
    let err = analyze_v1(&image, &profile, &Default::default())
        .err()
        .unwrap_or_else(|| panic!("{obligation} accepted: {source}"));
    assert_eq!(err.obligation, obligation, "{err}");
}

#[test]
fn control_register_audit_checks_old_operands_invalidation_and_visibility() {
    let setup = "{movi 5,0,1}\n{mov.rs 4,5,0}\n{movi 32,0,21}\n";
    let program = format!(
        "{setup}{{bprep 1,@end}}\n{{bset 1,32,0;bget 34,1,0}}\n{{bget 35,1,0}}\nend:\n{HALT}"
    );
    check_at(&program, Opcode::Bset, |edges| {
        let [edge] = edges else {
            panic!("expected both I instructions to issue")
        };
        let c = &edge.state.contexts[&ID];
        let b = &c.bank;
        assert_eq!(b.registers.branch[1].range.singleton(), Some(21));
        assert!(b.registers.preparations[1].is_none());
        assert_eq!(b.r(34).range.singleton(), Some((c.pc + 1) as u64));
        assert_eq!(
            b.registers.ready.get(&Register::new(Bank::Scalar, 35)),
            Some(&1)
        );
        assert_eq!(
            b.registers.ready.get(&Register::new(Bank::Branch, 1)),
            Some(&1)
        );
        assert_eq!(b.registers.ports[0][1], 1);
        assert_eq!(b.registers.ports[3][1], 1);
        let mut forged = edge.state.clone();
        forged
            .contexts
            .get_mut(&ID)
            .unwrap()
            .bank
            .registers
            .ready
            .remove(&Register::new(Bank::Branch, 1));
        assert!(checker::test_inclusion(&edge.state, &forged).is_err());
    });

    let program = format!("{setup}{{lc.get 34,0,0;lc.set 0,32,0}}\n{{lc.get 35,0,0}}\n{HALT}");
    check_at(&program, Opcode::LcSet, |edges| {
        let [edge] = edges else {
            panic!("expected counter write and read")
        };
        let bank = &edge.state.contexts[&ID].bank;
        assert_eq!(bank.registers.lc.range.singleton(), Some(21));
        assert_eq!(bank.r(34).range.singleton(), Some(0));
        assert_eq!(
            bank.registers.ready.get(&Register::new(Bank::Lc, 0)),
            Some(&1)
        );
        assert_eq!(
            bank.registers.ready.get(&Register::new(Bank::Scalar, 35)),
            Some(&1)
        );
    });

    let program =
        "{bprep 1,@end}\n{movi 6,0,7}\n{mov.rs 9,6,0}\n{mov.sr 8,9,0}\nend:\n{halt 0,0,0}";
    check_at(program, Opcode::MovRs, |edges| {
        let [edge] = edges else {
            panic!("expected branch alias write")
        };
        let b = &edge.state.contexts[&ID].bank;
        assert_eq!(b.registers.branch[1].range.singleton(), Some(7));
        assert!(b.registers.preparations[1].is_none());
        assert_eq!(
            b.registers.ready.get(&Register::new(Bank::Branch, 1)),
            Some(&1)
        );
    });
    check_at(program, Opcode::MovSr, |edges| {
        let [edge] = edges else {
            panic!("expected branch alias read")
        };
        let b = &edge.state.contexts[&ID].bank;
        assert_eq!(b.r(8).range.singleton(), Some(7));
        assert_eq!(
            b.registers.ready.get(&Register::new(Bank::Scalar, 8)),
            Some(&1)
        );
    });

    for op in ["bset 1,32,0", "lc.set 0,32,0", "mov.rs 9,32,0"] {
        let prefix = "{movi 1,0,1}\n{ld.s 32,1,0}\n{nop.n 0,0,2}\n";
        let opcode = match op.split_whitespace().next().unwrap() {
            "bset" => Opcode::Bset,
            "lc.set" => Opcode::LcSet,
            _ => Opcode::MovRs,
        };
        check_at(&format!("{prefix}{{{op}}}\n{HALT}"), opcode, |edges| {
            assert!(edges.iter().any(|e| {
                e.state.contexts[&ID]
                    .suspended
                    .as_ref()
                    .is_some_and(|s| s.cause == Cause::Poison)
            }));
        });
    }
    rejects(
        "{mul 32,0,0}\n{bset 1,32,0}\n{nop.n 0,0,3}\n{halt 0,0,0}",
        "register readiness",
    );
    rejects(
        "{bset 1,0,0;bset 1,0,0}\n{halt 0,0,0}",
        "bundle destinations",
    );
    rejects(
        "{movi 1,0,7}\n{st.lsd 1,0,0}\n{ld.s 8,0,0}\n{nop.n 0,0,2}\n{mov.rs 28,8,0}\n{halt 0,0,0}",
        "speculative control",
    );
    assert!(Instruction::new(Opcode::Bget, 0, 8, 8, 0, vec![]).is_err());
    assert!(Instruction::new(Opcode::Bset, 0, 8, 8, 0, vec![]).is_err());
}

#[test]
fn branch_audit_checks_direct_delays_and_preparation_snapshot() {
    for active in [false, true] {
        let guard = if active { "(p0)" } else { "(p1)" };
        let source = format!("{{{guard} br @target}}\n{HALT}\ntarget:\n{HALT}");
        check_at(&source, Opcode::Br, |edges| {
            let [edge] = edges else {
                panic!("expected a literal direct branch outcome")
            };
            let c = &edge.state.contexts[&ID];
            assert_eq!(c.pc, if active { 2 } else { 1 });
            assert_eq!(
                c.execution,
                Execution::Delay(Countdown::exact(if active { 3 } else { 1 }))
            );
            let mut forged = edge.state.clone();
            forged.contexts.get_mut(&ID).unwrap().pc = 0;
            assert!(checker::test_inclusion(&edge.state, &forged).is_err());
        });
        let source = format!("{{{guard} nop.n 0,0,0 [1]}}\n{HALT}");
        check_at(&source, Opcode::NopN, |edges| {
            let [edge] = edges else {
                panic!("expected explicit nop duration")
            };
            let c = &edge.state.contexts[&ID];
            assert_eq!(c.pc, 2);
            assert_eq!(
                c.execution,
                Execution::Delay(Countdown::exact(if active { 64 } else { 1 }))
            );
            assert!(c.bank.registers.ready.is_empty());
        });
    }

    for (delay, expected) in [(2, BTreeSet::from([1, 3])), (3, BTreeSet::from([1]))] {
        let source = format!(
            "{{movi 8,0,5; bprep 1,@target}}\n{{nop.n 0,0,{delay}}}\n{{bset 1,0,0; br.reg 1,0,0}}\ntarget:\n{HALT}"
        );
        check_at(&source, Opcode::Bprep, |edges| {
            let [edge] = edges else {
                panic!("expected preparation to coissue with integer")
            };
            let bank = &edge.state.contexts[&ID].bank;
            let prep = bank.registers.preparations[1].as_ref().unwrap();
            assert_eq!(prep.age, 0);
            assert_eq!(prep.targets, BTreeSet::from([6]));
            assert_eq!(bank.registers.branch[1].range.singleton(), Some(6));
            assert_eq!(
                bank.registers.ready.get(&Register::new(Bank::Branch, 1)),
                Some(&1)
            );
            assert_eq!(bank.r(8).range.singleton(), Some(5));
            let mut forged = edge.state.clone();
            forged
                .contexts
                .get_mut(&ID)
                .unwrap()
                .bank
                .registers
                .preparations[1]
                .as_mut()
                .unwrap()
                .age = 4;
            assert!(checker::test_inclusion(&edge.state, &forged).is_err());
        });
        check_at(&source, Opcode::BrReg, |edges| {
            let mut costs = BTreeSet::new();
            for edge in edges
                .iter()
                .filter(|e| e.state.contexts[&ID].suspended.is_none())
            {
                let c = &edge.state.contexts[&ID];
                assert_eq!(c.pc, 6);
                assert!(c.bank.registers.preparations[1].is_none());
                let Execution::Delay(d) = c.execution else {
                    panic!("missing branch transfer")
                };
                costs.insert(d.lo);
            }
            assert_eq!(costs, expected);
        });
    }

    check_at("{halt 0,0,0}", Opcode::Halt, |edges| {
        let [edge] = edges else {
            panic!("expected context stop")
        };
        assert_eq!(edge.state.contexts[&ID].execution, Execution::Halted);
        assert_eq!(edge.state.cores[0].owner, None);
    });
    rejects("{mul 8,0,0}\n{halt 0,0,0}", "quiet point");
}

#[test]
fn native_audit_checks_b0_returns_and_fast_cost_from_old_preparation() {
    let source = "{bprep 0,@callee}\n{bprep 2,@continue}\n{nop.n 0,0,3}\n{br.call @callee}\ncontinue:\n{halt 0,0,0}\ncallee:\n{br.ret 0,0,0}";
    for (op, target) in [(Opcode::BrCall, 7), (Opcode::BrRet, 6)] {
        check_at(source, op, |edges| {
            let taken: Vec<_> = edges
                .iter()
                .filter(|e| e.state.contexts[&ID].suspended.is_none())
                .collect();
            let [edge] = taken.as_slice() else {
                panic!("expected exactly the mature preparation path")
            };
            let c = &edge.state.contexts[&ID];
            assert_eq!(c.pc, target);
            assert_eq!(c.execution, Execution::Delay(Countdown::exact(1)));
            assert_eq!(c.bank.registers.branch[0].range.singleton(), Some(6));
            assert!(c.bank.registers.preparations[0].is_none());
            assert_eq!(
                c.bank.registers.ready.get(&Register::new(Bank::Branch, 0)),
                (op == Opcode::BrCall).then_some(&1)
            );
        });
    }
    rejects(
        "{ldg.async 0,0,0}\n{br.call @callee}\n{halt 0,0,0}\ncallee:\n{br.ret 0,0,0}",
        "quiet point",
    );
    rejects(
        "{movi 1,0,1}\n{mov.rs 4,1,0}\n{br.call @callee}\n{halt 0,0,0}\ncallee:\n{br.ret 0,0,0}",
        "native ABI",
    );
}

#[test]
fn counted_audit_matches_independent_counter_and_stage_rotation_sequences() {
    let p = MachineProfile::reference();
    for (lc, ec, op) in [
        (0, 0, Opcode::BrCloop),
        (3, 0, Opcode::BrCloop),
        (0, 1, Opcode::BrCtop),
        (0, 3, Opcode::BrCtop),
        (2, 3, Opcode::BrCtop),
    ] {
        let mut setup = format!("{{movi 1,0,{lc}}}\n");
        if op == Opcode::BrCloop {
            setup += "{lc.set 0,1,0}\n";
        } else {
            setup += &format!("{{loop.set 0,1,{ec}}}\n");
        }
        let site = assembly::assemble(&setup, Default::default())
            .unwrap()
            .len();
        let source = format!("{setup}loop:\n{{{} @loop}}\n{{halt 0,0,0}}", op.spec().name);
        let image = fixture::state_model_image(&source, 0, false, 5);
        let input = AnalysisInputs::new(&image, &p).unwrap();
        let cert = checked_graph(&input);
        let mut expected = BTreeSet::new();
        let mut countdown = lc;
        let mut epilogue = ec;
        let mut rotation = 0;
        let mut physical = if op == Opcode::BrCtop { 1u8 } else { 0 };
        loop {
            expected.insert((countdown, epilogue, rotation, physical));
            let inject = countdown != 0;
            if inject {
                countdown -= 1;
            } else if epilogue > 1 && op == Opcode::BrCtop {
                epilogue -= 1;
            } else {
                break;
            }
            if op == Opcode::BrCtop {
                rotation = (rotation + 63) % 64;
                let bit = 1 << (rotation % 8);
                physical = (physical & !bit) | if inject { bit } else { 0 };
            }
        }
        let mut actual = BTreeSet::new();
        for s in cert
            .facts
            .values()
            .filter(|s| s.stage == Stage::Issue(0) && s.contexts[&ID].pc == site)
        {
            let b = &s.contexts[&ID].bank;
            let mask = b.registers.predicates[8..]
                .iter()
                .enumerate()
                .fold(0, |v, (n, p)| v | (u8::from(p.truth == 2) << n));
            actual.insert((
                b.registers.lc.range.singleton().unwrap(),
                b.registers.ec.range.singleton().unwrap(),
                b.registers.rrb,
                mask,
            ));
        }
        assert_eq!(actual, expected);
        if op == Opcode::BrCtop {
            check_at(&source, Opcode::LoopSet, |edges| {
                let [edge] = edges else {
                    panic!("expected full loop setup")
                };
                let b = &edge.state.contexts[&ID].bank;
                assert_eq!(b.registers.ports[2][1], 8);
                for (bank, port) in [(Bank::Lc, 4), (Bank::Ec, 5), (Bank::Rrb, 6)] {
                    assert_eq!(b.registers.ready.get(&Register::new(bank, 0)), Some(&1));
                    assert_eq!(b.registers.ports[port][1], 1);
                }
            });
        }
    }

    // The multiply writes old physical r32. After rotation logical r33
    // names the same destination and cannot read it at the first issue.
    rejects(
        "{movi 1,0,1}\n{loop.set 0,1,1}\n{br @loop}\nagain:\n{mov 8,33,0}\n{nop.n 0,0,2}\n{halt 0,0,0}\nloop:\n{mul 32,0,0; br.ctop @again}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        "register readiness",
    );
}

#[test]
fn trap_and_eret_audit_preserves_drained_state_and_checked_restart() {
    let p = MachineProfile::reference();
    let body = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{movi 8,0,9}\n{mul 9,8,8}\n";
    let trap = assembly::assemble(body, Default::default()).unwrap().len();
    let target = trap + 1;
    let source = format!(
        "{body}{{trap 0,0,0}}\n{{halt 0,0,0}}\nhandler:\n{{movi 3,0,{target}}}\n{{mov.rs 17,3,0}}\n{{movi 3,0,2}}\n{{mov.rs 22,3,0}}\n{{eret 0,0,0}}"
    );
    let image = fixture::state_model_image(&source, 0, true, 5);
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let cert = infer(&input, &mut budget, &mut names).unwrap();
    let graph = checker::check(&cert, &input, &mut budget, &mut names).unwrap();
    let mut stopped = false;
    let mut restarted = false;
    for s in graph.joint() {
        let c = &s.contexts[&ID];
        if let Some(saved) = c.suspended.as_ref() {
            assert_eq!(saved.cause, Cause::Trap);
            assert_eq!(saved.origin_pc, trap);
            if c.bank.handler && kernel::issuing_context(s, &input) == Some(ID) {
                assert!(saved.bank.registers.ready.is_empty());
                assert_eq!(saved.bank.r(9).range.singleton(), Some(81));
                assert_eq!(c.bank.r(9).range.singleton(), Some(0));
                stopped = true;
            }
        }
        if c.execution == Execution::Halted && c.pc == target {
            assert!(c.suspended.is_none());
            assert_eq!(c.bank.r(9).range.singleton(), Some(81));
            restarted = true;
        }
    }
    assert!(stopped && restarted);
    assert!(!graph.resumes().is_empty());
    for resume in graph.resumes() {
        assert!(resume.transition.alternate);
        assert_eq!(resume.transition.epc, target);
        assert_eq!(
            resume.target.contexts[&ID].execution,
            Execution::ResumeFetch(Countdown::exact(1))
        );
        let mut forged = resume.target.clone();
        forged
            .contexts
            .get_mut(&ID)
            .unwrap()
            .suspended
            .as_mut()
            .unwrap()
            .pc = trap;
        assert!(checker::test_inclusion(resume.target, &forged).is_err());
    }
    let bad = source.replace("movi 3,0,2", "movi 3,0,0");
    let image = fixture::state_model_image(&bad, 0, true, 5);
    let err = analyze_v1(&image, &p, &Default::default()).err().unwrap();
    assert_eq!(err.obligation, "alternate entry");
}

#[test]
fn native_return_edges_use_checked_b0_and_keep_unknown_targets() {
    let source =
        "{br.call @callee}\n{halt 0,0,0}\nsecond:\n{br.call @callee}\n{halt 0,0,0}\ncallee:\n";
    check_at(
        &(source.to_owned() + "{br.ret 0,0,0}"),
        Opcode::BrRet,
        |edges| {
            assert!(edges.iter().all(|edge| {
                let context = &edge.state.contexts[&ID];
                context.pc == 1
                    && context.suspended.is_none()
                    && context.execution == Execution::Delay(Countdown::exact(3))
            }));
        },
    );
    check_at(
        &(source.to_owned() + "{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{bset 0,8,0}\n{br.ret 0,0,0}"),
        Opcode::BrRet,
        |edges| {
            let targets: BTreeSet<_> = edges
                .iter()
                .filter_map(|edge| {
                    let context = &edge.state.contexts[&ID];
                    context.suspended.is_none().then_some(context.pc)
                })
                .collect();
            assert_eq!(targets, BTreeSet::from([1, 3]));
            assert!(edges.iter().any(|edge| {
                edge.state.contexts[&ID]
                    .suspended
                    .as_ref()
                    .is_some_and(|saved| saved.cause == Cause::Fetch)
            }));
        },
    );
}
