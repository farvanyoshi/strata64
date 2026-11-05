//! B/E production-driver fixtures plus independent reduced value oracles.
use super::tests::fixture;
use super::{analysis::*, checker, inputs::*, model::*, request::*, state::*, *};
use crate::v1::{deployment::ContextId, image::InspectedImage, profile::MachineProfile};
use std::collections::BTreeMap;
const ID: ContextId = ContextId { core: 0, thread: 0 };
fn graph(body: &str) -> (InspectedImage, Certificate) {
    let image = fixture::state_model_image(body, 0, false, 600);
    let profile = MachineProfile::reference();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let cert = infer(&inputs, &mut budget, &mut names).unwrap();
    checker::check(&cert, &inputs, &mut budget, &mut names).unwrap();
    (image, cert)
}
fn recheck(image: &InspectedImage, cert: &Certificate) -> VerificationResult<()> {
    let profile = MachineProfile::reference();
    checker::check(
        cert,
        &AnalysisInputs::new(image, &profile)?,
        &mut Budget::new(&Default::default())?,
        &mut Names::default(),
    )
    .map(|_| ())
}
fn result(body: &str) -> VerificationResult<CheckedReport> {
    let image = fixture::state_model_image(body, 0, false, 600);
    analyze_v1(&image, &MachineProfile::reference(), &Default::default())
}
fn chain(loads: &str, checks: &str, effect: &str, recovery: &str) -> String {
    format!(
        "{{movi 1,0,0}}\n{{movi 2,0,16}}\n{loads}\n{{nop.n 0,0,2}}\n{{cmp.ltu 2,1,2}}\n{{(p3) br @recovery}}\n{checks}\n{effect}\n{{halt 0,0,0}}\nrecovery:\n{recovery}\n{{halt 0,0,0}}"
    )
}
#[test]
fn nominal_generations_distinguish_two_loads_in_a_bundle_and_allow_consistent_renaming() {
    let source = chain(
        "{ld.s 8,1,0;ld.s 9,1,0}",
        "{chk.s 8,@recovery}\n{chk.s 9,@recovery}",
        "{st.lsd 8,0,0}",
        "{movi 8,0,0}\n{movi 9,0,0}",
    );
    let (image, mut cert) = graph(&source);
    assert!(cert.facts.values().any(|s| {
        let b = &s.contexts[&ID].bank;
        b.resources.speculation.len() == 2
            && !b.r(8).dependencies.is_empty()
            && b.r(8).dependencies.is_disjoint(&b.r(9).dependencies)
    }));
    // Rename labels, not allocation order or any PC; no normalization or inference.
    for s in cert.facts.values_mut() {
        let b = &mut s.contexts.get_mut(&ID).unwrap().bank;
        let ids: BTreeMap<_, _> = b
            .resources
            .speculation
            .keys()
            .map(|id| (*id, 1000 + *id))
            .collect();
        for v in b
            .registers
            .scalar
            .iter_mut()
            .chain(&mut b.registers.vector)
            .chain(&mut b.registers.branch)
            .chain([&mut b.registers.lc, &mut b.registers.ec])
        {
            v.dependencies = v.dependencies.iter().map(|id| ids[id]).collect();
        }
        for p in &mut b.registers.predicates {
            p.dependencies = p.dependencies.iter().map(|id| ids[id]).collect();
        }
        b.resources.speculation = std::mem::take(&mut b.resources.speculation)
            .into_iter()
            .map(|(id, s)| (ids[&id], s))
            .collect();
    }
    recheck(&image, &cert).unwrap();
    println!("V1_BE_ORIGINS bundled=2 nominal_renamings=1");
}
#[test]
fn a_new_issue_cannot_validate_a_retained_older_generation() {
    let bad = chain(
        "{ld.s 8,1,0}\n{nop.n 0,0,2}\n{mov 9,8,0}\n{ld.s 8,1,0}",
        "{chk.s 8,@recovery}",
        "{st.lsd 9,0,0}",
        "{movi 8,0,0}\n{movi 9,0,0}",
    );
    let err = result(&bad).unwrap_err().to_string();
    assert!(err.contains("speculat"), "{err}");
    let good = bad.replace(
        "{chk.s 8,@recovery}",
        "{chk.s 8,@recovery}\n{chk.s 9,@recovery}",
    );
    result(&good).unwrap();
    let forged = chain(
        "{ld.s 8,1,0}",
        "{chk.s 8,@recovery}",
        "{st.lsd 8,0,0}",
        "{st.lsd 8,0,0}",
    );
    assert!(
        result(&forged).is_err(),
        "a recovery edge must not discharge the old value"
    );
    println!("V1_BE_GENERATIONS positives=1 stale_rejections=2");
}
#[test]
fn alias_validation_is_invalidated_after_a_check_and_not_transferred_by_moves() {
    let base = chain(
        "{ld.a 8,1,0}",
        "{chk.a 8,@recovery}",
        "{st.lsd 8,0,0}",
        "{movi 8,0,0}",
    );
    result(&base).unwrap();
    let copy = base.replace("{chk.a 8,@recovery}", "{mov 9,8,0}\n{chk.a 9,@recovery}");
    assert!(result(&copy).is_err());
    // The first store invalidates the alias; a second observable use needs a new validation.
    let stale = base.replace("{st.lsd 8,0,0}", "{st.lsd 8,0,0}\n{st.lsd 8,0,0}");
    assert!(result(&stale).is_err());
    let poison_only = base.replace("chk.a", "chk.s");
    assert!(result(&poison_only).is_err());
    println!("V1_BE_ALIAS positives=1 rejections=3");
}
#[test]
fn ordered_forwarding_matches_independent_byte_arrays() {
    let mut seed = 0x535342u64;
    let mut cases = 0;
    for count in 0..=4 {
        for _ in 0..64 {
            let mut bank = BankFacts::reset(true);
            let mut bytes = [0u8; 32];
            let words: BTreeMap<_, _> = (0..4).map(|n| (n * 8, 0)).collect();
            for _ in 0..count {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let address = (seed as usize) % 25;
                let data = seed.rotate_left(19);
                bank.resources.stores.push(Footprint {
                    space: Space::Local(0),
                    starts: domain::WordRange::constant(address as u64),
                    bytes: 8,
                    write: true,
                    affine: None,
                });
                bank.resources.store_values.push(Value::constant(data));
                bytes[address..address + 8].copy_from_slice(&data.to_le_bytes());
            }
            for width in [1, 2, 4, 8] {
                for address in 0..=32 - width {
                    let f = Footprint {
                        space: Space::Local(0),
                        starts: domain::WordRange::constant(address as u64),
                        bytes: width as u64,
                        write: false,
                        affine: None,
                    };
                    let value = forwarding::load(&[f], &bank, Some(&words));
                    let mut expected = 0u64;
                    for n in 0..width {
                        expected |= (bytes[address + n] as u64) << (8 * n);
                    }
                    assert_eq!(value.range.singleton(), Some(expected));
                    cases += 1;
                }
            }
        }
    }
    println!("V1_BE_SSB_ORACLE cases={cases}");
}
#[test]
fn production_store_values_are_checked_and_forwarded() {
    let body =
        "{movi 8,0,7}\n{st.s 8,0,0}\n{ld.lsd 9,0,0}\n{nop.n 0,0,2}\n{sabort 0,0,0}\n{halt 0,0,0}";
    let (image, cert) = graph(body);
    let terminal: Vec<_> = cert
        .facts
        .values()
        .filter(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
        .collect();
    assert!(!terminal.is_empty());
    assert!(
        terminal
            .iter()
            .all(|s| s.contexts[&ID].bank.r(9).range.singleton() == Some(7))
    );
    let mut forged = cert.clone();
    for s in forged.facts.values_mut() {
        if let Some(v) = s
            .contexts
            .get_mut(&ID)
            .unwrap()
            .bank
            .resources
            .store_values
            .first_mut()
        {
            v.range = domain::WordRange::constant(6);
        }
    }
    assert!(recheck(&image, &forged).is_err());
    println!("V1_BE_STORE_DATA positives=1 forged_rejections=1");
}
#[test]
fn act_capacity_is_oldest_first_without_hidden_stalls() {
    let mut source = String::new();
    for r in 8..42 {
        source += &format!("{{ld.a {r},0,0}}\n");
    }
    source += "{nop.n 0,0,2}\n{halt 0,0,0}";
    let (_, cert) = graph(&source);
    for s in cert
        .facts
        .values()
        .filter(|s| matches!(s.contexts[&ID].execution, Execution::Halted))
    {
        let act = &s.contexts[&ID].bank.resources.act;
        assert_eq!(act.len(), 32);
        assert_eq!(
            act.iter().map(|a| a.destination).collect::<Vec<_>>(),
            (10..42).collect::<Vec<_>>()
        );
        assert!(act.iter().all(|a| a.origin.is_some() && a.valid));
    }
    println!("V1_BE_ACT_CAPACITY inserted=34 retained=32");
}
