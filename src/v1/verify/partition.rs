//! Typed worklist indexes. Equality is never a substitute for fact inclusion.
use super::{model::*, request::RequestId, state::*};
use crate::v1::{
    Opcode,
    deployment::{ContextId, RangeKind},
    effects::Register,
};
use std::collections::{BTreeMap, BTreeSet};
type CoreShape = (
    Option<u8>,
    u8,
    Option<u32>,
    usize,
    [bool; 4],
    Vec<(u64, Option<u64>, Option<u64>)>,
);
type FrameHeader = (u64, Option<u64>, Option<u64>, Option<u64>, Option<u64>);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FrameShape {
    context: ContextId,
    sp: u64,
    continuation: u64,
    headers: Vec<FrameHeader>,
}

type QueueShape = (ContextId, Vec<(u128, Option<ContextId>, Option<u128>)>);
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct PartitionKey {
    stage: Stage,
    phase: u8,
    cores: Vec<CoreShape>,
    contexts: Vec<(ContextId, ContextShape)>,
    frames: Vec<FrameShape>,
    ownership: Vec<(u8, u64, u64, RangeKind, OwnerShape)>,
    messages: Vec<QueueShape>,
    policies: BTreeSet<String>,
    controls: BTreeSet<usize>,
    receipts: BTreeSet<u128>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ContextShape {
    pc: usize,
    entry: EntryKind,
    execution: (u8, u8),
    bank: BankShape,
    wait: Option<WaitShape>,
    suspended: Option<SuspensionShape>,
    special: SpecialFacts,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SuspensionShape {
    pc: usize,
    origin_pc: usize,
    handler_entry: Option<usize>,
    cause: u8,
    retry: bool,
    resume: EntryKind,
    execution: (u8, u8),
    wait: Option<WaitShape>,
    bank: BankShape,
    failure: Option<FailureShape>,
    discarded: Vec<DiscardShape>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct DiscardShape {
    identity: u128,
    dma: bool,
    tag: u8,
    site: usize,
    discard_pc: usize,
    operation: Opcode,
    bytes: u64,
    max_progress: u64,
    blocks: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FailureShape {
    identity: u128,
    dma: bool,
    tag: u8,
    site: usize,
    wait_pc: usize,
    operation: Opcode,
    bytes: u64,
    max_progress: u64,
    blocks: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct BankShape {
    rrb: u8,
    lc: Option<u64>,
    ec: Option<u64>,
    supervisor: bool,
    handler: bool,
    requests: Vec<Option<RequestShape>>,
    stores: Vec<(Space, u64, bool)>,
    commit: Vec<(Space, u64, bool)>,
    commit_remaining: u8,
    cache: Option<(u64, u64, u16, u8)>,
    speculation: Vec<(usize, u8, u8)>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RequestShape {
    identity: Option<u128>,
    release: Option<u128>,
    site: usize,
    operation: Opcode,
    order: usize,
    eligible: bool,
    bytes: u64,
    blocks: bool,
    action: TagAction,
    leases: Vec<(Space, u64, bool)>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct WaitShape {
    identity: u128,
    kind: WaitKind,
    destination: Option<Register>,
    pc: usize,
    continuation: usize,
    budget: Option<u64>,
    outcome: Outcome,
    failure: Option<u128>,
    deadline: Option<u8>,
    minimum: u8,
    publication: u8,
    request: Option<u128>,
    fence: BTreeSet<u128>,
    message: Option<(u128, Option<ContextId>, Option<u128>)>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum OwnerShape {
    Owned(ContextId),
    Unknown,
    Transferring(ContextId, ContextId, u128),
    Released(ContextId, ContextId, u128),
    Acquired(ContextId, ContextId, u128),
}
#[derive(Default)]
struct Labels(BTreeMap<RequestId, u128>);
impl Labels {
    fn id(&mut self, id: RequestId) -> u128 {
        let next = self.0.len() as u128 + 1;
        *self.0.entry(id).or_insert(next)
    }
    fn wait(&mut self, w: &WaitFacts) -> WaitShape {
        WaitShape {
            identity: self.id(w.identity),
            kind: w.kind,
            destination: w.destination,
            pc: w.pc,
            continuation: w.continuation,
            budget: w.original_budget,
            outcome: w.outcome,
            failure: w.failure.map(|id| self.id(id)),
            deadline: w.deadline.map(|t| t.shape()),
            minimum: w.minimum.shape(),
            publication: u8::from(!w.publication.zero()),
            request: w.request.map(|r| self.id(r)),
            fence: w.fence.iter().map(|r| self.id(*r)).collect(),
            message: w
                .message
                .as_ref()
                .map(|m| (self.id(m.identity), m.sender, m.release.map(|r| self.id(r)))),
        }
    }
    fn bank(&mut self, b: &BankFacts) -> BankShape {
        let orders: BTreeSet<_> = b
            .resources
            .tags
            .iter()
            .chain(&b.resources.dma)
            .flatten()
            .map(|r| r.order)
            .collect();
        let requests = b
            .resources
            .tags
            .iter()
            .chain(&b.resources.dma)
            .map(|r| {
                r.as_ref().map(|r| RequestShape {
                    identity: r.identity.map(|id| self.id(id)),
                    release: r.release.map(|id| self.id(id)),
                    site: r.site,
                    operation: r.operation,
                    order: orders.range(..r.order).count(),
                    eligible: r.eligible,
                    bytes: r.bytes,
                    blocks: r.progress.blocks,
                    action: r.action.clone(),
                    leases: r
                        .leases
                        .iter()
                        .map(|f| (f.space, f.bytes, f.write))
                        .collect(),
                })
            })
            .collect();
        // LC and RRB advance together in a software-pipelined loop.
        // Preserve exact short rotating countdowns across RRB wraparound.
        let precise_lc_limit = if b.registers.ec.range.min() > 0 {
            512
        } else {
            128
        };
        BankShape {
            rrb: b.registers.rrb,
            lc: b
                .registers
                .lc
                .range
                .singleton()
                .filter(|n| *n <= precise_lc_limit),
            ec: b.registers.ec.range.singleton().filter(|n| *n <= 128),
            supervisor: b.supervisor,
            handler: b.handler,
            requests,
            stores: b
                .resources
                .stores
                .iter()
                .map(|f| (f.space, f.bytes, f.write))
                .collect(),
            commit: b
                .resources
                .commit
                .iter()
                .map(|f| (f.space, f.bytes, f.write))
                .collect(),
            commit_remaining: b.resources.commit_remaining,
            cache: b
                .resources
                .cache
                .as_ref()
                .map(|c| (c.base, c.line, c.sets, c.ways)),
            speculation: {
                let mut xs: Vec<_> = b.resources.speculation.values().collect();
                xs.sort_by_key(|s| s.order);
                xs.into_iter()
                    .map(|s| (s.load, s.slot, s.destination))
                    .collect()
            },
        }
    }
    fn context(&mut self, c: &ContextFacts) -> ContextShape {
        ContextShape {
            pc: c.pc,
            entry: c.entry,
            execution: c.execution.shape(),
            bank: self.bank(&c.bank),
            wait: c.wait.as_ref().map(|w| self.wait(w)),
            suspended: c.suspended.as_ref().map(|s| SuspensionShape {
                pc: s.pc,
                origin_pc: s.origin_pc,
                handler_entry: s.handler_entry,
                cause: s.cause as u8,
                retry: s.retryable,
                resume: s.resume_entry,
                execution: s.execution.shape(),
                bank: self.bank(&s.bank),
                wait: s.wait.as_ref().map(|w| self.wait(w)),
                failure: s.failure.as_ref().map(|f| FailureShape {
                    identity: self.id(f.identity),
                    dma: f.dma,
                    tag: f.tag,
                    site: f.site,
                    wait_pc: f.wait_pc,
                    operation: f.operation,
                    bytes: f.bytes,
                    max_progress: f.max_progress,
                    blocks: f.progress.blocks,
                }),
                discarded: s
                    .discarded
                    .iter()
                    .map(|d| DiscardShape {
                        identity: self.id(d.identity),
                        dma: d.dma,
                        tag: d.tag,
                        site: d.site,
                        discard_pc: d.discard_pc,
                        operation: d.operation,
                        bytes: d.bytes,
                        max_progress: d.max_progress,
                        blocks: d.progress.blocks,
                    })
                    .collect(),
            }),
            special: c.special.clone(),
        }
    }
}
// Recover precision from ordinary checked scalar and memory facts. Stack
// frame-shaped pairs only partition the worklist. They never prove a word
// value, a stack permission or a return target.
fn frames(state: &AnalysisState) -> Vec<FrameShape> {
    state
        .contexts
        .iter()
        .filter_map(|(&id, context)| {
            let bank = context.user_bank();
            let sp = bank.registers.scalar[7].range.singleton()?;
            let continuation = bank.registers.branch[0].range.singleton().unwrap_or(0);
            let stack = state.ownership.iter().find(|object| {
                object.core == id.core
                    && object.kind == RangeKind::Stack
                    && matches!(object.state, Ownership::Owned(owner) if owner == id)
                    && (object.base..=object.base + object.bytes).contains(&sp)
            })?;
            if !sp.is_multiple_of(32) || continuation == 0 {
                return None;
            }
            let top = stack.base + stack.bytes;
            let core = &state.cores[id.core as usize];
            let mut headers = BTreeMap::new();
            for words in [&core.words, &core.pending_words] {
                for (&address, _) in words.range(sp..top) {
                    let visible = core.words.get(&address).copied();
                    let pending = core.pending_words.get(&address).copied();
                    if address.is_multiple_of(32)
                        && pending.or(visible).is_some_and(|parent| {
                            parent.is_multiple_of(32) && (address + 1..=top).contains(&parent)
                        })
                    {
                        headers.insert(
                            address,
                            (
                                address,
                                visible,
                                pending,
                                core.words.get(&(address + 8)).copied(),
                                core.pending_words.get(&(address + 8)).copied(),
                            ),
                        );
                    }
                    // Keep the lowest 32 candidates from both publication
                    // phases. Omitted cells still obey ordinary fact joins.
                    if headers.len() > 32 {
                        headers.pop_last();
                    }
                }
            }
            Some(FrameShape {
                context: id,
                sp,
                continuation,
                headers: headers.into_values().collect(),
            })
        })
        .collect()
}

pub(crate) fn key(s: &AnalysisState) -> PartitionKey {
    let mut labels = Labels::default();
    let contexts = s
        .contexts
        .iter()
        .map(|(id, c)| (*id, labels.context(c)))
        .collect();
    let messages = s
        .mailboxes
        .iter()
        .map(|(id, q)| {
            (
                *id,
                q.iter()
                    .map(|m| {
                        (
                            labels.id(m.identity),
                            m.sender,
                            m.release.map(|r| labels.id(r)),
                        )
                    })
                    .collect(),
            )
        })
        .collect();
    let ownership = s
        .ownership
        .iter()
        .map(|o| {
            (
                o.core,
                o.base,
                o.bytes,
                o.kind,
                match o.state {
                    Ownership::Owned(id) => OwnerShape::Owned(id),
                    Ownership::Unknown => OwnerShape::Unknown,
                    Ownership::Released { from, to, request } => {
                        OwnerShape::Released(from, to, labels.id(request))
                    }
                    Ownership::Acquired { from, to, request } => {
                        OwnerShape::Acquired(from, to, labels.id(request))
                    }
                    Ownership::Transferring { from, to, request } => {
                        OwnerShape::Transferring(from, to, labels.id(request))
                    }
                },
            )
        })
        .collect();
    PartitionKey {
        stage: s.stage,
        phase: s.phase,
        contexts,
        frames: frames(s),
        ownership,
        messages,
        cores: s
            .cores
            .iter()
            .map(|c| {
                (
                    c.owner,
                    c.cursor,
                    c.dma_available,
                    c.dma_cursor,
                    c.commit_used,
                    c.partition_words
                        .iter()
                        .map(|a| (*a, c.words.get(a).copied(), c.pending_words.get(a).copied()))
                        .collect(),
                )
            })
            .collect(),
        policies: s.policies.clone(),
        controls: s.control_applied.clone(),
        receipts: s.ownership_receipts.iter().map(|r| labels.id(*r)).collect(),
    }
}
pub(crate) fn context_shape(c: &ContextFacts) -> ContextShape {
    Labels::default().context(c)
}
pub(crate) fn wait_shape(w: &WaitFacts) -> impl PartialEq + use<> {
    Labels::default().wait(w)
}
