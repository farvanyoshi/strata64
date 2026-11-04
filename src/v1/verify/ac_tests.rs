//! Production-driver acceptance for memory and deployment proof protocols.
use super::{
    analysis::{Budget, Certificate, infer},
    checker::check,
    inputs::*,
    model::*,
    request::Names,
    state::*,
    tests::fixture,
    *,
};
use crate::v1::{assembly, deployment::ContextId, image::InspectedImage, profile::MachineProfile};
use std::collections::BTreeMap;
const FROM: ContextId = ContextId { core: 0, thread: 0 };
fn movi(r: u8, v: u64) -> String {
    if v >= (1u64 << 61) {
        let mut s = movi(r, v >> 32);
        s += &format!("{{shli {r},{r},32}}\n");
        if v as u32 != 0 {
            let low = v as u32 as u64;
            s += &format!("{{addi {r},{r},{} [{}]}}\n", low & 63, low >> 6);
        }
        return s;
    }
    format!(
        "{{movi {r},0,{} [{},{}]}}\n",
        v & 63,
        (v >> 6) & 0xfffffff,
        (v >> 34) & 0xfffffff
    )
}
fn make(source: &str, split: usize, to: ContextId, mode: u64) -> InspectedImage {
    use fixture::{a, n, o, s};
    let mut ranges = vec![o(vec![
        ("base", n(0)),
        ("bytes", n(16)),
        ("core", n(0)),
        ("kind", s("owned")),
        ("thread", n(0)),
    ])];
    for id in [FROM, to] {
        for (kind, base, bytes) in [
            ("stack", 32768 + id.thread as u64 * 32768, 32768),
            ("trap", 524288 - (id.thread as u64 + 1) * 4096, 4096),
        ] {
            ranges.push(o(vec![
                ("base", n(base)),
                ("bytes", n(bytes)),
                ("core", n(id.core as u64)),
                ("kind", s(kind)),
                ("thread", n(id.thread as u64)),
            ]));
        }
    }
    ranges.sort_by_key(|r| {
        (
            r.get("core").unwrap().number().unwrap(),
            r.get("thread").unwrap().number().unwrap(),
            match r.get("kind").unwrap().string().unwrap() {
                "stack" => 0,
                "trap" => 4,
                _ => 5,
            },
            r.get("base").unwrap().number().unwrap(),
        )
    });
    let deployment = o(vec![
        (
            "contexts",
            a(vec![
                o(vec![("core", n(0)), ("entry", n(0)), ("thread", n(0))]),
                o(vec![
                    ("core", n(to.core as u64)),
                    ("entry", n(split as u64)),
                    ("thread", n(to.thread as u64)),
                ]),
            ]),
        ),
        ("mode", n(mode)),
        ("ranges", a(ranges)),
        ("wait_budgets", a(vec![n(8); 4])),
    ])
    .canonical();
    let p = MachineProfile::reference();
    let words = assembly::assemble(source, Default::default()).unwrap();
    InspectedImage::parse(
        &fixture::analysis_image(&words, b"[]", Some(&deployment), &p),
        &p,
    )
    .unwrap()
}
fn handoff(to: ContextId, mode: u64, consumer: &str) -> (InspectedImage, [ControlProposal; 2]) {
    let pointer = (2u64 << 60) | ((to.thread as u64) << 46);
    let mut first =
        "{movi 1,0,0}\n{movi 2,0,16}\n{dma.get 1,0,2 [0]}\n{dma.wait 0,0,0}\n".to_string();
    first += &movi(5, to.core as u64 * 4 + to.thread as u64);
    first += &movi(6, pointer);
    let release = assembly::assemble(&first, Default::default())
        .unwrap()
        .len();
    first += "{mbox.send 0,5,6}\n{ldg.wait 9,0,0}\n{halt 0,0,0}\n";
    let split = assembly::assemble(&first, Default::default())
        .unwrap()
        .len();
    let image = make(
        &(first + "{mbox.recv 8,0,0}\n" + consumer + "\n{halt 0,0,0}"),
        split,
        to,
        mode,
    );
    let begin = *image
        .structure()
        .bundles()
        .iter()
        .find(|(_, b)| b.instructions[0].opcode == crate::v1::Opcode::DmaWait)
        .unwrap()
        .0;
    (
        image,
        [
            ControlProposal {
                context: FROM,
                at_pc: begin,
                intent: ControlIntent::BeginOwnership {
                    base: 0,
                    target: to,
                    dma: true,
                    tag: 0,
                },
            },
            ControlProposal {
                context: FROM,
                at_pc: release,
                intent: ControlIntent::PublishOwnership { base: 0 },
            },
        ],
    )
}
fn graph(i: &AnalysisInputs<'_>) -> Certificate {
    let mut b = Budget::new(&Default::default()).unwrap();
    let mut n = Names::default();
    let c = infer(i, &mut b, &mut n).unwrap();
    check(&c, i, &mut b, &mut n).unwrap();
    c
}
#[test]
fn consuming_mailbox_handoffs_authorize_remote_leases_in_both_modes_and_cores() {
    for mode in [0, 2] {
        for to in [
            ContextId { core: 0, thread: 1 },
            ContextId { core: 1, thread: 0 },
        ] {
            let (image, proposals) = handoff(to, mode, "{ldg.async 0,8,0}\n{ldg.wait 10,0,0}");
            let p = MachineProfile::reference();
            let input = AnalysisInputs::new(&image, &p)
                .unwrap()
                .with_control_proposals(&proposals)
                .unwrap();
            let c = graph(&input);
            assert!(c.facts.values().any(|s| {
                s.ownership
                    .iter()
                    .any(|o| matches!(o.state,Ownership::Acquired{to:t,..} if t==to))
            }));
            assert!(c.facts.values().any(|s| {
                s.contexts[&to].bank.resources.tags[0]
                    .as_ref()
                    .is_some_and(|q| {
                        q.leases
                            .iter()
                            .any(|f| f.space == Space::Local(0) && f.bytes == 8)
                    })
            }));
            assert!(
                !analyze_state_model(&input, &Default::default())
                    .unwrap()
                    .unresolved_obligations
                    .iter()
                    .any(|s| s.contains("ownership"))
            );
        }
    }
    println!("V1_HANDOFF_ACQUIRE cases=4");
}
#[test]
fn released_messages_and_receipts_are_nominal_and_independently_checked() {
    let to = ContextId { core: 1, thread: 0 };
    let (image, proposals) = handoff(to, 0, "");
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p)
        .unwrap()
        .with_control_proposals(&proposals)
        .unwrap();
    let c = graph(&input);
    let (key, state) = c
        .facts
        .iter()
        .find(|(_, s)| {
            s.mailboxes[&to]
                .front()
                .is_some_and(|m| m.release.is_some())
        })
        .unwrap();
    for mutation in 0..7 {
        let mut bad = c.clone();
        let s = bad.facts.get_mut(key).unwrap();
        let object = s
            .ownership
            .iter()
            .position(|o| o.base == 0 && o.kind == crate::v1::deployment::RangeKind::Owned)
            .unwrap();
        match mutation {
            0 => s.mailboxes.get_mut(&to).unwrap()[0].release = None,
            1 => {
                s.mailboxes.get_mut(&to).unwrap()[0].release = Some(super::request::RequestId(9000))
            }
            2 => s.mailboxes.get_mut(&to).unwrap()[0].value = Value::constant(0),
            3 => s.mailboxes.get_mut(&to).unwrap()[0].sender = Some(to),
            4 => s.ownership_receipts.clear(),
            5 => s.ownership[object].state = Ownership::Owned(to),
            _ => s.ownership[object].state = Ownership::Unknown,
        }
        let result = std::panic::catch_unwind(|| {
            check(
                &bad,
                &input,
                &mut Budget::new(&Default::default()).unwrap(),
                &mut Names::default(),
            )
            .map(|_| ())
        });
        assert!(
            result.is_ok() && result.unwrap().is_err(),
            "mutation {mutation}"
        );
    }
    let mut renamed = state.clone();
    let map: BTreeMap<_, _> = renamed
        .live_ids()
        .into_iter()
        .enumerate()
        .map(|(n, id)| (id, super::request::RequestId(n as u128 + 1000)))
        .collect();
    renamed.test_rename(&map);
    super::checker::test_inclusion(state, &renamed).unwrap();
    assert_eq!(
        super::contracts::encode::state(state).unwrap(),
        super::contracts::encode::state(&renamed).unwrap()
    );
    println!("V1_HANDOFF_IDENTITIES mutations=7 renamings=1");
}
#[test]
fn receiver_access_without_acquire_or_with_live_write_lease_rejects() {
    let to = ContextId { core: 1, thread: 0 };
    let (image, proposals) = handoff(
        to,
        0,
        "{movi 2,0,16}\n{movi 3,0,0 [512]}\n{dma.put 8,3,2 [1]}\n{ldg.async 0,8,0}\n{dma.wait 1,0,0}\n{ldg.wait 10,0,0}",
    );
    let p = MachineProfile::reference();
    let err = analyze_state_model(
        &AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap(),
        &Default::default(),
    )
    .unwrap_err();
    assert!(err.obligation.contains("lease"), "{err}");
    let first = "{halt 0,0,0}\n";
    let split = 1;
    let source = first.to_owned()
        + &movi(8, 2u64 << 60)
        + "{ldg.async 0,8,0}\n{ldg.wait 9,0,0}\n{halt 0,0,0}";
    let image = make(&source, split, to, 2);
    assert!(
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation
        .contains("ownership")
    );
    println!("V1_REMOTE_REJECTIONS cases=2");
}
#[test]
fn inactive_instruction_staging_never_creates_execution_permission() {
    let p = MachineProfile::reference();
    for bytes in [0, 4, 64] {
        let source = format!(
            "{{movi 1,0,0 [4]}}\n{{movi 2,0,{} [{}]}}\n{{ifetch 1,0,2 [0]}}\n{{dma.wait 0,0,0}}\n{{halt 0,0,0}}",
            bytes & 63,
            bytes >> 6
        );
        let image = fixture::state_model_image(&source, 0, false, 8);
        let input = AnalysisInputs::new(&image, &p).unwrap();
        let c = graph(&input);
        assert!(c.facts.values().any(|s| {
            s.contexts[&FROM].bank.resources.dma[0]
                .as_ref()
                .is_some_and(|q| {
                    q.leases
                        .iter()
                        .any(|f| f.space == Space::Instruction(0) && f.bytes == bytes)
                })
        }));
        assert!(!input.program().bundles().contains_key(&64));
        assert!(
            c.facts
                .values()
                .any(|s| matches!(s.contexts[&FROM].execution, Execution::Halted))
        );
    }
    let source = "{movi 1,0,0}\n{movi 2,0,4}\n{ifetch 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let image = fixture::state_model_image(source, 0, false, 8);
    assert_eq!(
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation,
        "executable staging"
    );
    let source = source.replace("movi 1,0,0", "movi 1,0,0 [4]").replace(
        "{dma.wait 0,0,0}",
        "{ifetch 1,0,2 [1]}\n{dma.wait 0,0,0}\n{dma.wait 1,0,0}",
    );
    let image = fixture::state_model_image(&source, 0, false, 8);
    assert!(
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation
        .contains("lease")
    );
    println!("V1_STAGING positives=3 rejections=2");
}
#[test]
fn memory_families_have_production_positive_lease_and_footprint_evidence() {
    let p = MachineProfile::reference();
    let mut cases = 0;
    for op in [
        "ld.lsd", "ld.lsw", "ld.lsb.u", "ld.lsh", "ld.lsh.u", "ld.lsw.u", "ld.lsb", "st.lsd",
        "st.lsw", "st.lsb", "st.lsh", "vld", "vst", "vgather",
    ] {
        let source = format!("{{{op} 8,0,0}}\n{{nop.n 0,0,16}}\n{{halt 0,0,0}}");
        let image = fixture::state_model_image(&source, 0, false, 8);
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default(),
        )
        .unwrap();
        cases += 1;
    }
    for op in ["ldg.async", "stg", "amo.add", "amo.swap", "amo.cas"] {
        let source = format!(
            "{{{op} 0,0,0{}}}\n{{fence 0,0,0}}\n{{ldg.wait 8,0,0}}\n{{halt 0,0,0}}",
            if op == "amo.cas" { " [0]" } else { "" }
        );
        let image = fixture::state_model_image(&source, 0, false, 8);
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default(),
        )
        .unwrap();
        cases += 1;
    }
    for (op, desc, count) in [
        ("dma.get", "0", 16),
        ("dma.put", "0", 16),
        ("dma.copy", "0", 16),
        ("dma.get2d", "0xa20", 2),
        ("dma.gather", "0x20", 2),
        ("dma.scatter", "0x20", 2),
    ] {
        let source = format!(
            "{{st.lsd 0,0,0}}\n{{st.lsd 0,0,0 [0,8]}}\n{{movi 1,0,32 [0]}}\n{{movi 2,0,{count}}}\n{{movi 4,0,8}}\n{{movi 5,0,8}}\n{{{op} 1,0,2 [{desc}]}}\n{{dma.wait 0,0,0}}\n{{halt 0,0,0}}"
        );
        let image = fixture::state_model_image(&source, 0, false, 8);
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default(),
        )
        .unwrap();
        cases += 1;
    }
    let source = "{movi 1,0,0}\n{ld.lsd 8,1,1}\n{nop.n 0,0,4}\n{st.s 0,0,0}\n{scommit 0,0,0}\n{nop.n 0,0,16}\n{halt 0,0,0}";
    let image = fixture::state_model_image(source, 0, false, 8);
    analyze_state_model(
        &AnalysisInputs::new(&image, &p).unwrap(),
        &Default::default(),
    )
    .unwrap();
    cases += 1;
    println!("V1_MEMORY_FAMILY positives={cases}");
}
#[test]
fn list_destinations_require_code_derived_words_and_retained_lease_protection() {
    let p = MachineProfile::reference();
    let source = "{movi 1,0,32 [0]}\n{movi 2,0,2}\n{movi 4,0,8}\n{dma.gather 1,0,2 [0x20]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let image = fixture::state_model_image(source, 0, false, 8);
    assert_eq!(
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation,
        "DMA list contents"
    );
    let source = format!("{{st.lsd 0,0,0}}\n{{st.lsd 0,0,0 [0,8]}}\n{source}");
    let image = fixture::state_model_image(&source, 0, false, 8);
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let c = graph(&input);
    let (key, _) = c
        .facts
        .iter()
        .find(|(_, s)| s.cores[0].words.contains_key(&0))
        .unwrap();
    let mut bad = c.clone();
    bad.facts.get_mut(key).unwrap().cores[0]
        .words
        .insert(0, 2u64 << 60);
    assert!(
        check(
            &bad,
            &input,
            &mut Budget::new(&Default::default()).unwrap(),
            &mut Names::default()
        )
        .is_err()
    );
    let source = source.replace("{dma.wait 0,0,0}", "{st.lsd 0,0,0}\n{dma.wait 0,0,0}");
    let image = fixture::state_model_image(&source, 0, false, 8);
    assert!(
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation
        .contains("lease")
    );
    println!("V1_LIST_CONTENTS positives=1 rejections=3");
}
