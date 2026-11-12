//! Encoded evidence for gather, speculative memory and recovery checks.
use super::{
    checker, domain::WordRange, kernel::Transition, local_memory_audit::check_issue,
    memory::DynamicCheckKind, model::Space, state::Execution, tests::fixture, time::Countdown, *,
};
use crate::v1::{
    Access, Bank, Instruction, Opcode, Register, assembly, decode, deployment::ContextId,
    diagnostic::Cause, effects::Visibility, profile::MachineProfile,
};
use std::collections::{BTreeMap, BTreeSet};

const ID: ContextId = ContextId { core: 0, thread: 0 };
const STOP: &str = "{halt 0,0,0}";
const ROTATE: &str = "{movi 1,0,1}\n{mov.rs 4,1,0}\n";

fn inspect(prefix: &str, operation: &str, tail: &str, check: impl FnOnce(&[Transition])) {
    // Bind forward references while measuring the instruction prefix.
    let pc = assembly::assemble(&format!("{prefix}recover:\n{STOP}"), Default::default())
        .unwrap()
        .len()
        - 1;
    let source = format!("{prefix}{operation}\n{tail}");
    check_issue(&source, pc, &MachineProfile::reference(), |edges| {
        assert!(
            edges
                .iter()
                .all(|e| e.issue_pc == Some(pc) && e.actor == Some(ID))
        );
        check(edges);
    });
}

fn rejects(source: &str, obligation: &str) {
    let image = fixture::state_model_image(source, 0, false, 5);
    let err = analyze_v1(&image, &MachineProfile::reference(), &Default::default()).unwrap_err();
    assert_eq!(err.obligation, obligation, "{err}\n{source}");
}

fn cancelled(edges: &[Transition], cause: Cause) {
    assert_eq!(edges.len(), 1);
    let edge = &edges[0];
    let saved = edge.state.contexts[&ID].suspended.as_ref().unwrap();
    assert_eq!(saved.cause, cause);
    assert!(saved.bank.registers.ready.is_empty());
    assert!(edge.state.cores[0].pending_words.is_empty());
}

fn readiness(edge: &Transition, bank: Bank, physical: u8, latency: u8) {
    let r = Register::new(bank, physical);
    let actual = &edge.state.contexts[&ID].bank.registers;
    let port = usize::from(bank == Bank::Vector);
    assert_eq!(actual.ready, BTreeMap::from([(r, latency)]));
    assert_eq!(actual.ports[port][latency as usize], 1);
    let mut forged = edge.state.clone();
    forged
        .contexts
        .get_mut(&ID)
        .unwrap()
        .bank
        .registers
        .ready
        .clear();
    assert!(checker::test_inclusion(&edge.state, &forged).is_err());
    let mut forged = edge.state.clone();
    forged.contexts.get_mut(&ID).unwrap().bank.registers.ports[port][latency as usize] = 0;
    assert!(checker::test_inclusion(&edge.state, &forged).is_err());
}

fn footprint(edge: &Transition, starts: WordRange, width: u64, write: bool) {
    let [(_, _, f)] = edge.evidence.accesses.as_slice() else {
        panic!("expected a single footprint");
    };
    assert_eq!(
        (f.space, f.starts, f.bytes, f.write),
        (Space::Local(0), starts, width, write)
    );
}

fn slots(op: Opcode, rd: u8, ra: u8, rb: u8, capacity: usize) {
    let i = Instruction::new(op, 0, rd, ra, rb, vec![]).unwrap();
    let encoded = |n| {
        (0..n)
            .flat_map(|k| i.encode(k + 1 == n).unwrap())
            .collect::<Vec<_>>()
    };
    assert!(decode(&encoded(capacity)).is_ok());
    assert!(
        decode(&encoded(capacity + 1))
            .unwrap_err()
            .contains("slot capacity")
    );
}

