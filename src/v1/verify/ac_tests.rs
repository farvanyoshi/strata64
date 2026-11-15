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
    make_cache(source, split, to, mode, 16, false)
}
fn make_cache(
    source: &str,
    split: usize,
    to: ContextId,
    mode: u64,
    bytes: u64,
    cache: bool,
) -> InspectedImage {
    make_claim(source, split, to, mode, bytes, cache, None)
}
fn make_claim(
    source: &str,
    split: usize,
    to: ContextId,
    mode: u64,
    bytes: u64,
    cache: bool,
    claim: Option<[u8; 32]>,
) -> InspectedImage {
    use fixture::{a, n, o, s};
    let mut ranges = vec![o(vec![
        ("base", n(0)),
        ("bytes", n(bytes)),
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
    if cache {
        ranges.push(o(vec![
            ("base", n(4096)),
            ("bytes", n(64)),
            ("core", n(0)),
            ("kind", s("cache")),
            ("thread", n(0)),
        ]));
    }
    ranges.sort_by_key(|r| {
        (
            r.get("core").unwrap().number().unwrap(),
            r.get("thread").unwrap().number().unwrap(),
            match r.get("kind").unwrap().string().unwrap() {
                "stack" => 0,
                "trap" => 4,
                "cache" => 3,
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
    let mut words = assembly::assemble(source, Default::default()).unwrap();
    let file = if let Some((before, _)) = source.split_once("handler:\n") {
        let handler = assembly::assemble(before, Default::default())
            .unwrap()
            .len();
        let mov = crate::v1::Instruction::new(
            crate::v1::Opcode::Movi,
            0,
            3,
            0,
            (handler & 63) as u8,
            vec![
                ((handler >> 6) & 0xfffffff) as u32,
                ((handler >> 34) & 0xfffffff) as u32,
            ],
        )
        .unwrap();
        words[split..split + 3].copy_from_slice(&mov.encode(true).unwrap());
        fixture::build_profile(&words, None, b"[]", Some(&deployment), &p, |m| {
            m.insert(
                "handlers".into(),
                a(vec![o(vec![
                    ("pc", n(handler as u64)),
                    (
                        "resume_contract_digest",
                        s(&crate::v1::metadata::hex(&claim.unwrap_or([0; 32]))),
                    ),
                ])]),
            );
            if let crate::v1::metadata::Json::Array(regions) = m.get_mut("regions").unwrap()
                && let crate::v1::metadata::Json::Object(code) = &mut regions[0]
            {
                code.insert("privilege".into(), n(1));
            }
        })
    } else {
        fixture::analysis_image(&words, b"[]", Some(&deployment), &p)
    };
    InspectedImage::parse(&file, &p).unwrap()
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
    graph_options(i, &Default::default())
}
fn graph_options(i: &AnalysisInputs<'_>, options: &VerificationOptions) -> Certificate {
    let mut b = Budget::new(options).unwrap();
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
        let report = analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default(),
        )
        .unwrap();
        assert!(
            report
                .checked
                .entries
                .iter()
                .any(|e| e.execution() == "halted"),
            "{source}"
        );
        cases += 1;
    }
    for op in ["ldg.async", "stg", "amo.add", "amo.swap", "amo.cas"] {
        let source = format!(
            "{{{op} 0,0,0{}}}\n{{fence 0,0,0}}\n{{ldg.wait 8,0,0}}\n{{halt 0,0,0}}",
            if op == "amo.cas" { " [0]" } else { "" }
        );
        let image = fixture::state_model_image(&source, 0, false, 8);
        let report = analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default(),
        )
        .unwrap();
        assert!(
            report
                .checked
                .entries
                .iter()
                .any(|e| e.execution() == "halted"),
            "{source}"
        );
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
        let report = analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default(),
        )
        .unwrap();
        assert!(
            report
                .checked
                .entries
                .iter()
                .any(|e| e.execution() == "halted"),
            "{source}"
        );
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
fn returning_object(mode: u64, invalidate: bool) -> (InspectedImage, Vec<ControlProposal>) {
    let to = ContextId { core: 0, thread: 1 };
    let mut first = "{movi 1,0,0 [64]}\n{movi 2,0,6 [32]}\n{sc.cfg 0,1,2}\n".to_string();
    first += &movi(6, 2u64 << 60);
    first += "{sc.fill 0,6,0 [0]}\n{dma.wait 0,0,0}\n{movi 1,0,0}\n{movi 2,0,0 [1]}\n{dma.get 1,0,2 [1]}\n{dma.wait 1,0,0}\n";
    first += &movi(5, 1);
    first += &movi(6, (2u64 << 60) | (1u64 << 46));
    first += "{mbox.send 0,5,6}\n{ldg.wait 9,0,0}\n{mbox.recv 8,0,0}\n";
    if invalidate {
        first += "{sc.inv 0,8,0}\n";
    }
    first += "{sc.fill 0,8,0 [0]}\n{dma.wait 0,0,0}\n{sc.std 0,8,1}\n{nop.n 0,0,4}\n{sc.flush 0,0,0 [1]}\n{dma.wait 1,0,0}\n{halt 0,0,0}\n";
    let split = assembly::assemble(&first, Default::default())
        .unwrap()
        .len();
    let mut second="{mbox.recv 8,0,0}\n{movi 1,0,0}\n{movi 2,0,0 [1]}\n{dma.get 1,0,2 [0]}\n{dma.wait 0,0,0}\n".to_string();
    second += &movi(5, 0);
    second += &movi(6, 2u64 << 60);
    second += "{mbox.send 0,5,6}\n{ldg.wait 9,0,0}\n{halt 0,0,0}";
    let image = make_cache(&(first + &second), split, to, mode, 64, true);
    let mut proposals = vec![];
    for (id, target, tag) in [(FROM, to, 1), (to, FROM, 0)] {
        let (start, end) = if id == FROM {
            (0, split)
        } else {
            (split, usize::MAX)
        };
        let begin = *image
            .structure()
            .bundles()
            .iter()
            .find(|(pc, b)| {
                **pc >= start
                    && **pc < end
                    && b.instructions[0].opcode == crate::v1::Opcode::DmaWait
                    && b.instructions[0].rd == tag
            })
            .unwrap()
            .0;
        let release = *image
            .structure()
            .bundles()
            .iter()
            .find(|(pc, b)| {
                **pc >= start
                    && **pc < end
                    && b.instructions[0].opcode == crate::v1::Opcode::MboxSend
            })
            .unwrap()
            .0;
        proposals.push(ControlProposal {
            context: id,
            at_pc: begin,
            intent: ControlIntent::BeginOwnership {
                base: 0,
                target,
                dma: true,
                tag,
            },
        });
        proposals.push(ControlProposal {
            context: id,
            at_pc: release,
            intent: ControlIntent::PublishOwnership { base: 0 },
        });
    }
    (image, proposals)
}
#[test]
fn re_acquisition_requires_invalidation_of_retained_cache_copies() {
    let options = VerificationOptions {
        max_retained_bytes: 2 * 1024 * 1024 * 1024,
        max_expansions: 4_000_000,
        ..Default::default()
    };
    let p = MachineProfile::reference();
    for mode in [0, 2] {
        let (image, proposals) = returning_object(mode, true);
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        let c = graph_options(&input, &options);
        assert!(
            c.facts
                .values()
                .any(|s| s.contexts[&FROM].pc > proposals[1].at_pc
                    && matches!(s.contexts[&FROM].execution, Execution::Halted))
        );
        let state = c
            .facts
            .values()
            .find(|s| {
                s.contexts[&FROM]
                    .user_bank()
                    .resources
                    .cache
                    .as_ref()
                    .is_some_and(|c| !c.remote.is_empty())
            })
            .unwrap();
        let mut forged = state.clone();
        forged
            .contexts
            .get_mut(&FROM)
            .unwrap()
            .user_bank_mut()
            .resources
            .cache
            .as_mut()
            .unwrap()
            .remote
            .clear();
        assert!(super::checker::test_inclusion(state, &forged).is_err());
        assert_ne!(
            super::contracts::encode::state(state).unwrap(),
            super::contracts::encode::state(&forged).unwrap()
        );
        let (image, proposals) = returning_object(mode, false);
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        assert_eq!(
            analyze_state_model(&input, &options)
                .unwrap_err()
                .obligation,
            "cache ownership freshness"
        );
    }
    println!(
        "V1_CACHE_REACQUIRE positives=2 stale_rejections=2 expansion_budget=4000000 retained_mib=2048"
    );
}
#[test]
fn reduced_acquire_oracle_challenges_all_authorization_inputs() {
    let to = ContextId { core: 1, thread: 0 };
    let (image, proposals) = handoff(to, 0, "");
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p)
        .unwrap()
        .with_control_proposals(&proposals)
        .unwrap();
    let c = graph(&input);
    let source = c
        .facts
        .values()
        .find(|s| {
            s.stage == Stage::Publish(1)
                && s.contexts[&to].wait.as_ref().is_some_and(|w| {
                    w.outcome == Outcome::Success
                        && w.message.as_ref().is_some_and(|m| m.release.is_some())
                })
        })
        .unwrap();
    let target = super::kernel::successors(source, &input, &mut Names::default(), 32 * 1024 * 1024)
        .unwrap()
        .into_iter()
        .find(|e| {
            e.state
                .ownership
                .iter()
                .any(|o| matches!(o.state, Ownership::Acquired { .. }))
        })
        .unwrap()
        .state;
    for mask in 0..128 {
        let mut s = source.clone();
        // Literal protocol oracle: a grant requires all seven concrete facts.
        // No verifier transfer, domain comparison or canonicalization is called.
        let expected = mask == 127;
        if mask & 1 == 0 {
            s.ownership_receipts.clear();
        }
        let w = s.contexts.get_mut(&to).unwrap().wait.as_mut().unwrap();
        if mask & 2 == 0 {
            w.message.as_mut().unwrap().release = Some(super::request::RequestId(9999));
        }
        if mask & 4 == 0 {
            w.message.as_mut().unwrap().sender = Some(to);
        }
        if mask & 8 == 0 {
            w.message.as_mut().unwrap().value = Value::constant(0);
        }
        if mask & 16 == 0 {
            w.outcome = Outcome::Pending;
        }
        if mask & 32 == 0 {
            s.mailboxes.get_mut(&to).unwrap().clear();
        }
        if mask & 64 == 0 {
            s.stage = Stage::Issue(0);
        }
        let result = std::panic::catch_unwind(|| super::checker::test_handoff(&s, &target, &input));
        assert!(result.is_ok(), "panic mask {mask}");
        assert_eq!(result.unwrap().is_ok(), expected, "oracle mask {mask}");
    }
    println!("V1_ACQUIRE_ORACLE cases=128 accepted=1");
}
#[test]
fn user_ifetch_faults_without_staging_or_new_permissions() {
    let source = "{mov.rs 23,0,0}\n{movi 1,0,0 [4]}\n{movi 2,0,4}\n{ifetch 1,0,2 [0]}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let image = fixture::state_model_image(source, 0, false, 8);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let c = graph(&input);
    assert!(c.facts.values().any(|s| {
        s.contexts[&FROM]
            .suspended
            .as_ref()
            .is_some_and(|u| u.cause == crate::v1::diagnostic::Cause::Privilege)
    }));
    assert!(c.facts.values().all(|s| {
        s.contexts[&FROM]
            .user_bank()
            .resources
            .dma
            .iter()
            .all(Option::is_none)
    }));
    println!("V1_STAGING_PRIVILEGE rejections=1");
}
#[test]
fn full_two_core_four_context_deployment_preserves_idle_phases_and_wait_writes() {
    use fixture::{a, n, o, s};
    let p = MachineProfile::reference();
    for mode in [0, 1, 2, 3] {
        let mut source = String::new();
        let mut entries = vec![];
        let mut ranges = vec![];
        for core in 0..2 {
            for thread in 0..4 {
                let pc = assembly::assemble(&source, Default::default())
                    .unwrap()
                    .len();
                entries.push(o(vec![
                    ("core", n(core)),
                    ("entry", n(pc as u64)),
                    ("thread", n(thread)),
                ]));
                for (kind, base, bytes) in [
                    ("stack", 32768 + thread * 32768, 32768),
                    ("trap", 524288 - (thread + 1) * 4096, 4096),
                ] {
                    ranges.push(o(vec![
                        ("base", n(base)),
                        ("bytes", n(bytes)),
                        ("core", n(core)),
                        ("kind", s(kind)),
                        ("thread", n(thread)),
                    ]));
                }
                source += if thread == 0 && core == 0 {
                    "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}\n"
                } else {
                    "{movi 8,0,7}\n{nop.n 0,0,2}\n{halt 0,0,0}\n"
                };
            }
        }
        let d = o(vec![
            ("contexts", a(entries)),
            ("mode", n(mode)),
            ("ranges", a(ranges)),
            ("wait_budgets", a(vec![n(8); 4])),
        ])
        .canonical();
        let words = assembly::assemble(&source, Default::default()).unwrap();
        let image =
            InspectedImage::parse(&fixture::analysis_image(&words, b"[]", Some(&d), &p), &p)
                .unwrap();
        let input = AnalysisInputs::new(&image, &p).unwrap();
        let c = graph(&input);
        assert!(c.facts.values().any(|s| {
            s.contexts.len() == 8
                && s.contexts
                    .values()
                    .all(|c| matches!(c.execution, Execution::Halted))
        }));
        assert!(c.facts.values().any(|s| {
            s.contexts
                .values()
                .any(|c| matches!(c.execution, Execution::Waiting))
        }));
    }
    println!("V1_FULL_DEPLOYMENT modes=4 contexts=8 cores=2");
}
#[test]
fn cross_core_interrupts_preserve_latched_release_and_original_wait() {
    let options = VerificationOptions {
        max_retained_bytes: 2 * 1024 * 1024 * 1024,
        max_expansions: 4_000_000,
        ..Default::default()
    };
    let p = MachineProfile::reference();
    let to = ContextId { core: 1, thread: 0 };
    for mode in [4, 6] {
        let mut first = concat!(
            "{movi 10,0,0 [64]; movi 11,0,6 [32]}\n{sc.cfg 0,10,11}\n",
            "{movi 1,0,0}\n{movi 2,0,16}\n{ld.s 12,0,0}\n{nop.n 0,0,2}\n",
            "{cmp.ltu 2,0,2}\n{chk.s 12,0,0}\n",
            "{dma.get 1,0,2 [0]}\n{dma.wait 0,0,0}\n"
        )
        .to_string();
        first += &movi(5, 4);
        first += &movi(6, 2u64 << 60);
        first += "{mbox.send 0,5,6}\n{ldg.wait 9,0,0}\n{halt 0,0,0}\n";
        let split = assembly::assemble(&first, Default::default())
            .unwrap()
            .len();
        let source = first
            + "{movi 3,0,0 [0,0]}\n{mov.rs 16,3,0}\n{movi 2,0,1}\n{mov.rs 28,2,0}\n{mbox.recv 8,0,0}\n{halt 0,0,0}\nhandler:\n{mov.rs 28,0,0}\n{eret 0,0,0}";
        let image = make_claim(&source, split, to, mode, 16, true, None);
        let begin = *image
            .structure()
            .bundles()
            .iter()
            .find(|(_, b)| b.instructions[0].opcode == crate::v1::Opcode::DmaWait)
            .unwrap()
            .0;
        let release = *image
            .structure()
            .bundles()
            .iter()
            .find(|(_, b)| b.instructions[0].opcode == crate::v1::Opcode::MboxSend)
            .unwrap()
            .0;
        let proposals = [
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
        ];
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        let c = graph_options(&input, &options);
        assert!(c.facts.values().any(|s| {
            s.contexts[&to]
                .suspended
                .as_ref()
                .and_then(|u| u.wait.as_ref())
                .is_some_and(|w| w.message.as_ref().is_some_and(|m| m.release.is_some()))
        }));
        assert!(c.facts.values().any(|s| {
            s.ownership
                .iter()
                .any(|o| matches!(o.state,Ownership::Acquired{to:t,..} if t==to))
                && s.contexts[&to].special.irq_mask == 0
        }));
        drop(c);
        let report = analyze_state_model(&input, &options).unwrap();
        let digest = report.checked.resume_contracts.contracts()[0].digest();
        let image = make_claim(&source, split, to, mode, 16, true, Some(digest));
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        let approval = verify_v1(&input, &options).unwrap();
        execute_interrupted_handoff(approval, to, mode);
    }
    println!(
        "V1_CROSS_CORE_INTERRUPT modes=2 persisted_contracts=2 latched_release_preserved=true expansion_budget=4000000 retained_mib=2048"
    );
}

fn execute_interrupted_handoff(approval: VerifiedDeployment, to: ContextId, mode: u64) {
    use crate::v1::{
        cycle::CycleSimulator,
        diagnostic::{TagIdentity, TagKind},
        execution::{
            AddressSpace, EventKind, ExecutionBinding, ExecutionStop, ExternalEvent, MemoryBytes,
            Replay, RequestKey, RequestOutcome, Scenario, TraceKind,
        },
        functional::Functional,
        install::Installer,
    };
    let mut cycle = Installer::new(CycleSimulator::default()).unwrap();
    let mut functional = Installer::new(Functional::default()).unwrap();
    let a = cycle.activate(approval.clone()).unwrap();
    let b = functional.activate(approval).unwrap();
    let (dma_cycle, send_cycle) = if mode == 4 { (12, 25) } else { (41, 58) };
    let producer = RequestKey {
        context: FROM,
        tag: TagIdentity {
            bank: TagKind::Dma,
            index: 0,
            generation: 1,
        },
        sequence: 1,
    };
    let send = RequestKey {
        context: FROM,
        tag: TagIdentity {
            bank: TagKind::Async,
            index: 0,
            generation: 1,
        },
        sequence: 2,
    };
    let response = |cycle, request| ExternalEvent {
        cycle,
        kind: EventKind::Response {
            request,
            outcome: RequestOutcome::Success(vec![]),
        },
    };
    let interrupt = |cycle, high| ExternalEvent {
        cycle,
        kind: EventKind::InterruptLevel {
            context: to,
            line: 0,
            high,
        },
    };
    let initial: Vec<u8> = (0..16).collect();
    let scenario = Scenario {
        binding: ExecutionBinding::installed(&a),
        initial_memory: vec![MemoryBytes {
            space: AddressSpace::Dram,
            base: 0,
            bytes: initial.clone(),
        }],
        events: vec![
            response(dma_cycle, producer),
            response(send_cycle, send),
            interrupt(send_cycle, true),
            interrupt(send_cycle + 1, false),
        ],
    };
    let mut first = Replay::new(&scenario, &a).unwrap();
    let mut second = Replay::new(&scenario, &b).unwrap();
    first.start(cycle.backend_mut()).unwrap();
    second.start(functional.backend_mut()).unwrap();
    let mut publication = None;
    for boundary in 0..100 {
        let mut actual = cycle.backend_mut().replay_step(&a, &mut first).unwrap();
        let mut expected = functional
            .backend_mut()
            .replay_step(&b, &mut second)
            .unwrap();
        for trace in [&mut actual.trace, &mut expected.trace] {
            for item in trace {
                if let TraceKind::Fault(f) = &mut item.event {
                    f.message.clear();
                }
            }
        }
        assert_eq!(
            actual.trace, expected.trace,
            "mode {mode}, cycle {boundary}"
        );
        assert_eq!(actual.stop, expected.stop, "mode {mode}, cycle {boundary}");
        if boundary == send_cycle {
            let state = cycle.backend().snapshot(&a).unwrap();
            let receiver = state.contexts.iter().find(|c| c.context == to).unwrap();
            let saved = receiver
                .suspended
                .as_ref()
                .expect("interrupt precedes wait publication");
            assert_eq!(saved.fault.detected_cycle, send_cycle);
            assert_eq!(
                saved.latched_message.as_ref().unwrap().ownership_release,
                Some(producer)
            );
            assert_eq!(saved.wait.as_ref().unwrap().publication_cycle, None);
            assert_eq!(state.mailboxes, [saved.latched_message.clone().unwrap()]);
            assert!(
                state
                    .ownership
                    .iter()
                    .any(|o| o.pending == Some((FROM, to, producer)) && o.holder.is_none())
            );
        }
        for item in actual.trace {
            if item.context == to
                && matches!(item.event, TraceKind::WaitPublication { sequence: 1 })
            {
                assert!(publication.replace(item.cycle).is_none());
            }
        }
        if let Some(stop) = actual.stop {
            assert_eq!(stop, ExecutionStop::Halted);
            first.finish().unwrap();
            second.finish().unwrap();
            let final_state = cycle.backend().snapshot(&a).unwrap();
            assert_eq!(final_state, functional.backend().snapshot(&b).unwrap());
            assert_eq!(final_state.contexts[1].bank.registers.scalar[8], 2 << 60);
            assert_eq!(
                final_state.contexts[0].bank.cache_config,
                Some((4096, 64, 1))
            );
            assert_eq!(&final_state.memory[0].bytes[..16], initial);
            assert!(final_state.mailboxes.is_empty());
            assert!(final_state.ownership.iter().any(|o| o.location.space
                == AddressSpace::Local(0)
                && o.location.base == 0
                && o.holder == Some(to)
                && o.pending.is_none()));
            assert_eq!(
                publication,
                Some(send_cycle + if mode == 4 { 3 } else { 7 })
            );
            return;
        }
    }
    panic!("interrupted handoff did not halt in mode {mode}");
}
#[test]
fn remote_dma_families_protect_physical_receivers_and_ordered_copy_overlaps() {
    let p = MachineProfile::reference();
    let to = ContextId { core: 1, thread: 0 };
    let scalar = "{movi 1,0,0 [512]}\n{movi 2,0,16}\n";
    let lists = "{movi 3,0,0 [512]}\n{st.lsd 8,3,0}\n{addi 9,8,8}\n{st.lsd 9,3,0 [0,8]}\n{movi 1,0,32 [512]}\n{movi 2,0,2}\n{movi 4,0,8}\n";
    for (index, (prefix, command, op)) in [
        (scalar, "{dma.get 1,8,2 [0]}", crate::v1::Opcode::DmaGet),
        (scalar, "{dma.put 8,1,2 [0]}", crate::v1::Opcode::DmaPut),
        (
            "{addi 1,8,4}\n{movi 2,0,12}\n",
            "{dma.copy 1,8,2 [0]}",
            crate::v1::Opcode::DmaCopy,
        ),
        (
            "{addi 9,8,8}\n{movi 1,0,0 [512]}\n{movi 2,0,2}\n{movi 4,0,8}\n{movi 5,0,56}\n",
            "{dma.get2d 1,9,2 [0xa20]}",
            crate::v1::Opcode::DmaGet2d,
        ),
        (
            lists,
            "{dma.gather 1,3,2 [0x20]}",
            crate::v1::Opcode::DmaGather,
        ),
        (
            lists,
            "{dma.scatter 1,3,2 [0x20]}",
            crate::v1::Opcode::DmaScatter,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let consumer = format!("{prefix}{command}\n{{dma.wait 0,0,0}}");
        let (image, proposals) = handoff(to, if index % 2 == 0 { 0 } else { 2 }, &consumer);
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        let c = graph(&input);
        assert!(c.facts.values().any(|s| {
            s.contexts[&to].bank.resources.dma[0]
                .as_ref()
                .is_some_and(|q| {
                    q.operation == op
                        && q.leases
                            .iter()
                            .any(|f| f.space == Space::Local(0) && f.bytes >= 8)
                })
        }));
        assert!(
            c.facts
                .values()
                .any(|s| matches!(s.contexts[&to].execution, Execution::Halted)),
            "{op:?}"
        );
    }
    println!("V1_REMOTE_DMA_FAMILY positives=6 ordered_overlap_copies=1 negative_stride_rows=1");
}
#[test]
fn stale_equal_payload_and_enqueue_acknowledgement_cannot_acquire() {
    let p = MachineProfile::reference();
    let to = ContextId { core: 1, thread: 0 };
    for mode in [0, 2] {
        let mut first = movi(5, 4)
            + &movi(6, 2u64 << 60)
            + "{mbox.send 1,5,6}\n{ldg.wait 9,1,0}\n{movi 1,0,0}\n{movi 2,0,16}\n{dma.get 1,0,2 [0]}\n{dma.wait 0,0,0}\n";
        let release = assembly::assemble(&first, Default::default())
            .unwrap()
            .len();
        first += "{mbox.send 0,5,6}\n{ldg.wait 9,0,0}\n{halt 0,0,0}\n";
        let split = assembly::assemble(&first, Default::default())
            .unwrap()
            .len();
        let source = first + "{mbox.recv 8,0,0}\n{ldg.async 0,8,0}\n{ldg.wait 9,0,0}\n{halt 0,0,0}";
        let image = make(&source, split, to, mode);
        let begin = *image
            .structure()
            .bundles()
            .iter()
            .find(|(_, b)| b.instructions[0].opcode == crate::v1::Opcode::DmaWait)
            .unwrap()
            .0;
        let proposals = [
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
        ];
        let input = AnalysisInputs::new(&image, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        assert!(
            analyze_state_model(&input, &Default::default())
                .unwrap_err()
                .obligation
                .contains("ownership")
        );
    }
    println!("V1_STALE_MAILBOX rejections=2");
}
#[test]
fn known_address_faults_cannot_hide_reads_of_future_results() {
    let p = MachineProfile::reference();
    let prefix = "{movi 1,0,63}\n{mul 2,1,1}\n";
    let image = fixture::state_model_image(
        &(prefix.to_string() + "{ld.lsd 8,2,0}\n{halt 0,0,0}"),
        0,
        false,
        8,
    );
    assert_eq!(
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation,
        "register readiness"
    );
    let image = fixture::state_model_image(
        &(prefix.to_string() + "{nop.n 0,0,4}\n{ld.lsd 8,2,0}\n{halt 0,0,0}"),
        0,
        false,
        8,
    );
    let c = graph(&AnalysisInputs::new(&image, &p).unwrap());
    assert!(c.facts.values().any(|s| {
        s.contexts[&FROM]
            .suspended
            .as_ref()
            .is_some_and(|u| u.cause == crate::v1::diagnostic::Cause::Data)
    }));
    let image = fixture::state_model_image(
        &(prefix.to_string() + "{(p1) ld.lsd 8,2,0}\n{nop.n 0,0,4}\n{halt 0,0,0}"),
        0,
        false,
        8,
    );
    graph(&AnalysisInputs::new(&image, &p).unwrap());
    let image = fixture::state_model_image(
        "{br.call @callee}\n{halt 0,0,0}\ncallee:\n{ld.lsd 8,0,0; bset 0,0,0}\n{br.ret 0,0,0}",
        0,
        false,
        8,
    );
    assert_eq!(
        analyze_state_model(
            &AnalysisInputs::new(&image, &p).unwrap(),
            &Default::default()
        )
        .unwrap_err()
        .obligation,
        "quiet point"
    );
    println!("V1_FAULT_OPERAND_READY positives=2 early_rejections=1 quiet_rejections=1");
}
#[test]
fn aligned_word_facts_publish_at_the_fixed_boundary() {
    let image = fixture::state_model_image("{st.lsd 0,0,0}\n{halt 0,0,0}", 0, false, 8);
    let p = MachineProfile::reference();
    let input = AnalysisInputs::new(&image, &p).unwrap();
    let c = graph(&input);
    assert!(c.facts.values().any(
        |s| s.cores[0].pending_words.get(&0) == Some(&0) && !s.cores[0].words.contains_key(&0)
    ));
    assert!(
        c.facts
            .values()
            .any(|s| s.cores[0].pending_words.is_empty() && s.cores[0].words.get(&0) == Some(&0))
    );
    let (key, _) = c
        .facts
        .iter()
        .find(|(_, s)| s.cores[0].pending_words.contains_key(&0))
        .unwrap();
    let mut bad = c.clone();
    bad.facts.get_mut(key).unwrap().cores[0].words.insert(0, 0);
    assert!(
        check(
            &bad,
            &input,
            &mut Budget::new(&Default::default()).unwrap(),
            &mut Names::default()
        )
        .is_err()
    );
    println!("V1_MEMORY_PUBLICATION positives=2 premature_fact_rejections=1");
}
#[test]
fn send_errors_preserve_atomic_enqueues_and_acquire_authority() {
    let p = MachineProfile::reference();
    let to = ContextId { core: 1, thread: 0 };
    let (image, proposals) = handoff(to, 0, "");
    let input = AnalysisInputs::new(&image, &p)
        .unwrap()
        .with_control_proposals(&proposals)
        .unwrap();
    let c = graph(&input);
    let committed = |s: &AnalysisState| {
        s.contexts[&FROM].user_bank().resources.tags[0]
            .as_ref()
            .is_some_and(|q| {
                q.operation == crate::v1::Opcode::MboxSend
                    && q.status == super::request::RequestStatus::ERROR
                    && q.progress.confirmed.singleton() == Some(8)
                    && q.progress.irreversible
            })
    };
    assert!(
        c.facts
            .values()
            .any(|s| committed(s) && !s.mailboxes[&to].is_empty())
    );
    assert!(c.facts.values().any(|s| {
        committed(s)
            && s.ownership
                .iter()
                .any(|o| matches!(o.state,Ownership::Acquired{to:t,..} if t==to))
    }));
    assert!(
        c.facts
            .values()
            .filter(|s| s.contexts[&FROM].user_bank().resources.tags[0]
                .as_ref()
                .is_some_and(|q| q.operation == crate::v1::Opcode::MboxSend
                    && q.status == super::request::RequestStatus::ERROR
                    && q.progress.confirmed.singleton() == Some(0)))
            .all(|s| !s
                .ownership
                .iter()
                .any(|o| matches!(o.state, Ownership::Acquired { .. })))
    );
    println!("V1_MAILBOX_ERROR positives=3 atomic_prefixes=2 rollback_allowed=false");
}
#[test]
fn different_images_share_one_checked_remote_handoff_protocol() {
    use crate::v1::{
        deployment_image::InspectedDeployment,
        metadata::{Json, parse_canonical},
    };
    let p = MachineProfile::reference();
    let to = ContextId { core: 1, thread: 0 };
    let reentry = |image: &InspectedImage| {
        let region = &image.regions()[0];
        let words: Vec<_> = region
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        let entry = image
            .deployment()
            .entries()
            .iter()
            .find(|e| e.context == to)
            .unwrap()
            .pc;
        let mut manifest = parse_canonical(image.manifest())
            .unwrap()
            .object()
            .unwrap()
            .clone();
        manifest.insert("entry".into(), Json::Number(entry as u64));
        let file = fixture::build_profile(
            &words,
            None,
            image.proof_inputs().bytes(),
            Some(image.deployment().bytes()),
            &p,
            |m| *m = manifest,
        );
        InspectedImage::parse(&file, &p).unwrap()
    };
    for mode in [0, 2] {
        let (left, proposals) = handoff(to, mode, "");
        let (right, _) = handoff(
            to,
            mode,
            "{movi 30,0,7}\n{ldg.async 0,8,0}\n{ldg.wait 10,0,0}",
        );
        let right = reentry(&right);
        let joint =
            InspectedDeployment::from_images(vec![(0, left.clone()), (1, right)], &p).unwrap();
        let input = AnalysisInputs::deployment_inputs(&joint, &p)
            .unwrap()
            .with_control_proposals(&proposals)
            .unwrap();
        let report = analyze_state_model(&input, &Default::default()).unwrap();
        assert!(report.unresolved_obligations.is_empty());
        assert!(!report.checked.producer_evidence.sites().is_empty());
        assert!(report.checked.entries.iter().any(|e| e.context() == to));
        // Discarding the independently checked ownership protocol cannot retain
        // permission for the remote receiver, even with otherwise identical code.
        let rejected = AnalysisInputs::deployment_inputs(&joint, &p).unwrap();
        assert!(analyze_state_model(&rejected, &Default::default()).is_err());
        // A stale annotation/proposal cannot be borrowed from another image's PC.
        let mut stale = proposals;
        stale[0].context = to;
        if let Ok(input) = AnalysisInputs::deployment_inputs(&joint, &p)
            .unwrap()
            .with_control_proposals(&stale)
        {
            assert!(analyze_state_model(&input, &Default::default()).is_err());
        }
    }
    println!("V1_JOINT_HANDOFF positives=2 protocol_rejections=2 stale_rejections=2");
}
