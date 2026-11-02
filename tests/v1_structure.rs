use strata64::v1::{
    Instruction, Opcode,
    profile::MachineProfile,
    structure::{ControlFlowMetadata, ProgramStructure},
};
fn inst(op: Opcode, rd: u8, ra: u8, rb: u8) -> Instruction {
    Instruction::new(op, 0, rd, ra, rb, vec![]).unwrap()
}
fn words(instructions: &[Instruction]) -> Vec<u32> {
    instructions
        .iter()
        .flat_map(|i| i.encode(true).unwrap())
        .collect()
}
#[test]
fn derive_calls_returns_and_full_zero_bitmap() {
    let w = words(&[
        inst(Opcode::BrCall, 0, 0, 1),
        inst(Opcode::Halt, 0, 0, 0),
        inst(Opcode::BrRet, 0, 0, 0),
    ]);
    let p = ProgramStructure::analyze(&[(0, w)], &[0], &MachineProfile::reference()).unwrap();
    assert_eq!(p.control().calls.iter().copied().collect::<Vec<_>>(), [2]);
    assert_eq!(p.control().returns.iter().copied().collect::<Vec<_>>(), [1]);
    assert_eq!(
        p.successors(0).unwrap().iter().copied().collect::<Vec<_>>(),
        [2]
    );
    assert_eq!(
        p.successors(2).unwrap().iter().copied().collect::<Vec<_>>(),
        [1]
    );
    let bitmap = p.control().return_bitmap(32768).unwrap();
    assert_eq!(bitmap.len(), 1024);
    assert_eq!(bitmap[0], 2);
    assert!(bitmap[1..].iter().all(|n| *n == 0));
    let mut bad = p.control().clone();
    bad.returns.insert(2);
    assert!(p.control().validate_persisted(&bad).is_err());
    assert!(p.control().return_bitmap(1).is_err());
}
#[test]
fn indirect_metadata_uses_preissue_token_not_same_bundle_bset() {
    let mut w = words(&[inst(Opcode::Bprep, 1, 0, 4)]); // target5
    w.extend(inst(Opcode::Bset, 1, 2, 0).encode(false).unwrap());
    w.extend(inst(Opcode::BrReg, 1, 0, 0).encode(true).unwrap());
    w.extend(words(&[
        inst(Opcode::Halt, 0, 0, 0),
        inst(Opcode::Halt, 0, 0, 0),
        inst(Opcode::Halt, 0, 0, 0),
    ]));
    let p = ProgramStructure::analyze(&[(0, w)], &[0], &MachineProfile::reference()).unwrap();
    assert_eq!(
        p.control().indirect.iter().copied().collect::<Vec<_>>(),
        [5]
    );
    assert_eq!(
        p.successors(1).unwrap().iter().copied().collect::<Vec<_>>(),
        [5]
    );
}
#[test]
fn unknown_or_killed_preparation_is_rejected() {
    let p = MachineProfile::reference();
    assert!(
        ProgramStructure::analyze(&[(0, words(&[inst(Opcode::BrReg, 1, 0, 0)]))], &[0], &p)
            .is_err()
    );
    let w = words(&[
        inst(Opcode::Bprep, 1, 0, 2),
        inst(Opcode::Bset, 1, 2, 0),
        inst(Opcode::BrReg, 1, 0, 0),
        inst(Opcode::Halt, 0, 0, 0),
    ]);
    assert!(ProgramStructure::analyze(&[(0, w)], &[0], &p).is_err());
}
#[test]
fn paths_join_target_sets_and_every_incoming_path_must_prepare() {
    let mut branch = inst(Opcode::Br, 0, 0, 2);
    branch.guard = 2;
    let w = words(&[
        branch,
        inst(Opcode::Bprep, 1, 0, 4),
        inst(Opcode::Br, 0, 0, 1),
        inst(Opcode::Bprep, 1, 0, 3),
        inst(Opcode::BrReg, 1, 0, 0),
        inst(Opcode::Halt, 0, 0, 0),
        inst(Opcode::Halt, 0, 0, 0),
        inst(Opcode::Halt, 0, 0, 0),
    ]);
    let p =
        ProgramStructure::analyze(&[(0, w.clone())], &[0], &MachineProfile::reference()).unwrap();
    assert_eq!(
        p.control().indirect.iter().copied().collect::<Vec<_>>(),
        [6, 7]
    );
    let mut bad = w;
    bad[3] = inst(Opcode::Bset, 1, 2, 0).encode(true).unwrap()[0];
    assert!(ProgramStructure::analyze(&[(0, bad)], &[0], &MachineProfile::reference()).is_err());
}
#[test]
fn region_interiors_extensions_and_missing_continuations_rejected() {
    let profile = MachineProfile::reference();
    let ext = Instruction::new(Opcode::Movi, 0, 1, 0, 0, vec![0]).unwrap();
    let mut w = ext.encode(true).unwrap();
    w.extend(inst(Opcode::Halt, 0, 0, 0).encode(true).unwrap());
    assert!(ProgramStructure::analyze(&[(0, w.clone())], &[1], &profile).is_err());
    assert!(ProgramStructure::analyze(&[(0, w.clone()), (1, w)], &[0], &profile).is_err());
    assert!(
        ProgramStructure::analyze(
            &[(0, words(&[inst(Opcode::BrRet, 0, 0, 0)]))],
            &[0],
            &profile
        )
        .is_err()
    );
    assert!(
        ProgramStructure::analyze(
            &[(0, words(&[inst(Opcode::BrCall, 0, 0, 0)]))],
            &[0],
            &profile
        )
        .is_err()
    );
    assert!(
        ProgramStructure::analyze(
            &[(32768, words(&[inst(Opcode::Halt, 0, 0, 0)]))],
            &[32768],
            &profile
        )
        .is_err()
    );
    let r = ProgramStructure::analyze(
        &[(100, words(&[inst(Opcode::Halt, 0, 0, 0)]))],
        &[100],
        &profile,
    )
    .unwrap();
    assert!(r.roots().contains(&100));
    assert_eq!(
        ControlFlowMetadata::default().return_bitmap(32768).unwrap(),
        vec![0; 1024]
    );
}
#[test]
fn standalone_and_stage_write_rules_are_enforced() {
    let profile = MachineProfile::reference();
    let mut w = inst(Opcode::Add, 1, 2, 3).encode(false).unwrap();
    w.extend(inst(Opcode::BrRet, 0, 0, 0).encode(true).unwrap());
    assert!(ProgramStructure::analyze(&[(0, w)], &[0], &profile).is_err());
    let mut w = Instruction::new(Opcode::CmpEq, 0, 8, 1, 2, vec![])
        .unwrap()
        .encode(false)
        .unwrap();
    w.extend(inst(Opcode::BrCtop, 63, 63, 62).encode(true).unwrap());
    assert!(ProgramStructure::analyze(&[(0, w)], &[0], &profile).is_err());
}

#[test]
fn excessive_bitmap_capacity_is_a_bounded_host_error() {
    assert!(
        ControlFlowMetadata::default()
            .return_bitmap(usize::MAX)
            .is_err()
    );
}
