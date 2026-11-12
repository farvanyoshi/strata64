//! Independent expectations for ordinary scalar and contiguous vector memory.
use super::{
    analysis::{Budget, infer},
    checker,
    inputs::AnalysisInputs,
    kernel,
    model::Space,
    request::Names,
    tests::fixture,
    *,
};
use crate::v1::{
    Access, Bank, Instruction, Opcode, Register, assembly, catalog, decode,
    deployment::ContextId,
    diagnostic::Cause,
    effects::Visibility,
    metadata::{Json, hex, sha256},
    profile::MachineProfile,
};
use std::collections::{BTreeMap, BTreeSet};

const ID: ContextId = ContextId { core: 0, thread: 0 };
const BASE: Register = Register {
    bank: Bank::Scalar,
    index: 32,
};
const BASE_PHYS: Register = Register {
    bank: Bank::Scalar,
    index: 33,
};
const ADDRESS: u64 = 128;
const DATA: u64 = u64::MAX - 2;

#[derive(Clone, Copy)]
struct Operation {
    opcode: Opcode,
    width: u64,
    store: bool,
    signed: bool,
    vector: bool,
}
impl Operation {
    fn data(self) -> Register {
        if self.vector {
            Register::new(Bank::Vector, 16)
        } else {
            Register::new(Bank::Scalar, 34)
        }
    }
    fn data_physical(self) -> Register {
        let data = self.data();
        Register::new(data.bank, data.index + 1)
    }
    fn latency(self) -> u8 {
        if self.store { 1 } else { 3 }
    }
    fn instruction(self, guard: u8, form: Form) -> Instruction {
        let (rb, extensions) = match form {
            Form::Direct => (0, vec![]),
            Form::Compact(n) => ((n as u8) & 63, vec![]),
            Form::Post(n) => (0, vec![0x10000 | n as u16 as u32]),
            Form::Offset(n) => (0, vec![0, n as u32 & 0xfffffff]),
        };
        Instruction::new(
            self.opcode,
            guard,
            self.data().index,
            BASE.index,
            rb,
            extensions,
        )
        .unwrap()
    }
}
#[derive(Clone, Copy)]
enum Form {
    Direct,
    Compact(i8),
    Post(i16),
    Offset(i32),
}
impl Form {
    fn increment(self, width: u64) -> Option<i64> {
        match self {
            Self::Compact(n) => Some(i64::from(n) * width as i64),
            Self::Post(n) => Some(i64::from(n)),
            _ => None,
        }
    }
    fn base(self) -> u64 {
        match self {
            Self::Offset(n) => ADDRESS.wrapping_add_signed(-i64::from(n)),
            _ => ADDRESS,
        }
    }
}

fn initialize(base: u64) -> String {
    format!(
        "{{movi 1,0,1}}\n{{mov.rs 4,1,0}}\n{{cmp.eq 2,0,0}}\n\
         {{movi 2,0,0 [2]}}\n{{movi 34,0,61}}\n{{st.lsd 34,2,0}}\n\
         {{movi 32,0,{} [{},{}]}}\n",
        base & 63,
        (base >> 6) & 0xfffffff,
        base >> 34,
    )
}
fn consumer(r: Register) -> String {
    match r.bank {
        Bank::Scalar => format!("{{mov 6,{},0}}\n", r.index),
        Bank::Vector => format!("{{vext 6,{},0 [0]}}\n", r.index),
        _ => unreachable!(),
    }
}
fn spell(encoded: &[u32]) -> String {
    let listing = assembly::disassemble(encoded, Default::default()).unwrap();
    let line = listing.lines().find(|line| line.starts_with('{')).unwrap();
    line.split_once("//").unwrap().0.trim().into()
}
pub(super) fn check_issue(
    source: &str,
    pc: usize,
    profile: &MachineProfile,
    inspect: impl FnOnce(&[kernel::Transition]),
) {
    let image = fixture::state_model_image(source, 0, false, 5);
    check_image_issue(&AnalysisInputs::new(&image, profile).unwrap(), pc, inspect);
}