#[test]
fn gather_audit_matches_lane_geometry_readiness_and_cancellation() {
    let prefix =
        format!("{ROTATE}{{movi 32,0,0 [2]}}\n{{movi 2,0,4 [0,2]}}\n{{vbcast 16,2,0 [0]}}\n");
    let operation = "{vgather 17,32,16}";
    let tail = "{nop.n 0,0,4}\n{vext 10,17,0 [3]}\n{halt 0,0,0}";
    inspect(&prefix, operation, tail, |edges| {
        assert_eq!(edges.len(), 1);
        let edge = &edges[0];
        assert!(edge.state.contexts[&ID].suspended.is_none());
        readiness(edge, Bank::Vector, 18, 5);
        // f64 broadcast repeats [4,8] as unsigned 32-bit gather offsets.
        footprint(edge, WordRange::new(132, 136, 4).unwrap(), 4, false);
    });
    let early = format!("{prefix}{operation}\n{}", tail.replace("0,0,4", "0,0,3"));
    rejects(&early, "register readiness");

    let rotated = Register::new(Bank::Rrb, 0);
    let i = Instruction::new(Opcode::Vgather, 2, 17, 32, 16, vec![]).unwrap();
    let accesses = i.accesses();
    assert_eq!(
        accesses
            .iter()
            .filter_map(|a| match a {
                Access::Read(r) => Some(*r),
                _ => None,
            })
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            Register::new(Bank::Predicate, 2),
            Register::new(Bank::Scalar, 32),
            Register::new(Bank::Vector, 16),
            rotated
        ])
    );
    assert!(accesses.iter().any(|a| matches!(a, Access::Write(d)
        if d.register == Register::new(Bank::Vector, 17) && d.visibility == Visibility::Fixed(5))));
    slots(Opcode::Vgather, 17, 32, 16, 2);

    for (base, offset) in [("1", "0"), ("63", "4"), ("0", "0 [8192]")] {
        let prefix = format!("{{movi 1,0,{base}}}\n{{movi 2,0,{offset}}}\n{{vbcast 16,2,0 [3]}}\n");
        inspect(&prefix, "{vgather 17,1,16; movi 8,0,7}", STOP, |edges| {
            cancelled(edges, Cause::Data);
            assert_eq!(
                edges[0].state.contexts[&ID]
                    .suspended
                    .as_ref()
                    .unwrap()
                    .bank
                    .r(8)
                    .range
                    .singleton(),
                Some(0)
            );
        });
    }
    inspect(&prefix, "{(p2) vgather 17,32,16}", STOP, |edges| {
        assert_eq!(edges.len(), 1);
        assert!(edges[0].evidence.accesses.is_empty());
        assert!(edges[0].state.contexts[&ID].bank.registers.ready.is_empty());
    });
    inspect("", "{vgather 17,0,16;st.lsb 0,0,0 [0,3]}", STOP, |edges| {
        cancelled(edges, Cause::Data)
    });
    let buffered = "{movi 1,0,8}\n{movi 2,0,16}\n{ld.s 8,1,0}\n{nop.n 0,0,2}\n{cmp.ltu 2,1,2}\n{(p3) br @recover}\n{chk.s 8,@recover}\n{st.s 8,1,0}\n{vbcast 16,1,0 [3]}\n";
    inspect(
        buffered,
        "{vgather 17,0,16}",
        "{nop.n 0,0,4}\n{sabort 0,0,0}\n{halt 0,0,0}\nrecover:\n{halt 0,0,0}",
        |edges| {
            let [edge] = edges else {
                panic!("expected a fully checked gather")
            };
            let bank = &edge.state.contexts[&ID].bank;
            let origins = &bank.resources.store_values[0].dependencies;
            assert!(!origins.is_empty());
            assert_eq!(&bank.registers.vector[17].dependencies, origins);
            footprint(edge, WordRange::constant(8), 4, false);
        },
    );
}

