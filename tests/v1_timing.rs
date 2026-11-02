use strata64::v1::{
    Instruction, Opcode,
    metadata::{Json, parse_json},
    profile::MachineProfile,
    structure::ProgramStructure,
    timing,
};
fn i(op: Opcode, rd: u8, ra: u8, rb: u8) -> Instruction {
    Instruction::new(op, 0, rd, ra, rb, vec![]).unwrap()
}
fn nop(n: u8) -> Instruction {
    i(Opcode::NopN, 0, 0, n)
}
fn halt() -> Instruction {
    i(Opcode::Halt, 0, 0, 0)
}
fn bundles(bs: &[Vec<Instruction>]) -> Vec<u32> {
    let mut w = vec![];
    for b in bs {
        for (n, i) in b.iter().enumerate() {
            w.extend(i.encode(n + 1 == b.len()).unwrap());
        }
    }
    w
}
fn check(bs: &[Vec<Instruction>], period: u8) -> strata64::Result<timing::TimingAnalysis> {
    let p = MachineProfile::reference();
    let s = ProgramStructure::analyze(&[(0, bundles(bs))], &[0], &p)?;
    timing::analyze(&s, &p, period)
}
#[test]
fn scalar_vector_and_post_destinations_have_separate_readiness() {
    for (op, lat) in [
        (Opcode::Mul, 3),
        (Opcode::Mulhu, 4),
        (Opcode::LdLsd, 3),
        (Opcode::Hmix, 2),
    ] {
        let producer = if op == Opcode::LdLsd {
            i(op, 5, 1, 0)
        } else {
            i(op, 5, 1, 2)
        };
        let mut valid = vec![
            vec![producer.clone()],
            vec![nop(lat - 1)],
            vec![i(Opcode::Mov, 6, 5, 0)],
            vec![halt()],
        ];
        assert!(check(&valid, 1).is_ok(), "{op:?}");
        if lat == 2 {
            valid.remove(1);
        } else {
            valid[1] = vec![nop(lat - 2)];
        }
        assert!(check(&valid, 1).is_err(), "{op:?}");
    }
    let load = Instruction::new(Opcode::Vld, 0, 16, 2, 1, vec![]).unwrap();
    let add = Instruction::new(Opcode::Vadd, 0, 17, 16, 16, vec![3]).unwrap();
    assert!(
        check(
            &[
                vec![load.clone()],
                vec![i(Opcode::Mov, 5, 2, 0)],
                vec![nop(1)],
                vec![add.clone()],
                vec![halt()]
            ],
            1
        )
        .is_ok()
    );
    assert!(check(&[vec![load], vec![add], vec![halt()]], 1).is_err());
}
#[test]
fn writeback_conflicts_and_pending_reuse_are_rejected() {
    let mut j = parse_json(include_bytes!("../isa/v1/reference-profile.json")).unwrap();
    if let Json::Object(ref mut o) = j
        && let Json::Object(p) = o.get_mut("writeback_ports").unwrap()
    {
        p.insert("scalar".into(), Json::Number(1));
    }
    let p = MachineProfile::parse(&j.canonical()).unwrap();
    let bs = vec![
        vec![i(Opcode::Mul, 5, 1, 2)],
        vec![nop(1)],
        vec![i(Opcode::Movi, 6, 0, 1)],
        vec![nop(2)],
        vec![halt()],
    ];
    let s = ProgramStructure::analyze(&[(0, bundles(&bs))], &[0], &p).unwrap();
    assert!(
        timing::analyze(&s, &p, 1)
            .unwrap_err()
            .contains("writeback")
    );
    assert!(
        check(
            &[
                vec![i(Opcode::Mul, 5, 1, 2)],
                vec![i(Opcode::Movi, 5, 0, 0)],
                vec![nop(3)],
                vec![halt()]
            ],
            1
        )
        .unwrap_err()
        .contains("reused")
    );
}
#[test]
fn predicates_require_real_provenance_and_reductions_are_explicit() {
    let mut a = i(Opcode::Mov, 5, 1, 0);
    a.guard = 2;
    let mut b = i(Opcode::Mov, 5, 2, 0);
    b.guard = 3;
    // p2=p3=0 at reset: first destroy that known-false proof independently.
    let p2 = i(Opcode::Por, 2, 0, 0);
    let p3 = i(Opcode::Por, 3, 0, 0);
    assert!(check(&[vec![p2, p3], vec![a.clone(), b.clone()], vec![halt()]], 1).is_err());
    let cmp = i(Opcode::CmpEq, 2, 1, 2);
    assert!(
        check(
            &[vec![cmp.clone()], vec![a.clone(), b.clone()], vec![halt()]],
            1
        )
        .is_ok()
    );
    let and = Instruction::new(Opcode::CmpLt, 0, 2, 1, 2, vec![2]).unwrap();
    let or = Instruction::new(Opcode::CmpLt, 0, 2, 1, 2, vec![3]).unwrap();
    assert!(check(&[vec![and.clone(), and.clone()], vec![halt()]], 1).is_ok());
    assert!(check(&[vec![and, or.clone()], vec![halt()]], 1).is_err());
    assert!(
        check(
            &[vec![cmp], vec![or.clone(), or], vec![a, b], vec![halt()]],
            1
        )
        .is_err()
    );
    let mut unc = Instruction::new(Opcode::CmpEq, 2, 2, 1, 2, vec![1]).unwrap();
    unc.guard = 2;
    assert!(check(&[vec![unc, i(Opcode::Pnot, 2, 1, 0)], vec![halt()]], 1).is_err());
}
#[test]
fn rotation_tracks_physical_writes_and_predicate_relations() {
    // Two trips rotate once; the first r32 result becomes r33. It is still in flight.
    let setup = vec![
        vec![i(Opcode::Movi, 8, 0, 1)],
        vec![i(Opcode::LoopSet, 0, 8, 0)],
    ];
    let mut good = setup.clone();
    good.extend([
        vec![i(Opcode::Mul, 32, 1, 2), i(Opcode::BrCtop, 63, 63, 62)],
        vec![nop(1)],
        vec![i(Opcode::Mov, 5, 33, 0)],
        vec![nop(1)],
        vec![halt()],
    ]);
    assert!(check(&good, 1).is_ok());
    let mut bad = good;
    bad.remove(3);
    assert!(check(&bad, 1).is_err());
    let mut a = i(Opcode::Mov, 5, 1, 0);
    a.guard = 9;
    let mut b = i(Opcode::Mov, 5, 2, 0);
    b.guard = 10;
    let mut shifted = setup;
    shifted.extend([
        vec![i(Opcode::CmpEq, 8, 1, 2)],
        vec![i(Opcode::BrCtop, 63, 63, 63)],
        vec![a, b],
        vec![halt()],
    ]);
    let result = check(&shifted, 1).unwrap();
    assert_eq!(
        result.reachable_mappings[&4]
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [63]
    );
}
#[test]
fn quiet_indirect_entries_and_native_abi_mapping_checked() {
    let bad = vec![
        vec![i(Opcode::LdLsd, 5, 1, 0), i(Opcode::Bprep, 1, 0, 1)],
        vec![i(Opcode::BrReg, 1, 0, 0)],
        vec![halt()],
    ];
    assert!(check(&bad, 1).unwrap_err().contains("quiet"));
    let bad = vec![
        vec![i(Opcode::Movi, 1, 0, 1)],
        vec![i(Opcode::MovRs, 4, 1, 0)],
        vec![i(Opcode::BrCall, 0, 0, 1)],
        vec![halt()],
        vec![i(Opcode::BrRet, 0, 0, 0)],
    ];
    assert!(check(&bad, 1).unwrap_err().contains("RRB"));
    let good = vec![
        vec![i(Opcode::BrCall, 0, 0, 1)],
        vec![halt()],
        vec![i(Opcode::BrRet, 0, 0, 0)],
    ];
    assert!(check(&good, 1).is_ok());
}
#[test]
fn tags_store_epochs_and_commit_deadline() {
    let good = vec![
        vec![i(Opcode::LdgAsync, 0, 1, 0)],
        vec![i(Opcode::LdgWait, 5, 0, 0)],
        vec![halt()],
    ];
    assert!(check(&good, 1).is_ok());
    let bad = vec![
        vec![i(Opcode::LdgAsync, 0, 1, 0)],
        vec![i(Opcode::LdgAsync, 0, 1, 0)],
        vec![halt()],
    ];
    assert!(check(&bad, 1).unwrap_err().contains("reused"));
    assert!(check(&[vec![i(Opcode::LdgWait, 5, 0, 0)], vec![halt()]], 1).is_err());
    let mut good = vec![vec![i(Opcode::StS, 8, 1, 0)]; 16];
    good.extend([
        vec![i(Opcode::Scommit, 0, 0, 0)],
        vec![nop(15)],
        vec![halt()],
    ]);
    assert!(check(&good, 1).is_ok());
    let mut early = good.clone();
    early[17] = vec![nop(14)];
    assert!(check(&early, 1).is_err());
    let mut overflow = good;
    overflow.insert(0, vec![i(Opcode::StS, 8, 1, 0)]);
    assert!(check(&overflow, 1).unwrap_err().contains("SSB"));
    let mut commit = i(Opcode::Scommit, 0, 0, 0);
    commit.guard = 2;
    let mut abort = i(Opcode::Sabort, 0, 0, 0);
    abort.guard = 3;
    let good = vec![
        vec![i(Opcode::StS, 8, 1, 0)],
        vec![i(Opcode::CmpEq, 2, 1, 2)],
        vec![commit.clone(), abort.clone()],
        vec![nop(15)],
        vec![halt()],
    ];
    assert!(check(&good, 1).is_ok());
    let mut bad = good;
    bad[1] = vec![i(Opcode::Por, 2, 0, 0), i(Opcode::Por, 3, 0, 0)];
    assert!(check(&bad, 1).is_err());
}
#[test]
fn fixed_interleave_uses_core_cycles_and_joins_widen_to_fixed_point() {
    let bs = vec![
        vec![i(Opcode::Mulhu, 5, 1, 2)],
        vec![i(Opcode::Mov, 6, 5, 0)],
        vec![halt()],
    ];
    assert!(check(&bs, 1).is_err());
    assert!(check(&bs, 4).is_ok());
    let looped = vec![
        vec![i(Opcode::Movi, 8, 0, 3)],
        vec![i(Opcode::LcSet, 0, 8, 0)],
        vec![i(Opcode::Addi, 5, 5, 1)],
        vec![i(Opcode::BrCloop, 63, 63, 62)],
        vec![halt()],
    ];
    let r = check(&looped, 1).unwrap();
    assert!(r.visited_states > 5);
    assert!(r.visited_states < 1000);
}

