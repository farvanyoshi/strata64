#[path = "support/v1_differential.rs"]
mod differential;

use strata64::v1::{
    Opcode,
    execution::{AddressSpace, ExecutionStop, TraceKind},
    image::InspectedImage,
    profile::MachineProfile,
    verify::{inputs::AnalysisInputs, verify_v1},
};

#[test]
#[ignore = "scripts/test_frontends.py provides the verified C executable"]
fn compiled_v1_bootstrap_preserves_abi_and_fixed_transfer_timing() {
    let profile = MachineProfile::reference();
    let bytes = std::fs::read(std::env::var_os("STRATA_V1_COMPILER_FIXTURE").unwrap()).unwrap();
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let run = differential::run(approval, vec![], vec![], 1000, |_, _, _| {});
    assert_eq!(run.stop, ExecutionStop::Halted);
    let context = &run.snapshot.contexts[0];
    let r = &context.bank.registers.scalar;
    let stack_top = 496 * 1024;
    let stack_floor = stack_top / 2;
    assert_eq!(
        &r[1..=8],
        &[
            32,
            0,
            16,
            stack_floor,
            stack_floor,
            context.pc as u64,
            stack_top,
            81
        ]
    );
    assert_eq!(context.bank.registers.branch[0], context.pc as u64);

    let issues = run
        .trace
        .iter()
        .filter_map(|item| match item.event {
            TraceKind::Issue { pc } => Some((item.cycle, pc)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let bundles = image.structure().bundles();
    for transfer in [Opcode::BrCall, Opcode::BrRet] {
        let (index, _) = issues
            .iter()
            .enumerate()
            .find(|(_, (_, pc))| bundles[pc].instructions[0].opcode == transfer)
            .unwrap();
        assert_eq!(issues[index + 1].0 - issues[index].0, 3);
    }

    let base = run
        .trace
        .iter()
        .find_map(|entry| match &entry.event {
            TraceKind::Publication(bytes)
                if bytes.space == AddressSpace::Local(0)
                    && (stack_floor..stack_top).contains(&bytes.base) =>
            {
                Some(bytes.base as usize)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(base % 32, 0);
    let bytes = &run
        .snapshot
        .memory
        .iter()
        .find(|bytes| bytes.space == AddressSpace::Local(0))
        .unwrap()
        .bytes;
    assert_eq!(&bytes[base..base + 8], &stack_top.to_le_bytes());
    assert_eq!(
        &bytes[base + 8..base + 16],
        &(context.pc as u64).to_le_bytes()
    );
    assert_eq!(&bytes[32..40], &7u64.to_le_bytes());
    assert_eq!(&bytes[40..42], &81u16.to_le_bytes());
}
