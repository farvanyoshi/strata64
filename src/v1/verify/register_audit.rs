//! Register-effect expectations for register-only I/F/X instructions.
//! Operand roles, lane codes and cycle counts are specified independently of
//! Instruction::accesses and the generated catalog.
use super::{
    analysis::*, checker, inputs::AnalysisInputs, kernel, memory::Environment, model::BankFacts,
    request::Names, tests::fixture, transfer, *,
};
use crate::v1::{
    Access, Bank, Instruction, Opcode, Register, assembly, catalog, decode,
    deployment::ContextId,
    effects::Visibility,
    metadata::{Json, hex, sha256},
    profile::MachineProfile,
};
use std::collections::{BTreeMap, BTreeSet};

const ID: ContextId = ContextId { core: 0, thread: 0 };
const SCALAR: Bank = Bank::Scalar;
const VECTOR: Bank = Bank::Vector;
const PRED: Bank = Bank::Predicate;
const TYPE_NAMES: [&str; 10] = [
    "f64", "f32", "bf16", "i32", "i16", "i8", "f16", "u32", "u16", "u8",
];
const FLOAT: &[u8] = &[0, 1, 2, 6];
const INT: &[u8] = &[3, 4, 5, 7, 8, 9];
const ALL: &[u8] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9];

#[derive(Clone)]
struct Case {
    inst: Instruction,
    class: u8,
    reads: Vec<(&'static str, Vec<Register>)>,
    writes: Vec<(&'static str, Register)>,
    latency: u8,
    type_mode: Option<(u8, u8)>,
    conversion: Option<(u8, u8)>,
    ignored_poison: Option<Register>,
}

fn reg(bank: Bank, field: u8) -> Register {
    Register::new(
        bank,
        match bank {
            SCALAR => 32 + field,
            VECTOR => 16 + field,
            PRED => 8 + field,
            _ => panic!("unexpected register-only test bank"),
        },
    )
}

fn physical(r: Register) -> Register {
    // The encoded fixture sets RRB=1 and uses non-wrapping rotating indices.
    let rotating = matches!(r.bank, SCALAR | VECTOR) || r.bank == PRED && r.index >= 8;
    Register::new(r.bank, r.index + u8::from(rotating))
}

fn field(bank: Bank, slot: &'static str, index: u8) -> (&'static str, Vec<Register>) {
    (slot, vec![reg(bank, index)])
}

fn a(bank: Bank) -> (&'static str, Vec<Register>) {
    field(
        bank,
        match bank {
            SCALAR => "r[ra]",
            VECTOR => "v[ra]",
            _ => "p[ra]",
        },
        0,
    )
}
fn b(bank: Bank) -> (&'static str, Vec<Register>) {
    field(
        bank,
        match bank {
            SCALAR => "r[rb]",
            VECTOR => "v[rb]",
            _ => "p[rb] except pnot",
        },
        1,
    )
}
fn d(bank: Bank) -> (&'static str, Register) {
    (
        match bank {
            SCALAR => "r[rd]",
            VECTOR => "v[rd]",
            _ => "p[rd]",
        },
        reg(bank, 2),
    )
}

fn instruction(op: Opcode, rd: u8, ra: u8, rb: u8, descriptor: Option<u32>) -> Instruction {
    Instruction::new(op, 2, rd, ra, rb, descriptor.into_iter().collect()).unwrap()
}

fn plain(
    op: Opcode,
    class: u8,
    latency: u8,
    ra: Option<Bank>,
    rb: Option<Bank>,
    dst: Bank,
) -> Case {
    Case {
        inst: instruction(
            op,
            d(dst).1.index,
            ra.map_or(0, |bank| reg(bank, 0).index),
            rb.map_or(0, |bank| reg(bank, 1).index),
            match op {
                Opcode::Extr | Opcode::Dep => Some(0x143),
                Opcode::Sel => Some(2),
                _ => None,
            },
        ),
        class,
        latency,
        reads: ra.map(a).into_iter().chain(rb.map(b)).collect(),
        writes: vec![d(dst)],
        type_mode: None,
        conversion: None,
        ignored_poison: None,
    }
}

fn typed(op: Opcode, latency: u8, ra: Bank, rb: Option<Bank>, dst: Bank, descriptor: u32) -> Case {
    let mut case = Case {
        inst: instruction(
            op,
            d(dst).1.index,
            reg(ra, 0).index,
            rb.map_or(0, |bank| reg(bank, 1).index),
            Some(descriptor),
        ),
        class: 2,
        latency,
        reads: [a(ra)].into_iter().chain(rb.map(b)).collect(),
        writes: vec![d(dst)],
        type_mode: Some(((descriptor & 15) as u8, ((descriptor >> 16) & 15) as u8)),
        conversion: None,
        ignored_poison: None,
    };
    match op {
        Opcode::Fma | Opcode::Vfma | Opcode::VdotbF32 | Opcode::Vdot8I32 => {
            let acc = if descriptor & (1 << 20) != 0 {
                ((descriptor >> 10) & 63) as u8
            } else {
                case.inst.rd
            };
            case.reads.push((
                "old destination or L.c accumulator",
                vec![Register::new(dst, acc)],
            ));
        }
        Opcode::Vsel => case.reads.push(("r[L.c]", vec![reg(SCALAR, 3)])),
        _ => {}
    }
    case
}

fn cases() -> Vec<Case> {
    use Opcode::*;
    let mut cases = Vec::new();
    for (ops, class, latency, ra, rb, dst) in [
        (
            &[
                Add, Sub, And, Or, Xor, Shl, Shr, Sra, Rot, Andn, Min, Max, Minu, Maxu,
            ][..],
            1,
            1,
            Some(SCALAR),
            Some(SCALAR),
            SCALAR,
        ),
        (&[Mul][..], 1, 3, Some(SCALAR), Some(SCALAR), SCALAR),
        (
            &[Mulhu, Mulhs][..],
            1,
            4,
            Some(SCALAR),
            Some(SCALAR),
            SCALAR,
        ),
        (
            &[
                Mov, Addi, Popc, Clz, Ctz, Bswap, Shli, Shri, Srai, Roti, VarintElen,
            ][..],
            1,
            1,
            Some(SCALAR),
            None,
            SCALAR,
        ),
        (&[Movi][..], 1, 1, None, None, SCALAR),
        (&[VarintLen][..], 1, 2, Some(SCALAR), Some(SCALAR), SCALAR),
        (&[Pand, Por][..], 1, 1, Some(PRED), Some(PRED), PRED),
        (&[Pnot][..], 1, 1, Some(PRED), None, PRED),
        (&[Vperm][..], 2, 1, Some(VECTOR), Some(VECTOR), VECTOR),
        (&[Vfindb][..], 2, 1, Some(VECTOR), Some(SCALAR), SCALAR),
        (&[Vcmpeqb][..], 2, 1, Some(VECTOR), Some(VECTOR), SCALAR),
        (
            &[Crc32c, Hmix, Clmul, Clmulh, Pext, Pdep, VarintD][..],
            3,
            2,
            Some(SCALAR),
            Some(SCALAR),
            SCALAR,
        ),
        (&[VarintE][..], 3, 2, Some(SCALAR), None, SCALAR),
        (
            &[Aesenc, Aesenclast, Aesdec, Aesdeclast][..],
            3,
            3,
            Some(VECTOR),
            Some(VECTOR),
            VECTOR,
        ),
        (&[Sha256msg][..], 3, 4, Some(VECTOR), Some(VECTOR), VECTOR),
        (&[Vmatchlen][..], 3, 3, Some(VECTOR), Some(VECTOR), SCALAR),
    ] {
        cases.extend(ops.iter().map(|&op| plain(op, class, latency, ra, rb, dst)));
    }
    let pnot = cases
        .iter_mut()
        .find(|case| case.inst.opcode == Pnot)
        .unwrap();
    pnot.reads.push(("p[rb] except pnot", vec![]));
    let mut sha = plain(Sha256r, 3, 4, Some(VECTOR), None, VECTOR);
    sha.reads.insert(0, field(VECTOR, "v[rd]", 2));
    cases.push(sha);

    for op in [Extr, Dep] {
        let deposit = op == Dep;
        let mut case = plain(
            op,
            1,
            1,
            (!deposit).then_some(SCALAR),
            deposit.then_some(SCALAR),
            SCALAR,
        );
        case.inst = instruction(op, case.inst.rd, case.inst.ra, case.inst.rb, Some(0x143));
        if deposit {
            case.reads.insert(0, field(SCALAR, "r[rd]", 2));
        }
        cases.push(case);
    }
    for selector in [2, 3] {
        let mut case = plain(Sel, 1, 1, Some(SCALAR), Some(SCALAR), SCALAR);
        case.inst = instruction(
            Sel,
            case.inst.rd,
            case.inst.ra,
            case.inst.rb,
            Some(selector),
        );
        case.reads = vec![
            ("p[L.selector]", vec![Register::new(PRED, selector as u8)]),
            (
                "selected r[ra] or r[rb]",
                vec![reg(SCALAR, 0), reg(SCALAR, 1)],
            ),
        ];
        case.ignored_poison = Some(reg(SCALAR, if selector == 2 { 1 } else { 0 }));
        cases.push(case);
    }
    for op in [
        CmpEq, CmpNe, CmpLt, CmpLe, CmpGt, CmpGe, CmpLtu, CmpLeu, CmpGtu, CmpGeu, Tbit,
    ] {
        for mode in 0..=3 {
            let mut case = plain(op, 1, 1, Some(SCALAR), (op != Tbit).then_some(SCALAR), PRED);
            case.inst = instruction(
                op,
                case.inst.rd,
                case.inst.ra,
                if op == Tbit { 33 } else { case.inst.rb },
                (mode != 0).then_some(mode),
            );
            case.writes.push(("p[rd+1]", reg(PRED, 3)));
            if mode >= 2 {
                case.reads.push((
                    if op == Tbit {
                        "old predicate pair in reduction modes"
                    } else {
                        "old predicate pair in and/or modes"
                    },
                    vec![reg(PRED, 2), reg(PRED, 3)],
                ));
            }
            cases.push(case);
        }
    }
    for (ops, types, ra, rb, dst, float_latency, int_latency) in [
        (
            &[Fadd, Fsub, Fmul, Fma][..],
            FLOAT,
            SCALAR,
            Some(SCALAR),
            SCALAR,
            4,
            4,
        ),
        (
            &[Vadd, Vsub, Vmin, Vmax][..],
            ALL,
            VECTOR,
            Some(VECTOR),
            VECTOR,
            4,
            1,
        ),
        (&[Vmul, Vfma][..], ALL, VECTOR, Some(VECTOR), VECTOR, 4, 3),
        (&[Vabs][..], ALL, VECTOR, None, VECTOR, 4, 1),
        (&[Vcmp][..], ALL, VECTOR, Some(VECTOR), SCALAR, 1, 1),
        (&[Vsel][..], ALL, VECTOR, Some(VECTOR), VECTOR, 1, 1),
        (&[Vbcast][..], ALL, SCALAR, None, VECTOR, 1, 1),
        (&[Vext][..], ALL, VECTOR, None, SCALAR, 1, 1),
        (&[VredAdd, VredMax][..], ALL, VECTOR, None, SCALAR, 4, 4),
        (
            &[VdotbF32][..],
            &[1][..],
            VECTOR,
            Some(VECTOR),
            VECTOR,
            4,
            4,
        ),
        (
            &[Vdot8I32][..],
            &[3][..],
            VECTOR,
            Some(VECTOR),
            VECTOR,
            4,
            4,
        ),
        (
            &[Vrcp, Vrsq, Vexp2][..],
            &[1][..],
            VECTOR,
            None,
            VECTOR,
            6,
            6,
        ),
        (
            &[Vand, Vor, Vxor, Vshl, Vshr, Vsra][..],
            INT,
            VECTOR,
            Some(VECTOR),
            VECTOR,
            1,
            1,
        ),
    ] {
        for &op in ops {
            for &ty in types {
                let float = FLOAT.contains(&ty);
                let latency = if float { float_latency } else { int_latency };
                let modes = match op {
                    Vcmp if float => 6,
                    Vcmp => 10,
                    Vdot8I32 => 2,
                    _ => 1,
                };
                for mode in 0..modes {
                    let bits = ty as u32 | (mode << 16);
                    let bits = if op == Vsel {
                        bits | ((reg(SCALAR, 3).index as u32) << 10)
                    } else {
                        bits
                    };
                    cases.push(typed(op, latency, ra, rb, dst, bits));
                    if matches!(op, Fma | Vfma | VdotbF32 | Vdot8I32) {
                        cases.push(typed(
                            op,
                            latency,
                            ra,
                            rb,
                            dst,
                            bits | (1 << 20) | ((reg(dst, 3).index as u32) << 10),
                        ));
                    }
                }
            }
        }
    }
    let mut compact = typed(Vfma, 4, VECTOR, Some(VECTOR), VECTOR, 1);
    compact.inst = instruction(
        Vfma,
        compact.inst.rd,
        compact.inst.ra,
        compact.inst.rb,
        None,
    );
    cases.push(compact);
    for src in 0..10 {
        for dst in 0..10 {
            let mut case = typed(Vcvt, 2, VECTOR, None, VECTOR, src | (dst << 4));
            case.conversion = Some((src as u8, dst as u8));
            cases.push(case);
        }
    }
    cases
}

fn consumer(r: Register) -> String {
    match r.bank {
        SCALAR => format!("{{mov 6,{},0}}", r.index),
        VECTOR => format!("{{vext 6,{},0 [0]}}", r.index),
        PRED => format!("{{(p{}) movi 6,0,1}}", r.index),
        _ => unreachable!(),
    }
}

fn set_poison(bank: &mut BankFacts, register: Register) {
    match register.bank {
        SCALAR => bank.registers.scalar[register.index as usize].poison = true,
        VECTOR => bank.registers.vector[register.index as usize].poison = true,
        _ => unreachable!(),
    }
}

fn is_poisoned(bank: &BankFacts, register: Register) -> bool {
    match register.bank {
        SCALAR => bank.registers.scalar[register.index as usize].poison,
        VECTOR => bank.registers.vector[register.index as usize].poison,
        _ => unreachable!(),
    }
}

fn comparison_result(op: Opcode, a: u64, b: u64, bit: u8) -> bool {
    use Opcode::*;
    match op {
        CmpEq => a == b,
        CmpNe => a != b,
        CmpLt => (a as i64) < b as i64,
        CmpLe => (a as i64) <= b as i64,
        CmpGt => (a as i64) > b as i64,
        CmpGe => (a as i64) >= b as i64,
        CmpLtu => a < b,
        CmpLeu => a <= b,
        CmpGtu => a > b,
        CmpGeu => a >= b,
        Tbit => a & (1 << bit) != 0,
        _ => unreachable!(),
    }
}

fn check_comparison(
    case: &Case,
    bundle: &crate::v1::Bundle,
    before: &BankFacts,
    inputs: &AnalysisInputs<'_>,
    env: &Environment<'_>,
    mode: u8,
) {
    use super::model::Value;
    let ra = physical(reg(SCALAR, 0));
    let rb = physical(reg(SCALAR, 1));
    let pair = [physical(reg(PRED, 2)), physical(reg(PRED, 3))];
    for (a, b) in [(0, 0), (u64::MAX, 1), (1, u64::MAX), (1 << 33, 0)] {
        for old_mask in 0..4 {
            let mut input = before.clone();
            input.registers.scalar[ra.index as usize] = Value::constant(a);
            input.registers.scalar[rb.index as usize] = Value::constant(b);
            for (index, register) in pair.iter().enumerate() {
                input.forget_predicate(register.index);
                input.registers.predicates[register.index as usize].truth =
                    1 << (old_mask >> index & 1);
            }
            let truth = comparison_result(case.inst.opcode, a, b, case.inst.rb);
            let expected = [truth, !truth];
            let (edges, _) = transfer::issue(bundle, &input, inputs.program(), env).unwrap();
            assert_eq!(edges.len(), 1);
            for (index, (register, contribution)) in pair.iter().zip(expected).enumerate() {
                let old = old_mask & (1 << index) != 0;
                let result = match mode {
                    2 => old && contribution,
                    3 => old || contribution,
                    _ => contribution,
                };
                assert_eq!(
                    edges[0].state.registers.predicates[register.index as usize].truth,
                    1 << u8::from(result),
                    "{:?} mode {mode} old pair {old_mask} inputs {a} {b}",
                    case.inst.opcode,
                );
            }
            // Possible poison must retain the all-zero result alternative.
            input.registers.scalar[ra.index as usize].poison = true;
            let (edges, _) = transfer::issue(bundle, &input, inputs.program(), env).unwrap();
            assert!(!edges.is_empty());
            assert!(edges.iter().all(|edge| pair.iter().all(|register| {
                edge.state.registers.predicates[register.index as usize].truth & 1 != 0
            })));
        }
    }
}

fn exercise(case: &Case, profile: &MachineProfile) -> (Vec<u32>, usize) {
    let encoded = case.inst.encode(true).unwrap();
    assert_eq!((encoded[0] >> 28) & 7, case.class as u32, "{:?}", case.inst);
    let inst = decode(&encoded).unwrap().remove(0).instructions.remove(0);
    let reads: BTreeSet<_> = case
        .reads
        .iter()
        .flat_map(|(_, rs)| rs.iter().copied())
        .collect();
    let mut expected_reads = reads.clone();
    expected_reads.insert(Register::new(PRED, 2));
    expected_reads.insert(Register::new(Bank::Rrb, 0));
    let access = inst.accesses();
    assert_eq!(
        access
            .iter()
            .filter_map(|a| match a {
                Access::Read(r) => Some(*r),
                _ => None,
            })
            .collect::<BTreeSet<_>>(),
        expected_reads,
        "{:?}",
        case.inst
    );
    assert_eq!(
        access
            .iter()
            .filter_map(|a| match a {
                Access::Write(d) => Some((d.register, d.visibility)),
                _ => None,
            })
            .collect::<Vec<_>>(),
        case.writes
            .iter()
            .map(|(_, r)| (*r, Visibility::Fixed(case.latency)))
            .collect::<Vec<_>>()
    );

    let capacity = if case.class == 3 { 1 } else { 2 };
    let slots = |count| {
        (0..count)
            .flat_map(|n| case.inst.encode(n + 1 == count).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        decode(&slots(capacity)).unwrap()[0].instructions.len(),
        capacity
    );
    assert!(
        decode(&slots(capacity + 1))
            .unwrap_err()
            .contains("slot capacity")
    );

    let op = assembly::disassemble(&encoded, Default::default()).unwrap();
    let delay = |cycles| {
        if cycles == 0 {
            String::new()
        } else {
            format!("{{nop.n 0,0,{cycles}}}\n")
        }
    };
    let prefix = "{movi 1,0,1}\n{mov.rs 4,1,0}\n{cmp.eq 2,0,0}\n";
    let reader = consumer(case.writes[0].1);
    let program = |cycles| format!("{prefix}{op}\n{}{reader}\n{{halt 0,0,0}}", delay(cycles));
    let image = fixture::state_model_image(&program(case.latency - 1), 0, false, 5);
    let inputs = AnalysisInputs::new(&image, profile).unwrap();
    let options = VerificationOptions::default();
    let mut budget = Budget::new(&options).unwrap();
    let mut names = Names::default();
    let certificate =
        infer(&inputs, &mut budget, &mut names).unwrap_or_else(|e| panic!("{op}: {e}"));
    let checked = checker::check(&certificate, &inputs, &mut budget, &mut names).unwrap();
    let pc = 3;
    let state = checked
        .joint()
        .find(|s| kernel::issuing_context(s, &inputs) == Some(ID) && s.contexts[&ID].pc == pc)
        .unwrap();
    let before = &state.contexts[&ID].bank;
    assert_eq!(before.registers.rrb, 1);
    assert_eq!(before.registers.predicates[2].truth, 2);
    assert!(before.registers.ready.is_empty());
    let bundle = &inputs.program().bundles()[&pc];
    let edges = kernel::successors(state, &inputs, &mut names, budget.working_limit).unwrap();
    assert_eq!(edges.len(), 1, "{op}");
    let after = &edges
        .iter()
        .find(|e| {
            e.actor == Some(ID)
                && e.issue_pc == Some(pc)
                && e.state.contexts[&ID].suspended.is_none()
        })
        .unwrap()
        .state;
    let bank = &after.contexts[&ID].bank;
    let destinations: BTreeMap<_, _> = case
        .writes
        .iter()
        .map(|(_, r)| (physical(*r), case.latency))
        .collect();
    assert_eq!(bank.registers.ready, destinations, "{op}");
    let mut expected_ports = before.registers.ports;
    let port = |r: Register| match r.bank {
        SCALAR => 0,
        VECTOR => 1,
        PRED => 2,
        _ => unreachable!(),
    };
    for (&r, &latency) in &destinations {
        expected_ports[port(r)][latency as usize] += 1;
        let mut forged = after.clone();
        forged
            .contexts
            .get_mut(&ID)
            .unwrap()
            .bank
            .registers
            .ready
            .remove(&r);
        assert!(
            checker::test_inclusion(after, &forged).is_err(),
            "{op}: missing pending destination"
        );
        let mut forged = after.clone();
        forged.contexts.get_mut(&ID).unwrap().bank.registers.ports[port(r)][latency as usize] -= 1;
        assert!(
            checker::test_inclusion(after, &forged).is_err(),
            "{op}: missing reservation"
        );
    }
    assert_eq!(bank.registers.ports, expected_ports, "{op}");

    let env = Environment {
        code_regions: None,
        local_words: None,
        context: ID,
        deployment: inputs.deployment(),
        profile,
        proofs: inputs.proofs(),
        ownership: None,
        control_reads: None,
    };
    if let crate::v1::Descriptor::Compare(mode) = case.inst.descriptor {
        check_comparison(case, bundle, before, &inputs, &env, mode);
    }
    // Full already-reserved reference-profile calendar entries must reject the
    // extra write even though all operands are visible.
    for r in destinations.keys() {
        let mut busy = before.clone();
        busy.registers.ports[port(*r)][case.latency as usize] = [9, 5, 8][port(*r)];
        assert_eq!(
            transfer::audit(bundle, &busy, inputs.program(), &env)
                .unwrap_err()
                .obligation,
            "writeback",
            "{op}"
        );
    }
    for r in expected_reads.iter().copied() {
        let mut pending = before.clone();
        pending.registers.ready.insert(physical(r), 1);
        assert!(
            transfer::audit(bundle, &pending, inputs.program(), &env)
                .unwrap_err()
                .obligation
                .contains("readiness"),
            "{op}: unreadable {r:?}"
        );
    }
    for r in destinations
        .keys()
        .filter(|r| !reads.iter().any(|read| physical(*read) == **r))
    {
        let mut pending = before.clone();
        pending.registers.ready.insert(*r, 1);
        assert_eq!(
            transfer::audit(bundle, &pending, inputs.program(), &env)
                .unwrap_err()
                .obligation,
            "write ordering",
            "{op}"
        );
    }
    for r in reads
        .iter()
        .copied()
        .filter(|r| matches!(r.bank, SCALAR | VECTOR))
    {
        if destinations.keys().all(|d| d.bank == PRED) {
            break;
        }
        let mut poisoned = before.clone();
        set_poison(&mut poisoned, physical(r));
        let (edges, _) = transfer::issue(bundle, &poisoned, inputs.program(), &env).unwrap();
        assert!(!edges.is_empty());
        for d in destinations.keys() {
            assert!(
                edges
                    .iter()
                    .all(|e| is_poisoned(&e.state, *d) == (case.ignored_poison != Some(r))),
                "{op}: poison from {r:?}"
            );
        }
    }
    let mut inactive = before.clone();
    inactive.forget_predicate(2);
    inactive.registers.predicates[2].truth = 1;
    let (edges, _) = transfer::issue(bundle, &inactive, inputs.program(), &env).unwrap();
    assert!(!edges.is_empty());
    let unc = matches!(case.inst.descriptor, crate::v1::Descriptor::Compare(1));
    for edge in edges {
        if unc {
            assert_eq!(edge.state.registers.ready, destinations);
            for r in destinations.keys() {
                assert_eq!(edge.state.registers.predicates[r.index as usize].truth, 1);
            }
        } else {
            assert!(edge.state.registers.ready.is_empty());
            assert_eq!(edge.state.registers.ports, before.registers.ports);
        }
    }

    if case.latency > 1 {
        let early = fixture::state_model_image(&program(case.latency - 2), 0, false, 5);
        let error = analyze_v1(&early, profile, &options).expect_err("early reader accepted");
        assert!(error.obligation.contains("readiness"), "{op}: {error}");
    }
    check_cycle_writebacks(&inputs, pc, &destinations, case.latency);
    (encoded, pc)
}

fn check_cycle_writebacks(
    inputs: &AnalysisInputs<'_>,
    pc: usize,
    destinations: &BTreeMap<Register, u8>,
    latency: u8,
) {
    use crate::v1::{
        cycle::CycleSimulator,
        execution::{ExecutionStop, TraceKind},
        install::Installer,
    };
    let approval = verify_v1(inputs, &Default::default()).unwrap();
    let consumer = *inputs
        .program()
        .bundles()
        .range((std::ops::Bound::Excluded(pc), std::ops::Bound::Unbounded))
        .nth(usize::from(latency > 1))
        .unwrap()
        .0;
    let mut loader = Installer::new(CycleSimulator::default()).unwrap();
    let image = loader.activate(approval).unwrap();
    let mut issue = None;
    let mut read = None;
    let mut writes = BTreeMap::new();
    let stop = loader
        .backend_mut()
        .run(&image, 50, |record| match &record.event {
            TraceKind::Issue { pc: at } if *at == pc => issue = Some(record.cycle),
            TraceKind::Issue { pc: at } if *at == consumer => read = Some(record.cycle),
            TraceKind::Writeback(w)
                if issue.is_some() && destinations.contains_key(&w.destination) =>
            {
                assert!(writes.insert(w.destination, record.cycle).is_none());
            }
            _ => {}
        })
        .unwrap();
    assert_eq!(stop, ExecutionStop::Halted, "PC {pc}");
    let issue = issue.unwrap();
    assert_eq!(read, Some(issue + u128::from(latency)));
    for (&destination, &offset) in destinations {
        assert_eq!(
            writes.get(&destination),
            Some(&(issue + u128::from(offset)))
        );
    }
}

#[test]
fn independently_expected_register_effects_pass_encoded_and_adversarial_cases() {
    use fixture::{a, n, o, s};
    let profile = MachineProfile::reference();
    let mut evidence: BTreeMap<&str, Vec<Json>> = BTreeMap::new();
    for case in cases() {
        let name = case.inst.opcode.spec().name;
        let (encoded, pc) = exercise(&case, &profile);
        let mut record = vec![
            (
                "encoded_words",
                a(encoded.into_iter().map(|w| n(w as u64)).collect()),
            ),
            ("issue_pc", n(pc as u64)),
            ("class", n(case.class as u64)),
            ("latency", n(case.latency as u64)),
            (
                "reads",
                a(case
                    .reads
                    .iter()
                    .map(|(label, regs)| {
                        o(vec![
                            ("effect", s(label)),
                            (
                                "physical",
                                a(regs
                                    .iter()
                                    .map(|r| s(&format!("{:?}", physical(*r))))
                                    .collect()),
                            ),
                        ])
                    })
                    .collect()),
            ),
            (
                "writes",
                a(case
                    .writes
                    .iter()
                    .map(|(label, r)| {
                        o(vec![
                            ("effect", s(label)),
                            ("physical", s(&format!("{:?}", physical(*r)))),
                        ])
                    })
                    .collect()),
            ),
        ];
        if let Some((ty, mode)) = case.type_mode {
            record.extend([
                ("type", s(TYPE_NAMES[ty as usize])),
                ("mode", n(mode as u64)),
            ]);
        }
        if let Some((src, dst)) = case.conversion {
            record.extend([
                ("source_type", s(TYPE_NAMES[src as usize])),
                ("destination_type", s(TYPE_NAMES[dst as usize])),
            ]);
        }
        evidence.entry(name).or_default().push(o(record));
    }
    let count: usize = evidence.values().map(Vec::len).sum();
    let opcodes = evidence.len();
    let report = o(vec![
        ("format", n(1)),
        ("catalog_sha256", s(&hex(&catalog::CATALOG_SHA256))),
        (
            "opcodes",
            Json::Object(
                evidence
                    .into_iter()
                    .map(|(op, cases)| (op.to_string(), a(cases)))
                    .collect(),
            ),
        ),
    ])
    .canonical();
    std::fs::create_dir_all("build").unwrap();
    std::fs::write("build/v1-register-effect-report.json", &report).unwrap();
    println!(
        "V1_REGISTER_EFFECT_AUDIT opcodes={opcodes} cases={count} sha256={}",
        hex(&sha256(&report))
    );
}