#[test]
fn alternate_single_predicate_writer_cannot_preserve_pair_proof() {
    let mut compare = i(Opcode::CmpEq, 8, 1, 2);
    compare.guard = 2;
    let mut other = i(Opcode::Por, 8, 0, 0);
    other.guard = 3;
    let mut a = i(Opcode::Mov, 5, 1, 0);
    a.guard = 8;
    let mut b = i(Opcode::Mov, 5, 2, 0);
    b.guard = 9;
    let bad = vec![
        vec![i(Opcode::CmpEq, 2, 1, 2)],
        vec![i(Opcode::CmpEq, 8, 1, 2)],
        vec![compare, other],
        vec![a, b],
        vec![halt()],
    ];
    assert!(check(&bad, 1).unwrap_err().contains("overlapping"));
}

#[test]
fn poison_on_either_exclusive_writer_prevents_exhaustive_compare_proof() {
    let mut a = i(Opcode::Mov, 6, 10, 0);
    a.guard = 2;
    let mut b = i(Opcode::Movi, 6, 0, 7);
    b.guard = 3;
    let mut commit = i(Opcode::Scommit, 0, 0, 0);
    commit.guard = 8;
    let mut abort = i(Opcode::Sabort, 0, 0, 0);
    abort.guard = 9;
    let bad = vec![
        vec![i(Opcode::Movi, 1, 0, 63)],
        vec![i(Opcode::LdS, 10, 1, 0)],
        vec![nop(2)],
        vec![i(Opcode::CmpEq, 2, 8, 9)],
        vec![a, b],
        vec![i(Opcode::CmpEq, 8, 6, 0)],
        vec![i(Opcode::StS, 8, 0, 0)],
        vec![commit, abort],
        vec![nop(15)],
        vec![halt()],
    ];
    assert!(
        check(&bad, 1)
            .unwrap_err()
            .contains("exclusive and exhaustive")
    );
}
