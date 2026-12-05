#[path = "support/v1_cache_io.rs"]
mod cache_io;
#[path = "support/v1_differential.rs"]
mod differential;

use strata64::v1::{
    assembly::assemble,
    execution::{AddressSpace, ExecutionStop, TraceKind},
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{CacheFetchLayout, FetchProfile, ScalarFetchImage},
    verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
};

fn verified(source: &str, mode: u64, cache_ranges: &[(u64, u64)]) -> VerifiedDeployment {
    let machine = MachineProfile::reference();
    let file = cache_io::executable(source, mode, cache_ranges, 11);
    let image = InspectedImage::parse(&file, &machine).unwrap();
    verify_v1(
        &AnalysisInputs::new(&image, &machine).unwrap(),
        &Default::default(),
    )
    .unwrap()
}

const CONFIGURE: &str = "{movi 1,0,0 [64]; movi 2,0,6 [32]}\n{sc.cfg 0,1,2}";
const CACHE: FetchProfile = FetchProfile::SoftwareCache;

#[test]
fn cache_projection_preserves_verified_words_range_and_wait_mode() {
    let source = format!(
        "{CONFIGURE}\n{{sc.fill 0,0,0 [1]}}\n{{dma.wait 1,0,0}}\n\
         {{sc.ldd 8,0,2}}\n{{nop.n 0,0,3}}\n{{halt 0,0,0}}"
    );
    for mode in [0, 1] {
        let approval = verified(&source, mode, &[(4096, 4096)]);
        let projected = ScalarFetchImage::from_verified_for(&approval, CACHE).unwrap();
        let machine = MachineProfile::reference();
        assert_eq!(
            projected.words(),
            assemble(&source, machine.bundle_limits()).unwrap()
        );
        assert_eq!(
            projected.cache_layout(),
            Some(CacheFetchLayout {
                base: 4096,
                bytes: 4096,
            })
        );
        let wait = projected.async_timing().unwrap();
        assert_eq!(wait.timed, mode == 1);
        assert_eq!(wait.dma_cycles, 11);
    }
    let functional = verified(&source, 0, &[(4096, 4096)]);
    assert!(
        ScalarFetchImage::from_verified_for(&functional, FetchProfile::InstructionStaging)
            .map(|_| ())
            .unwrap_err()
            .contains("cannot issue sc.cfg")
    );
}

#[test]
fn cache_projection_rejects_extra_backing_ranges_and_unsupported_tags() {
    let source = format!("{CONFIGURE}\n{{halt 0,0,0}}");
    let approval = verified(&source, 0, &[(4096, 64), (8192, 64)]);
    assert!(
        ScalarFetchImage::from_verified_for(&approval, CACHE)
            .map(|_| ())
            .unwrap_err()
            .contains("only one cache backing range")
    );
    let source = format!("{CONFIGURE}\n{{sc.fill 0,0,0 [2]}}\n{{dma.wait 2,0,0}}\n{{halt 0,0,0}}");
    let approval = verified(&source, 0, &[(4096, 64)]);
    assert!(
        ScalarFetchImage::from_verified_for(&approval, CACHE)
            .map(|_| ())
            .unwrap_err()
            .contains("cannot issue sc.fill")
    );
}

#[test]
fn cache_profile_has_a_zero_layout_when_no_backing_range_is_declared() {
    let approval = verified("{halt 0,0,0}", 0, &[]);
    assert_eq!(
        ScalarFetchImage::from_verified_for(&approval, CACHE)
            .unwrap()
            .cache_layout(),
        Some(CacheFetchLayout::default())
    );
    assert_eq!(
        ScalarFetchImage::from_verified(&approval)
            .unwrap()
            .cache_layout(),
        None
    );
}

#[test]
fn cache_fill_and_flush_have_independently_expected_publication_cycles() {
    for (mode, fill_cycle, flush_cycle) in [(0, 12, 25), (1, 21, 43)] {
        let scenario = cache_io::cache_io(mode == 1);
        assert_eq!(scenario.wire.lines().count(), 4);
        let approval = verified(cache_io::PROGRAM, mode, &[(4096, 128)]);
        let out = differential::run(
            approval,
            scenario.initial,
            scenario.events,
            120,
            |_, _, _| {},
        );
        assert_eq!(out.stop, ExecutionStop::Halted);
        let bank = &out.snapshot.contexts[0].bank;
        assert_eq!(bank.registers.scalar[9], 19);
        assert_eq!(bank.registers.scalar[10], 0x0706_0504_0302_0100);
        assert!(bank.registers.predicate[1]);
        assert!(!bank.registers.predicate[2] && !bank.registers.predicate[3]);
        assert!(bank.cache_lines.is_empty());
        let dram = out
            .snapshot
            .memory
            .iter()
            .find(|m| m.space == AddressSpace::Dram)
            .unwrap();
        assert_eq!(dram.base, 0);
        assert_eq!(
            &dram.bytes[..scenario.expected_dram.len()],
            scenario.expected_dram
        );
        let wait_cycles = out
            .trace
            .iter()
            .filter_map(|record| {
                matches!(record.event, TraceKind::WaitPublication { .. }).then_some(record.cycle)
            })
            .collect::<Vec<_>>();
        assert_eq!(wait_cycles, [fill_cycle, flush_cycle], "mode {mode}");
        let issue_cycles = out
            .trace
            .iter()
            .filter_map(|record| {
                matches!(record.event, TraceKind::Issue { .. }).then_some(record.cycle)
            })
            .collect::<Vec<_>>();
        assert_eq!(
            issue_cycles,
            [
                1,
                2,
                3,
                4,
                5,
                8,
                9,
                10,
                fill_cycle,
                fill_cycle + 1,
                fill_cycle + 2,
                fill_cycle + 5,
                fill_cycle + 6,
                fill_cycle + 9,
                fill_cycle + 10,
                fill_cycle + 11,
                flush_cycle,
                flush_cycle + 1,
            ],
            "mode {mode}"
        );
    }
}