pub(super) fn check_image_issue(
    inputs: &AnalysisInputs<'_>,
    pc: usize,
    inspect: impl FnOnce(&[kernel::Transition]),
) {
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let certificate = infer(inputs, &mut budget, &mut names).unwrap_or_else(|e| panic!("{e}"));
    let checked = checker::check(&certificate, inputs, &mut budget, &mut names).unwrap();
    let state = checked
        .joint()
        .find(|state| {
            state.contexts[&ID].pc == pc && kernel::issuing_context(state, inputs) == Some(ID)
        })
        .expect("checked issue");
    let edges = kernel::successors(state, inputs, &mut names, budget.working_limit).unwrap();
    inspect(&edges);
}
fn audit_case(op: Operation, form: Form, profile: &MachineProfile) -> Json {
    use fixture::{a, n, o, s};
    let inst = op.instruction(2, form);
    let encoded = inst.encode(true).unwrap();
    let bundle = spell(&encoded);
    let decoded = &decode(&encoded).unwrap()[0].instructions[0];
    let post = form.increment(op.width);
    let mut reads = BTreeSet::from([
        BASE,
        Register::new(Bank::Predicate, 2),
        Register::new(Bank::Rrb, 0),
    ]);
    let mut writes = BTreeMap::new();
    let mut pending = BTreeMap::new();
    if op.store {
        reads.insert(op.data());
    } else {
        writes.insert(op.data(), Visibility::Fixed(3));
        pending.insert(op.data_physical(), 3);
    }
    if post.is_some() {
        writes.insert(BASE, Visibility::Fixed(1));
        pending.insert(BASE_PHYS, 1);
    }
    let actual = decoded.accesses();
    assert_eq!(
        actual
            .iter()
            .filter_map(|a| match a {
                Access::Read(r) => Some(*r),
                _ => None,
            })
            .collect::<BTreeSet<_>>(),
        reads,
        "{bundle}"
    );
    assert_eq!(
        actual
            .iter()
            .filter_map(|a| match a {
                Access::Write(d) => Some((d.register, d.visibility)),
                _ => None,
            })
            .collect::<BTreeMap<_, _>>(),
        writes,
        "{bundle}"
    );

    let prefix = initialize(form.base());
    let pc = assembly::assemble(&prefix, Default::default())
        .unwrap()
        .len();
    let delay = if post.is_some() {
        consumer(BASE)
    } else {
        "{nop.n 0,0,1}\n".into()
    };
    let tail = if op.store {
        "{halt 0,0,0}".into()
    } else {
        consumer(op.data()) + "{halt 0,0,0}"
    };
    let schedule = format!("{prefix}{bundle}\n{delay}{{nop.n 0,0,1}}\n{tail}");
    check_issue(&schedule, pc, profile, |edges| {
        assert_eq!(edges.len(), 1, "{bundle}");
        let edge = &edges[0];
        assert_eq!(edge.actor, Some(ID));
        assert_eq!(edge.issue_pc, Some(pc));
        let c = &edge.state.contexts[&ID];
        assert!(c.suspended.is_none());
        assert_eq!(c.bank.registers.ready, pending, "{bundle}");
        let expected = post.map_or(form.base(), |inc| form.base().wrapping_add_signed(inc));
        assert_eq!(c.bank.r(32).range.singleton(), Some(expected), "{bundle}");
        assert_eq!(edge.evidence.accesses.len(), 1, "{bundle}");
        let (access_pc, syllable, f) = &edge.evidence.accesses[0];
        assert_eq!((*access_pc, *syllable), (pc, pc));
        assert_eq!(
            (f.space, f.starts.singleton(), f.bytes, f.write),
            (Space::Local(0), Some(ADDRESS), op.width, op.store)
        );
        assert!(
            edge.evidence
                .dynamic
                .iter()
                .any(|d| { d.kind == DynamicCheckKind::LocalBoundsAlignment && d.pc == pc })
        );
        if op.store {
            let local = &edge.state.cores[0];
            assert!(!local.words.contains_key(&ADDRESS), "{bundle}");
            assert_eq!(
                local.pending_words.get(&ADDRESS).copied(),
                (!op.vector && op.width == 8).then_some(DATA),
                "{bundle}"
            );
        } else if !op.vector {
            let bits = op.width * 8;
            let value = if op.signed {
                DATA
            } else {
                DATA & (u64::MAX >> (64 - bits))
            };
            assert_eq!(
                c.bank.r(op.data().index).range.singleton(),
                Some(value),
                "{bundle}"
            );
        }
        let mut expected_ports = [[0; 17]; 7];
        expected_ports[0][0] = 1; // The preceding movi published the base this cycle.
        for (r, latency) in &pending {
            let port = usize::from(r.bank == Bank::Vector);
            expected_ports[port][*latency as usize] += 1;
            let mut forged = edge.state.clone();
            forged
                .contexts
                .get_mut(&ID)
                .unwrap()
                .bank
                .registers
                .ready
                .remove(r);
            assert!(
                checker::test_inclusion(&edge.state, &forged).is_err(),
                "{bundle}"
            );
            let mut forged = edge.state.clone();
            forged.contexts.get_mut(&ID).unwrap().bank.registers.ports[port][*latency as usize] -=
                1;
            assert!(
                checker::test_inclusion(&edge.state, &forged).is_err(),
                "{bundle}"
            );
        }
        assert_eq!(c.bank.registers.ports, expected_ports, "{bundle}");
    });

    if !op.store {
        let early = format!("{prefix}{bundle}\n{delay}{tail}");
        let image = fixture::state_model_image(&early, 0, false, 5);
        assert_eq!(
            analyze_v1(&image, profile, &Default::default())
                .unwrap_err()
                .obligation,
            "register readiness",
            "{bundle}"
        );
    }
    let code = a(encoded.into_iter().map(|w| n(w as u64)).collect());
    o(vec![
        ("encoded_words", code),
        ("issue_pc", n(pc as u64)),
        ("width", n(op.width)),
        ("latency", n(u64::from(op.latency()))),
        ("post", Json::Bool(post.is_some())),
        ("write", Json::Bool(op.store)),
        (
            "form",
            s(match form {
                Form::Direct => "direct",
                Form::Compact(_) => "compact-post",
                Form::Post(_) => "extended-post",
                Form::Offset(_) => "offset",
            }),
        ),
    ])
}