#[test]
fn speculative_load_audit_matches_poison_records_and_reload() {
    let prefix =
        format!("{ROTATE}{{movi 1,0,16}}\n{{movi 9,0,13}}\n{{st.lsd 9,1,0}}\n{{movi 32,0,8}}\n");
    for (op, opcode, alias) in [
        ("ld.s", Opcode::LdS, false),
        ("ld.a", Opcode::LdA, true),
        ("ld.sa", Opcode::LdSa, true),
        ("ld.c", Opcode::LdC, true),
    ] {
        let operation = format!("{{{op} 34,32,0 [0,8]}}");
        inspect(
            &prefix,
            &operation,
            "{nop.n 0,0,2}\n{mov 10,34,0}\n{halt 0,0,0}",
            |edges| {
                assert_eq!(edges.len(), 1);
                let edge = &edges[0];
                readiness(edge, Bank::Scalar, 35, 3);
                footprint(edge, WordRange::constant(16), 8, false);
                let bank = &edge.state.contexts[&ID].bank;
                assert_eq!(bank.r(34).range.singleton(), Some(13));
                assert!(!bank.r(34).poison);
                let [origin] = bank
                    .r(34)
                    .dependencies
                    .iter()
                    .copied()
                    .collect::<Vec<_>>()
                    .try_into()
                    .unwrap();
                assert_eq!(bank.resources.speculation[&origin].alias, alias);
                if alias {
                    let [record] = bank.resources.act.as_slice() else {
                        panic!("expected exact identity")
                    };
                    assert!(record.valid);
                    assert_eq!((record.destination, record.origin), (35, Some(origin)));
                    assert_eq!(
                        (record.footprint.starts.singleton(), record.footprint.bytes),
                        (Some(16), 8)
                    );
                    let mut forged = edge.state.clone();
                    forged.contexts.get_mut(&ID).unwrap().bank.resources.act[0].destination = 34;
                    assert!(checker::test_inclusion(&edge.state, &forged).is_err());
                } else {
                    assert!(bank.resources.act.is_empty());
                }
            },
        );
        rejects(
            &format!("{prefix}{operation}\n{{nop.n 0,0,1}}\n{{mov 10,34,0}}\n{STOP}"),
            "register readiness",
        );
        assert!(Instruction::new(opcode, 0, 34, 32, 1, vec![]).is_err());
        assert!(Instruction::new(opcode, 0, 34, 32, 0, vec![0x10000]).is_err());
        slots(opcode, 34, 32, 0, 2);

        let bad = format!("{{{op} 34,32,0 [0,1]}}");
        inspect(&prefix, &bad, "{nop.n 0,0,2}\n{halt 0,0,0}", |edges| {
            if matches!(opcode, Opcode::LdS | Opcode::LdSa) {
                assert_eq!(edges.len(), 1);
                let edge = &edges[0];
                readiness(edge, Bank::Scalar, 35, 3);
                let bank = &edge.state.contexts[&ID].bank;
                assert!(bank.r(34).poison);
                assert_eq!(bank.r(34).range.singleton(), Some(0));
                assert!(bank.resources.act_possible.is_empty());
                assert!(edge.evidence.accesses.is_empty());
            } else {
                cancelled(edges, Cause::Data);
            }
        });
        let discarded = format!("{{{op} 0,32,0 [0,8]}}");
        inspect(&prefix, &discarded, STOP, |edges| {
            let [edge] = edges else {
                panic!("expected active discarded load")
            };
            footprint(edge, WordRange::constant(16), 8, false);
            let bank = &edge.state.contexts[&ID].bank;
            assert!(bank.registers.ready.is_empty() && bank.resources.act.is_empty());
            assert!(bank.resources.speculation.is_empty());
        });
    }

    inspect(
        "{movi 1,0,1}\n{ld.sa 8,1,0}\n{nop.n 0,0,2}\n",
        "{ld.c 8,0,0}",
        "{nop.n 0,0,2}\n{halt 0,0,0}",
        |edges| {
            let [edge] = edges else {
                panic!("poisoned old destination must reload without fault")
            };
            let bank = &edge.state.contexts[&ID].bank;
            assert!(!bank.r(8).poison);
            assert!(bank.resources.act[0].valid);
        },
    );
    inspect(
        "{ld.a 8,0,0}\n{nop.n 0,0,2}\n",
        "{ld.s 8,0,0}",
        "{nop.n 0,0,2}\n{halt 0,0,0}",
        |edges| {
            let [edge] = edges else {
                panic!("expected a successful speculative load")
            };
            let bank = &edge.state.contexts[&ID].bank;
            assert!(bank.resources.act.is_empty() && bank.resources.act_possible.is_empty());
            assert_eq!(bank.resources.speculation.len(), 1);
            assert!(!bank.resources.speculation.values().next().unwrap().alias);
        },
    );
}

