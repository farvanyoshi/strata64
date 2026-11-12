//! Encoded issue, completion, and cancellation witnesses for the request ISA.
use super::{
    analysis::{Budget, Certificate, infer},
    checker,
    inputs::AnalysisInputs,
    model::{Space, TagAction},
    request::{Names, RequestStatus},
    state::{Execution, WaitKind},
    tests::fixture,
    *,
};
use crate::v1::{
    Bank, Opcode, Register, assembly, deployment::ContextId, diagnostic::Cause,
    image::InspectedImage, profile::MachineProfile,
};

const ID: ContextId = ContextId { core: 0, thread: 0 };

pub(super) fn checked_graph(input: &AnalysisInputs<'_>) -> Certificate {
    let mut budget = Budget::new(&Default::default()).unwrap();
    let mut names = Names::default();
    let cert = infer(input, &mut budget, &mut names).unwrap_or_else(|e| panic!("{e}"));
    checker::check(&cert, input, &mut budget, &mut names).unwrap_or_else(|e| panic!("{e}"));
    cert
}

fn pc(prefix: &str) -> usize {
    assembly::assemble(prefix, Default::default())
        .unwrap()
        .len()
}

fn rejected(source: &str, obligation: &str) {
    let image = fixture::state_model_image(source, 0, false, 8);
    let err = analyze_v1(&image, &MachineProfile::reference(), &Default::default())
        .err()
        .unwrap_or_else(|| panic!("{obligation} accepted: {source}"));
    assert_eq!(err.obligation, obligation, "{err}");
}

#[test]
fn async_issue_captures_each_lexical_operand_and_allocates_no_register_result() {
    let profile = MachineProfile::reference();
    let prefix = "{movi 1,0,16}\n{movi 2,0,21}\n{movi 4,0,27}\n";
    let site = pc(prefix);
    for (op, mnemonic, fields, operands) in [
        (Opcode::LdgAsync, "ldg.async", "3,1,0", vec![16, 0]),
        (Opcode::Stg, "stg", "3,1,2", vec![16, 21]),
        (Opcode::AmoAdd, "amo.add", "3,1,2", vec![16, 21]),
        (Opcode::AmoCas, "amo.cas", "3,1,2 [4]", vec![16, 21, 27]),
        (Opcode::AmoSwap, "amo.swap", "3,1,2", vec![16, 21]),
        (Opcode::MboxSend, "mbox.send", "3,0,2", vec![0, 21]),
    ] {
        let command = format!("{{{mnemonic} {fields}}}\n");
        let tail = "{ldg.wait 8,3,0}\n{halt 0,0,0}";
        let source = format!("{prefix}{command}{tail}");
        super::local_memory_audit::check_issue(&source, site, &profile, |edges| {
            let [edge] = edges else {
                panic!("expected one active issue of {op:?}")
            };
            let c = &edge.state.contexts[&ID];
            let q = c.bank.resources.tags[3].as_ref().unwrap();
            assert_eq!(q.operation, op);
            assert_eq!(q.status, RequestStatus::PENDING);
            assert!(!q.eligible);
            assert!(q.identity.is_some());
            assert_eq!(q.site, site);
            assert_eq!(
                q.operands
                    .iter()
                    .map(|v| v.range.singleton().unwrap())
                    .collect::<Vec<_>>(),
                operands
            );
            assert!(q.operands.iter().all(|v| !v.poison));
            assert_eq!(q.extent.singleton(), Some(8));
            assert_eq!(q.progress.confirmed.singleton(), Some(0));
            assert!(!q.progress.irreversible);
            assert!(q.leases.is_empty());
            assert!(c.bank.registers.ready.is_empty());
            assert_eq!(c.bank.r(3).range.singleton(), Some(0));
            assert!(edge.state.mailboxes[&ID].is_empty());

            let mut forged = edge.state.clone();
            let capture = &mut forged.contexts.get_mut(&ID).unwrap().bank.resources.tags[3]
                .as_mut()
                .unwrap()
                .operands[0];
            capture.range = super::domain::WordRange::constant(99);
            assert!(checker::test_inclusion(&edge.state, &forged).is_err());
        });
        let image = fixture::state_model_image(&source, 0, false, 5);
        let cert = checked_graph(&AnalysisInputs::new(&image, &profile).unwrap());
        for status in [RequestStatus::SUCCESS, RequestStatus::ERROR] {
            assert!(
                cert.facts.values().any(|s| {
                    s.contexts[&ID].user_bank().resources.tags[3]
                        .as_ref()
                        .is_some_and(|q| {
                            q.status.bits() & status.bits() != 0
                                && (status != RequestStatus::SUCCESS
                                    || q.progress.confirmed.contains(8)
                                        && q.progress.irreversible == (op != Opcode::LdgAsync))
                        })
                }),
                "missing {status:?} response for {op:?}"
            );
        }
        rejected(&format!("{prefix}{command}{command}{tail}"), "tag lifetime");
        if op != Opcode::MboxSend {
            let invalid = source.replacen("1,0,16", "1,0,1", 1);
            super::local_memory_audit::check_issue(&invalid, site, &profile, |edges| {
                let [edge] = edges else {
                    panic!("unaligned global command issued: {op:?}")
                };
                let c = edge.state.contexts[&ID].suspended.as_ref().unwrap();
                assert_eq!(c.cause, Cause::Data);
                assert!(c.bank.resources.tags[3].is_none());
            });
        }
    }
}

