#[path = "support/v1_image.rs"]
mod fixture;

use strata64::v1::{
    assembly::assemble,
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{CacheFetchLayout, FetchProfile, ScalarFetchImage},
    verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
};

fn verified(source: &str, mode: u64, cache_ranges: &[(u64, u64)]) -> VerifiedDeployment {
    let context = fixture::o(vec![
        ("core", fixture::n(0)),
        ("thread", fixture::n(0)),
        ("entry", fixture::n(0)),
    ]);
    let range = |kind, base, bytes| {
        fixture::o(vec![
            ("core", fixture::n(0)),
            ("thread", fixture::n(0)),
            ("kind", fixture::s(kind)),
            ("base", fixture::n(base)),
            ("bytes", fixture::n(bytes)),
        ])
    };
    let mut ranges = vec![range("stack", 32768, 32768), range("arena", 0, 4096)];
    ranges.extend(
        cache_ranges
            .iter()
            .map(|&(base, bytes)| range("cache", base, bytes)),
    );
    ranges.push(range("trap", 520192, 4096));
    let deployment = fixture::o(vec![
        ("contexts", fixture::a(vec![context])),
        ("mode", fixture::n(mode)),
        ("ranges", fixture::a(ranges)),
        ("wait_budgets", fixture::a(vec![fixture::n(11); 4])),
    ])
    .canonical();
    let machine = MachineProfile::reference();
    let words = assemble(source, machine.bundle_limits()).unwrap();
    let file = fixture::analysis_image(&words, b"[]", Some(&deployment), &machine);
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