#[test]
fn store_epoch_audit_preserves_buffer_order_and_exclusive_finalization() {
    let prefix = "{movi 8,0,7}\n{movi 9,0,13}\n";
    let pair = "{st.s 8,0,0;st.s 9,0,0 [0,8]}";
    inspect(prefix, pair, "{sabort 0,0,0}\n{halt 0,0,0}", |edges| {
        let [edge] = edges else {
            panic!("expected both disjoint appends")
        };
        let b = &edge.state.contexts[&ID].bank;
        assert!(b.registers.ready.is_empty());
        assert_eq!(
            b.resources
                .stores
                .iter()
                .map(|f| (f.starts.singleton(), f.bytes))
                .collect::<Vec<_>>(),
            [(Some(0), 8), (Some(8), 8)]
        );
        assert_eq!(
            b.resources
                .store_values
                .iter()
                .map(|v| v.range.singleton())
                .collect::<Vec<_>>(),
            [Some(7), Some(13)]
        );
        assert!(edge.state.cores[0].pending_words.is_empty());
        let mut forged = edge.state.clone();
        forged
            .contexts
            .get_mut(&ID)
            .unwrap()
            .bank
            .resources
            .store_values
            .swap(0, 1);
        assert!(checker::test_inclusion(&edge.state, &forged).is_err());
    });
    for commit in [true, false] {
        let cmp = if commit { "eq" } else { "ne" };
        let prefix = format!("{prefix}{pair}\n{{cmp.{cmp} 2,0,0}}\n");
        let op = "{(p2) scommit 0,0,0;(p3) sabort 0,0,0}";
        inspect(&prefix, op, "{nop.n 0,0,15}\n{halt 0,0,0}", |edges| {
            let [edge] = edges else {
                panic!("one guarded close")
            };
            let r = &edge.state.contexts[&ID].bank.resources;
            assert_eq!(r.commit_remaining, if commit { 16 } else { 0 });
            assert_eq!(r.commit.len(), if commit { 2 } else { 0 });
            assert!(r.stores.is_empty());
            let mut forged = edge.state.clone();
            forged
                .contexts
                .get_mut(&ID)
                .unwrap()
                .bank
                .resources
                .commit_remaining ^= 1;
            assert_ne!(edge.state.key(), forged.key());
            assert!(checker::test_inclusion(&edge.state, &forged).is_err());
        });
    }
    rejects(
        &format!(
            "{prefix}{pair}\n{{cmp.eq 2,0,0}}\n{{(p2) scommit 0,0,0;(p2) sabort 0,0,0}}\n{STOP}"
        ),
        "epoch guards",
    );
    rejects(
        "{scommit 0,0,0}\n{nop.n 0,0,14}\n{ld.lsd 8,0,0}\n{nop.n 0,0,2}\n{halt 0,0,0}",
        "commit publication",
    );
    let full = format!("{prefix}{}", "{st.s 8,0,0}\n".repeat(17));
    rejects(&format!("{full}{{sabort 0,0,0}}\n{STOP}"), "SSB capacity");
    for (rb, ext) in [(1, vec![]), (0, vec![0x10000])] {
        assert!(Instruction::new(Opcode::StS, 0, 8, 0, rb, ext).is_err());
    }
    slots(Opcode::StS, 8, 0, 0, 2);
    inspect(prefix, "{st.s 8,0,0;ld.lsd 9,0,0}", STOP, |edges| {
        cancelled(edges, Cause::Data)
    });
    inspect(
        "{movi 8,0,7}\n{st.lsd 8,0,0}\n{ld.a 9,0,0}\n{nop.n 0,0,2}\n{movi 2,0,16}\n{cmp.ltu 2,0,2}\n{chk.a 9,@recover}\n{st.s 0,0,0}\n",
        "{sabort 0,0,0}",
        "{halt 0,0,0}\nrecover:\n{halt 0,0,0}",
        |edges| {
            let [edge] = edges else {
                panic!("expected an active abort")
            };
            let bank = &edge.state.contexts[&ID].bank;
            assert!(bank.resources.stores.is_empty());
            assert!(bank.resources.act_possible.is_empty());
            assert!(!bank.resources.act[0].valid);
            assert_eq!(edge.state.cores[0].words.get(&0), Some(&7));
        },
    );
}

#[test]
fn recovery_check_audit_reads_old_snapshot_and_retains_control_alternatives() {
    for (op, load) in [("chk.s", "ld.s"), ("chk.a", "ld.a")] {
        let start = format!("{ROTATE}{{{load} 34,0,0}}\n{{nop.n 0,0,2}}\n");
        for (setup, guard, taken) in [
            ("", "", false),
            ("{mov 34,0,0}\n", "", op == "chk.a"),
            ("", "(p2) ", false),
        ] {
            let prefix = format!("{start}{setup}");
            inspect(
                &prefix,
                &format!("{{{guard}{op} 34,@recover}}"),
                "{halt 0,0,0}\nrecover:\n{halt 0,0,0}",
                |edges| {
                    let [edge] = edges else {
                        panic!("expected an exact check outcome")
                    };
                    let c = &edge.state.contexts[&ID];
                    assert_eq!(c.pc, edge.issue_pc.unwrap() + if taken { 2 } else { 1 });
                    assert_eq!(
                        c.execution,
                        Execution::Delay(Countdown::exact(if taken { 3 } else { 1 }))
                    );
                    assert!(c.bank.registers.ready.is_empty());
                    assert_eq!(
                        edge.evidence
                            .dynamic
                            .iter()
                            .any(|d| d.kind == DynamicCheckKind::ActIdentityAddressWidth),
                        op == "chk.a" && guard.is_empty()
                    );
                    let mut forged = edge.state.clone();
                    forged.contexts.get_mut(&ID).unwrap().pc ^= 1;
                    assert!(checker::test_inclusion(&edge.state, &forged).is_err());
                },
            );
        }
        let bad = format!(
            "{ROTATE}{{{load} 34,0,0}}\n{{{op} 34,@recover}}\n{{nop.n 0,0,2}}\nrecover:\n{STOP}"
        );
        rejects(&bad, "register readiness");
        slots(
            if op == "chk.s" {
                Opcode::ChkS
            } else {
                Opcode::ChkA
            },
            34,
            0,
            0,
            1,
        );
    }
}