#[test]
fn dma_issue_captures_descriptor_geometry_and_reserves_exact_local_envelopes() {
    let profile = MachineProfile::reference();
    let fixed = "{movi 1,0,0 [1]}\n{movi 2,0,16}\n{movi 3,0,16}\n{movi 4,0,8}\n{movi 5,0,56}\n{movi 6,0,0 [2]}\n{movi 7,0,0 [3]}\n{movi 10,0,0 [4]}\n{st.lsd 2,6,0}\n{st.lsd 7,6,0 [0,8]}\n";
    let local = Space::Local(0);
    let instruction = Space::Instruction(0);
    for (op, command, count, captures, leases, inbound) in [
        (
            Opcode::DmaGet,
            "{dma.get 1,2,3 [0]}",
            16,
            vec![16, 16, 64],
            vec![(local, 64, 16, true)],
            true,
        ),
        (
            Opcode::DmaPut,
            "{dma.put 7,1,3 [0]}",
            16,
            vec![64, 16, 192],
            vec![(local, 64, 16, false)],
            false,
        ),
        (
            Opcode::DmaCopy,
            "{dma.copy 7,2,3 [0]}",
            16,
            vec![16, 16, 192],
            vec![],
            false,
        ),
        (
            Opcode::DmaGet2d,
            "{dma.get2d 1,2,3 [0xa20]}",
            2,
            vec![16, 2, 64, 8, u64::MAX - 7],
            vec![(local, 64, 16, true)],
            true,
        ),
        (
            Opcode::DmaGather,
            "{dma.gather 1,6,3 [0x20]}",
            2,
            vec![128, 2, 64, 8],
            vec![(local, 64, 16, true), (local, 128, 16, false)],
            true,
        ),
        (
            Opcode::DmaScatter,
            "{dma.scatter 1,6,3 [0x20]}",
            2,
            vec![128, 2, 64, 8],
            vec![(local, 64, 16, false), (local, 128, 16, false)],
            false,
        ),
        (
            Opcode::Ifetch,
            "{ifetch 10,2,3 [0]}",
            16,
            vec![16, 16, 256],
            vec![(instruction, 256, 16, true)],
            true,
        ),
    ] {
        let prefix = fixed.replace("3,0,16", &format!("3,0,{count}"));
        let site = pc(&prefix);
        let tail = "{dma.wait 0,0,0}\n{halt 0,0,0}";
        let source = format!("{prefix}{command}\n{tail}");
        super::local_memory_audit::check_issue(&source, site, &profile, |edges| {
            let issued: Vec<_> = edges
                .iter()
                .filter(|e| e.state.contexts[&ID].suspended.is_none())
                .collect();
            let [edge] = issued.as_slice() else {
                panic!("missing active {op:?}")
            };
            let c = &edge.state.contexts[&ID];
            let q = c.bank.resources.dma[0].as_ref().unwrap();
            assert_eq!(q.operation, op);
            assert_eq!(q.status, RequestStatus::PENDING);
            assert!(!q.eligible);
            assert_eq!(q.site, site);
            assert_eq!(
                q.operands
                    .iter()
                    .map(|v| v.range.singleton().unwrap())
                    .collect::<Vec<_>>(),
                captures
            );
            assert_eq!(q.bytes, 16);
            assert_eq!(q.extent.singleton(), Some(16));
            assert_eq!(
                q.publication_extent().singleton(),
                Some(if inbound { 16 } else { 0 })
            );
            let blocks = matches!(op, Opcode::DmaGather | Opcode::DmaScatter);
            assert_eq!(q.progress.blocks, blocks);
            assert_eq!(q.progress_bound(), if blocks { 2 } else { 16 });
            assert_eq!(
                q.leases
                    .iter()
                    .map(|f| (f.space, f.starts.singleton().unwrap(), f.bytes, f.write))
                    .collect::<Vec<_>>(),
                leases
            );
            assert!(c.bank.registers.ready.is_empty());
            if !q.leases.is_empty() {
                let mut forged = edge.state.clone();
                forged.contexts.get_mut(&ID).unwrap().bank.resources.dma[0]
                    .as_mut()
                    .unwrap()
                    .leases
                    .pop();
                assert!(checker::test_inclusion(&edge.state, &forged).is_err());
            }
        });
        rejected(
            &format!("{prefix}{command}\n{command}\n{tail}"),
            "tag lifetime",
        );

        // Endpoint values are deliberately unusable if a byte were touched.
        let zero = "{movi 1,0,63}\n{movi 2,0,63}\n{movi 6,0,63}\n{movi 7,0,63}\n{movi 10,0,63}\n";
        let source = format!("{zero}{command}\n{tail}");
        super::local_memory_audit::check_issue(&source, pc(zero), &profile, |edges| {
            let [edge] = edges else {
                panic!("zero transfer {op:?} should allocate without an endpoint fault")
            };
            let q = edge.state.contexts[&ID].bank.resources.dma[0]
                .as_ref()
                .unwrap();
            assert_eq!(q.bytes, 0);
            assert!(q.leases.iter().all(|f| f.empty()));
            assert!(matches!(q.action, TagAction::Ordinary));
        });
    }
}

