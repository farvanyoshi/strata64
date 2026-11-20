//! Architectural reset specification expressed independently of inference reset.
use super::super::time::Countdown;
use super::*;
use std::collections::VecDeque;
fn zero() -> Value {
    Value {
        range: super::super::domain::WordRange::constant(0),
        poison: false,
        dependencies: BTreeSet::new(),
        affine: None,
    }
}
fn bank() -> BankFacts {
    BankFacts {
        registers: RegisterFacts {
            scalar: std::array::from_fn(|_| zero()),
            vector: std::array::from_fn(|_| zero()),
            branch: std::array::from_fn(|_| zero()),
            predicates: std::array::from_fn(|p| Predicate {
                truth: if p == 0 { 2 } else { 1 },
                condition: None,
                requirements: std::array::from_fn(|_| vec![]),
                dependencies: BTreeSet::new(),
            }),
            exclusive: BTreeSet::new(),
            exhaustive: BTreeSet::new(),
            lc: zero(),
            ec: zero(),
            rrb: 0,
            ready: BTreeMap::new(),
            ports: [[0; 17]; 7],
            preparations: std::array::from_fn(|_| None),
        },
        resources: ResourceFacts {
            tags: std::array::from_fn(|_| None),
            dma: std::array::from_fn(|_| None),
            stores: vec![],
            commit: vec![],
            store_values: vec![],
            commit_values: vec![],
            commit_remaining: 0,
            cache: None,
            act: vec![],
            act_possible: BTreeSet::new(),
            speculation: BTreeMap::new(),
        },
        supervisor: true,
        handler: false,
    }
}
pub(super) fn derive(input: &AnalysisInputs<'_>) -> AnalysisState {
    let p = input.profile();
    let d = input.deployment();
    AnalysisState {
        identity: input.identity(),
        contexts: d
            .entries()
            .iter()
            .map(|e| {
                (
                    e.context,
                    ContextFacts {
                        pc: e.pc,
                        entry: EntryKind::Bootstrap,
                        bank: bank(),
                        execution: Execution::Delay(Countdown::exact(p.fetch_startup as u64)),
                        wait: None,
                        suspended: None,
                        special: SpecialFacts {
                            tvec: 0,
                            epc: 0,
                            retry: false,
                            alternate: false,
                            irq_mask: 0,
                            irq_may: 0,
                            irq_must: 0,
                            budgets: d.waits(),
                            selector: None,
                        },
                    },
                )
            })
            .collect(),
        cores: (0..p.cores())
            .map(|core| CoreFacts {
                words: BTreeMap::new(),
                pending_words: BTreeMap::new(),
                partition_words: BTreeSet::new(),
                owner: d
                    .entries()
                    .iter()
                    .find(|e| e.context.core == core)
                    .map(|e| e.context.thread),
                cursor: 0,
                ports: [[0; 17]; 7],
                dma_available: Some(p.local_ports().dma_bytes),
                dma_cursor: 0,
                commit_used: [false; 4],
            })
            .collect(),
        ownership: d
            .ranges()
            .iter()
            .map(|r| OwnedObject {
                core: r.context.core,
                base: r.base,
                bytes: r.bytes,
                kind: r.kind,
                state: Ownership::Owned(r.context),
            })
            .collect(),
        mailboxes: (0..p.cores())
            .flat_map(|core| {
                (0..p.contexts()).map(move |thread| (ContextId { core, thread }, VecDeque::new()))
            })
            .collect(),
        stage: Stage::Issue(0),
        phase: 0,
        policies: BTreeSet::new(),
        control_applied: BTreeSet::new(),
        ownership_receipts: BTreeSet::new(),
    }
}