fn adverse_cases(op: Operation, profile: &MachineProfile) {
    let post = Form::Post(0);
    let prefix = initialize(ADDRESS);
    let pc = assembly::assemble(&prefix, Default::default())
        .unwrap()
        .len();
    let bundle = |guard| spell(&op.instruction(guard, post).encode(true).unwrap());
    let inactive = format!("{prefix}{}\n{{halt 0,0,0}}", bundle(3));
    check_issue(&inactive, pc, profile, |edges| {
        assert_eq!(edges.len(), 1);
        let edge = &edges[0];
        assert!(edge.evidence.accesses.is_empty());
        assert!(edge.state.contexts[&ID].bank.registers.ready.is_empty());
        assert_eq!(edge.state.cores[0].words.get(&ADDRESS), Some(&DATA));
    });

    let conflict = format!(
        "{prefix}{{st.lsb 0,32,0;{}}}\n{{halt 0,0,0}}",
        bundle(2)
            .trim()
            .trim_start_matches('{')
            .trim_end_matches('}')
    );
    let fault_only = |edges: &[kernel::Transition]| {
        assert_eq!(edges.len(), 1);
        let edge = &edges[0];
        let saved = edge.state.contexts[&ID]
            .suspended
            .as_ref()
            .expect("Data cancellation");
        assert_eq!(saved.cause, Cause::Data);
        assert_eq!(saved.pc, pc);
        assert!(saved.bank.registers.ready.is_empty());
        assert_eq!(edge.state.cores[0].words.get(&ADDRESS), Some(&DATA));
        assert!(edge.state.cores[0].pending_words.is_empty());
    };
    check_issue(&conflict, pc, profile, fault_only);
    let invalid_base = if op.width > 1 {
        ADDRESS + 1
    } else {
        profile.local_bytes
    };
    let invalid = format!("{}{}\n{{halt 0,0,0}}", initialize(invalid_base), bundle(2));
    check_issue(&invalid, pc, profile, fault_only);

    let post_writer = format!(
        "{prefix}{{{};movi 32,0,0}}\n{{halt 0,0,0}}",
        bundle(2).trim_start_matches('{').trim_end_matches('}')
    );
    let image = fixture::state_model_image(&post_writer, 0, false, 5);
    assert_eq!(
        analyze_v1(&image, profile, &Default::default())
            .unwrap_err()
            .obligation,
        "bundle destinations"
    );

    if !op.store && !op.vector {
        assert!(Instruction::new(op.opcode, 2, 32, 32, 1, vec![]).is_err());
        assert!(Instruction::new(op.opcode, 2, 32, 32, 0, vec![0x10000]).is_err());
    }
    let full = |count| {
        (0..count)
            .flat_map(|n| {
                op.instruction(2, Form::Direct)
                    .encode(n + 1 == count)
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert!(decode(&full(2)).is_ok());
    assert!(decode(&full(3)).unwrap_err().contains("slot capacity"));
}

#[test]
fn ordinary_memory_effects_match_encoded_footprints_and_visibility() {
    use Opcode::*;
    use fixture::{a, n, o, s};
    let profile = MachineProfile::reference();
    let mut evidence = BTreeMap::new();
    for (opcode, width, store, signed, vector) in [
        (LdLsb, 1, false, true, false),
        (LdLsbU, 1, false, false, false),
        (LdLsh, 2, false, true, false),
        (LdLshU, 2, false, false, false),
        (LdLsw, 4, false, true, false),
        (LdLswU, 4, false, false, false),
        (LdLsd, 8, false, false, false),
        (StLsb, 1, true, false, false),
        (StLsh, 2, true, false, false),
        (StLsw, 4, true, false, false),
        (StLsd, 8, true, false, false),
        (Vld, 32, false, false, true),
        (Vst, 32, true, false, true),
    ] {
        let op = Operation {
            opcode,
            width,
            store,
            signed,
            vector,
        };
        let cases = [
            Form::Direct,
            Form::Compact(31),
            Form::Compact(-32),
            Form::Post(32767),
            Form::Post(-32768),
            Form::Post(0),
            Form::Offset(32),
            Form::Offset(-32),
        ];
        let records = cases
            .into_iter()
            .map(|form| audit_case(op, form, &profile))
            .collect();
        adverse_cases(op, &profile);
        evidence.insert(opcode.spec().name.into(), a(records));
    }
    let count: usize = evidence
        .values()
        .map(|e| match e {
            Json::Array(a) => a.len(),
            _ => unreachable!(),
        })
        .sum();
    let opcodes = evidence.len();
    let report = o(vec![
        ("format", n(1)),
        ("catalog_sha256", s(&hex(&catalog::CATALOG_SHA256))),
        ("opcodes", Json::Object(evidence)),
    ])
    .canonical();
    std::fs::create_dir_all("build").unwrap();
    std::fs::write("build/v1-local-memory-effect-report.json", &report).unwrap();
    println!(
        "V1_LOCAL_MEMORY_EFFECT_AUDIT opcodes={opcodes} cases={count} sha256={}",
        hex(&sha256(&report))
    );
}