#[test]
fn fence_waits_and_mailbox_publish_only_at_their_declared_boundaries() {
    let profile = MachineProfile::reference();
    let prefix = "{movi 1,0,7}\n{st.lsd 1,0,0}\n{mov.rs 4,1,0}\n{stg 0,0,0}\n{movi 2,0,8}\n{dma.get 0,0,2 [0]}\n";
    let fence = pc(prefix);
    let source =
        format!("{prefix}{{fence 0,0,0}}\n{{ldg.wait 32,0,0}}\n{{dma.wait 0,0,0}}\n{{halt 0,0,0}}");
    for mode in 0..4 {
        let image = fixture::state_model_image(&source, mode, false, 4);
        let input = AnalysisInputs::new(&image, &profile).unwrap();
        let cert = checked_graph(&input);
        let mut seen = [false; 4];
        for s in cert.facts.values() {
            let c = &s.contexts[&ID];
            if c.suspended.is_some() {
                continue;
            }
            let r = &c.bank.resources;
            if let Some(w) = c.wait.as_ref() {
                let expected = (mode & 1 != 0).then_some(4);
                assert_eq!(w.original_budget, expected);
                assert_eq!(s.cores[0].words.get(&0), Some(&7));
                match w.kind {
                    WaitKind::Fence => {
                        assert_eq!(w.pc, fence);
                        assert_eq!(w.fence.len(), 2);
                        assert!(w.destination.is_none());
                        seen[0] = true;
                    }
                    WaitKind::Async => {
                        assert_eq!(w.destination, Some(Register::new(Bank::Scalar, 39)));
                        assert_eq!(w.request, r.tags[0].as_ref().unwrap().identity);
                        assert!(r.dma[0].is_some());
                        assert_eq!(r.tags[0].as_ref().unwrap().status, RequestStatus::SUCCESS);
                        seen[1] = true;
                    }
                    WaitKind::Dma => {
                        assert!(r.tags[0].is_none() && w.destination.is_none());
                        assert_eq!(w.request, r.dma[0].as_ref().unwrap().identity);
                        seen[2] = true;
                    }
                    WaitKind::Mailbox => unreachable!(),
                }
            }
            if matches!(c.execution, Execution::Halted) {
                assert!(r.dma[0].is_none() && r.tags[0].is_none());
                assert!(!s.cores[0].words.contains_key(&0));
                seen[3] = true;
            }
        }
        assert!(
            seen.into_iter().all(|s| s),
            "missing wait boundary in mode {mode}"
        );
    }
    rejected("{ldg.wait 8,0,0}\n{halt 0,0,0}", "wait lifetime");
    rejected("{dma.wait 0,0,0}\n{halt 0,0,0}", "wait lifetime");
    rejected(
        "{ldg.async 0,0,0}\n{fence 0,0,0}\n{halt 0,0,0}",
        "quiet point",
    );

    let source =
        "{movi 8,0,23}\n{mbox.send 0,0,8}\n{ldg.wait 9,0,0}\n{mbox.recv 10,0,0}\n{halt 0,0,0}";
    let image = fixture::state_model_image(source, 1, false, 4);
    let input = AnalysisInputs::new(&image, &profile).unwrap();
    let cert = checked_graph(&input);
    let mut latched = false;
    let mut published = false;
    for s in cert.facts.values() {
        let c = &s.contexts[&ID];
        if c.suspended.is_some() {
            continue;
        }
        if let Some(w) = &c.wait
            && w.kind == WaitKind::Mailbox
        {
            assert_eq!(c.bank.r(10).range.singleton(), Some(0));
            if let Some(message) = &w.message {
                assert_eq!(s.mailboxes[&ID].front().unwrap().identity, message.identity);
                assert_eq!(message.value.range.singleton(), Some(23));
                latched = true;
            }
        }
        if matches!(c.execution, Execution::Halted) {
            assert_eq!(c.bank.r(10).range.singleton(), Some(23));
            assert!(s.mailboxes[&ID].is_empty());
            published = true;
        }
    }
    assert!(latched && published);
}

#[test]
fn tag_cancel_discards_the_saved_generation_and_retains_error_history() {
    let profile = MachineProfile::reference();
    for (command, wait, discard, dma) in [
        (
            "{stg 0,0,0}",
            "{ldg.wait 8,0,0}",
            "{tag.cancel 0,0,0}",
            false,
        ),
        (
            "{dma.get 1,0,2 [0]}",
            "{dma.wait 0,0,0}",
            "{tag.cancel 0,1,0}",
            true,
        ),
    ] {
        let source = format!(
            "{{movi 1,0,0 [0,0]}}\n{{mov.rs 16,1,0}}\n{{movi 2,0,8}}\n{command}\n{wait}\n{{halt 0,0,0}}\nhandler:\n{discard}\n{{halt 0,0,0}}"
        );
        let image: InspectedImage = fixture::state_model_image(&source, 0, true, 8);
        let input = AnalysisInputs::new(&image, &profile).unwrap();
        let cert = checked_graph(&input);
        let mut seen = false;
        for s in cert.facts.values() {
            let c = &s.contexts[&ID];
            let Some(saved) = c.suspended.as_ref() else {
                continue;
            };
            if !matches!(c.execution, Execution::Halted) || !c.bank.handler {
                continue;
            }
            let fail = saved.failure.as_ref().unwrap();
            assert_eq!(saved.cause, Cause::External);
            assert_eq!(fail.dma, dma);
            let record = saved
                .discarded
                .iter()
                .find(|r| r.identity == fail.identity)
                .unwrap();
            assert_eq!(record.progress, fail.progress);
            assert_eq!(record.status, RequestStatus::ERROR);
            assert!(s.request(ID, fail.identity).is_none());
            assert!(
                saved.bank.resources.dma[0].is_none() && saved.bank.resources.tags[0].is_none()
            );
            seen = true;
        }
        assert!(seen, "no active discard for {discard}");
    }
}
