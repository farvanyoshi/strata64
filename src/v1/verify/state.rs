//! Unified nominal abstract deployment state; no state grants execution permission.
use super::{
    VerificationResult as Result,
    inputs::{AnalysisIdentity, AnalysisInputs},
    model::*,
    request::{Names, RequestId},
    time::Countdown,
};
use crate::v1::{
    deployment::{ContextId, RangeKind},
    diagnostic::Cause,
    effects::Register,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
pub const MODEL_REVISION: u32 = 2;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntryKind {
    Bootstrap,
    ControlFlow,
    HandlerAfterDrain,
    Retry,
    AlternateQuiet,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Stage {
    Issue(u8),
    Advance,
    Fixed,
    External(usize),
    Latch(usize),
    Interrupt(usize),
    Publish(usize),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Execution {
    Running,
    Delay(Countdown),
    Waiting,
    Draining(Countdown),
    HandlerFetch(Countdown),
    ResumeFetch(Countdown),
    Halted,
    Faulted,
    DoubleFault,
}
impl Execution {
    pub fn shape(&self) -> (u8, u8) {
        match self {
            Self::Running => (0, 0),
            Self::Delay(t) => (1, t.shape()),
            Self::Waiting => (2, 0),
            Self::Draining(t) => (3, t.shape()),
            Self::HandlerFetch(t) => (4, t.shape()),
            Self::ResumeFetch(t) => (5, t.shape()),
            Self::Halted => (6, 0),
            Self::Faulted => (7, 0),
            Self::DoubleFault => (8, 0),
        }
    }
    pub fn timer_mut(&mut self) -> Option<&mut Countdown> {
        match self {
            Self::Delay(t) | Self::Draining(t) | Self::HandlerFetch(t) | Self::ResumeFetch(t) => {
                Some(t)
            }
            _ => None,
        }
    }
    pub fn timer(&self) -> Option<Countdown> {
        match self {
            Self::Delay(t) | Self::Draining(t) | Self::HandlerFetch(t) | Self::ResumeFetch(t) => {
                Some(*t)
            }
            _ => None,
        }
    }
    fn join(&mut self, b: &Self, widen: bool) -> Result<()> {
        if self.shape() != b.shape() {
            return Err(error(
                "execution join",
                "execution phases differ",
                "partition incompatible execution states",
            ));
        }
        if let (Some(a), Some(b)) = (self.timer_mut(), b.timer()) {
            a.join(b, widen)?;
        }
        Ok(())
    }
    fn entails(&self, b: &Self) -> bool {
        self.shape() == b.shape()
            && match (self.timer(), b.timer()) {
                (Some(a), Some(b)) => a.entails(b),
                (None, None) => true,
                _ => false,
            }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum WaitKind {
    Async,
    Dma,
    Mailbox,
    Fence,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Outcome {
    Pending,
    Success,
    External,
    Deadline,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WaitFacts {
    pub identity: RequestId,
    pub pc: usize,
    pub continuation: usize,
    pub kind: WaitKind,
    pub destination: Option<Register>,
    pub request: Option<RequestId>,
    pub fence: BTreeSet<RequestId>,
    pub original_budget: Option<u64>,
    pub deadline: Option<Countdown>,
    pub minimum: Countdown,
    pub outcome: Outcome,
    pub message: Option<Message>,
    pub publication: Countdown,
}
impl WaitFacts {
    fn shape(&self) -> String {
        format!(
            "{:?}:{:?}:{}:{}:{:?}:{:?}:{:?}:{}:{}:{:?}:{:?}:{:?}",
            self.kind,
            self.destination,
            self.pc,
            self.continuation,
            self.original_budget,
            self.outcome,
            self.deadline.map(|d| d.shape()),
            self.minimum.shape(),
            self.publication.shape(),
            self.request,
            self.fence,
            self.message.as_ref().map(|m| (m.identity, m.sender))
        )
    }
    fn join(&mut self, b: &Self, widen: bool) -> Result<()> {
        if self.shape() != b.shape()
            || self.identity != b.identity
            || self.request != b.request
            || self.fence != b.fence
            || self.message.as_ref().map(|m| (m.identity, m.sender))
                != b.message.as_ref().map(|m| (m.identity, m.sender))
        {
            return Err(error(
                "wait join",
                "wait identity,publication or completion differs",
                "partition distinct waits and retain their original budget",
            ));
        }
        if let (Some(a), Some(b)) = (&mut self.deadline, b.deadline) {
            a.join(b, widen)?;
        }
        if let (Some(a), Some(b)) = (&mut self.message, &b.message) {
            a.value = a.value.join(&b.value, widen);
        }
        self.minimum.join(b.minimum, widen)?;
        self.publication.join(b.publication, widen)?;
        Ok(())
    }
    fn entails(&self, b: &Self) -> bool {
        self.shape() == b.shape()
            && self.identity == b.identity
            && self.request == b.request
            && self.fence == b.fence
            && option_entails(&self.message, &b.message, |a, b| {
                a.identity == b.identity && a.sender == b.sender && a.value.entails(&b.value)
            })
            && self.minimum.entails(b.minimum)
            && self.publication.entails(b.publication)
            && match (self.deadline, b.deadline) {
                (None, None) => true,
                (Some(a), Some(b)) => a.entails(b),
                _ => false,
            }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Suspended {
    pub pc: usize,
    pub bank: BankFacts,
    pub execution: Execution,
    pub wait: Option<WaitFacts>,
    pub cause: Cause,
    pub retryable: bool,
    pub resume_entry: EntryKind,
    pub drain: u8,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpecialFacts {
    pub tvec: usize,
    pub epc: usize,
    pub retry: bool,
    pub alternate: bool,
    pub irq_mask: u16,
    pub irq_may: u16,
    pub irq_must: u16,
    pub budgets: [u64; 4],
    pub selector: Option<u16>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContextFacts {
    pub pc: usize,
    pub entry: EntryKind,
    pub bank: BankFacts,
    pub execution: Execution,
    pub wait: Option<WaitFacts>,
    pub suspended: Option<Box<Suspended>>,
    pub special: SpecialFacts,
}
impl ContextFacts {
    pub fn user_bank(&self) -> &BankFacts {
        self.suspended.as_ref().map_or(&self.bank, |s| &s.bank)
    }
    pub fn user_bank_mut(&mut self) -> &mut BankFacts {
        self.suspended
            .as_mut()
            .map_or(&mut self.bank, |s| &mut s.bank)
    }
    pub fn waiting_mut(&mut self) -> Option<&mut WaitFacts> {
        if let Some(s) = &mut self.suspended {
            s.wait.as_mut()
        } else {
            self.wait.as_mut()
        }
    }
    pub fn waiting(&self) -> Option<&WaitFacts> {
        if let Some(s) = &self.suspended {
            s.wait.as_ref()
        } else {
            self.wait.as_ref()
        }
    }
    fn shape(&self) -> String {
        let bank_shape = |b: &BankFacts| {
            let reqs: Vec<_> = b
                .resources
                .tags
                .iter()
                .chain(&b.resources.dma)
                .map(|r| {
                    r.as_ref().map(|r| {
                        (
                            r.site,
                            r.operation,
                            r.order,
                            r.eligible,
                            r.bytes,
                            r.progress.blocks,
                            r.action.clone(),
                            r.leases
                                .iter()
                                .map(|f| (f.space, f.bytes, f.write))
                                .collect::<Vec<_>>(),
                        )
                    })
                })
                .collect();
            format!(
                "{}:{:?}:{:?}:{}:{}:{reqs:?}:{}:{}:{:?}:{:?}",
                b.registers.rrb,
                b.registers.lc.range.singleton().filter(|n| *n <= 128),
                b.registers.ec.range.singleton().filter(|n| *n <= 128),
                b.supervisor,
                b.handler,
                b.resources.stores.len(),
                b.resources.commit.len(),
                b.resources
                    .cache
                    .as_ref()
                    .map(|c| (c.base, c.line, c.sets, c.ways)),
                b.resources.speculation.keys().collect::<Vec<_>>()
            )
        };
        format!(
            "{}:{:?}:{:?}:{}:{:?}:{:?}:{:?}",
            self.pc,
            self.entry,
            self.execution.shape(),
            bank_shape(&self.bank),
            self.wait.as_ref().map(WaitFacts::shape),
            self.suspended.as_ref().map(|s| (
                s.pc,
                s.cause as u8,
                s.retryable,
                s.resume_entry,
                s.execution.shape(),
                s.wait.as_ref().map(WaitFacts::shape),
                bank_shape(&s.bank)
            )),
            self.special
        )
    }
    fn join(&mut self, b: &Self, widen: bool) -> Result<()> {
        if self.shape() != b.shape() {
            return Err(error(
                "context join",
                "entry/resource/ownership shapes differ",
                "keep incompatible contexts separate",
            ));
        }
        self.bank.join(&b.bank, widen)?;
        self.execution.join(&b.execution, widen)?;
        if let (Some(a), Some(b)) = (&mut self.wait, &b.wait) {
            a.join(b, widen)?;
        }
        if let (Some(a), Some(b)) = (&mut self.suspended, &b.suspended) {
            a.bank.join(&b.bank, widen)?;
            a.execution.join(&b.execution, widen)?;
            if let (Some(a), Some(b)) = (&mut a.wait, &b.wait) {
                a.join(b, widen)?;
            }
            a.drain = a.drain.max(b.drain);
        }
        Ok(())
    }
    fn entails(&self, b: &Self) -> bool {
        self.shape() == b.shape()
            && self.bank.entails(&b.bank)
            && self.execution.entails(&b.execution)
            && option_entails(&self.wait, &b.wait, WaitFacts::entails)
            && option_entails(&self.suspended, &b.suspended, |a, b| {
                a.bank.entails(&b.bank)
                    && a.execution.entails(&b.execution)
                    && a.drain <= b.drain
                    && option_entails(&a.wait, &b.wait, WaitFacts::entails)
            })
    }
}
fn option_entails<T>(a: &Option<T>, b: &Option<T>, f: impl Fn(&T, &T) -> bool) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => f(a, b),
        _ => false,
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CoreFacts {
    pub owner: Option<u8>,
    pub cursor: u8,
    pub ports: [[u16; 17]; 7],
    pub dma_available: u32,
    pub dma_cursor: usize,
    pub commit_used: [bool; 4],
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Ownership {
    Owned(ContextId),
    Unknown,
    Transferring {
        from: ContextId,
        to: ContextId,
        request: RequestId,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OwnedObject {
    pub core: u8,
    pub base: u64,
    pub bytes: u64,
    pub kind: RangeKind,
    pub state: Ownership,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub identity: RequestId,
    pub sender: Option<ContextId>,
    pub value: Value,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnalysisState {
    pub identity: AnalysisIdentity,
    pub contexts: BTreeMap<ContextId, ContextFacts>,
    pub cores: Vec<CoreFacts>,
    pub ownership: Vec<OwnedObject>,
    pub mailboxes: BTreeMap<ContextId, VecDeque<Message>>,
    pub stage: Stage,
    pub phase: u8,
    pub policies: BTreeSet<String>,
    pub control_applied: BTreeSet<usize>,
    pub ownership_receipts: BTreeSet<RequestId>,
}
impl AnalysisState {
    pub fn bootstrap(inputs: &AnalysisInputs<'_>) -> Result<Self> {
        let p = inputs.profile();
        let d = inputs.deployment();
        let mut contexts = BTreeMap::new();
        for e in d.entries() {
            contexts.insert(
                e.context,
                ContextFacts {
                    pc: e.pc,
                    entry: EntryKind::Bootstrap,
                    bank: BankFacts::reset(true),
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
            );
        }
        let cores = (0..p.cores())
            .map(|core| CoreFacts {
                owner: d
                    .entries()
                    .iter()
                    .find(|e| e.context.core == core)
                    .map(|e| e.context.thread),
                cursor: 0,
                ports: [[0; 17]; 7],
                dma_available: p.local_ports().dma_bytes,
                dma_cursor: 0,
                commit_used: [false; 4],
            })
            .collect();
        let ownership = d
            .ranges()
            .iter()
            .map(|r| OwnedObject {
                core: r.context.core,
                base: r.base,
                bytes: r.bytes,
                kind: r.kind,
                state: Ownership::Owned(r.context),
            })
            .collect();
        let mailboxes = (0..p.cores())
            .flat_map(|core| {
                (0..p.contexts()).map(move |thread| (ContextId { core, thread }, VecDeque::new()))
            })
            .collect();
        Ok(Self {
            identity: inputs.identity(),
            contexts,
            cores,
            ownership,
            mailboxes,
            stage: Stage::Issue(0),
            phase: 0,
            policies: if inputs.proposals().is_empty() {
                BTreeSet::new()
            } else {
                BTreeSet::from(
                    ["external ownership proposals require Step 3C authorization".into()],
                )
            },
            control_applied: BTreeSet::new(),
            ownership_receipts: BTreeSet::new(),
        })
    }
    pub fn key(&self) -> String {
        let cores: Vec<_> = self
            .cores
            .iter()
            .map(|c| {
                (
                    c.owner,
                    c.cursor,
                    c.dma_available,
                    c.dma_cursor,
                    c.commit_used,
                )
            })
            .collect();
        let messages: Vec<_> = self
            .mailboxes
            .iter()
            .map(|(id, q)| (*id, q.iter().map(|m| m.sender).collect::<Vec<_>>()))
            .collect();
        format!(
            "{:?}:{}:{cores:?}:{:?}:{messages:?}:{:?}:{:?}",
            self.stage,
            self.phase,
            self.ownership,
            self.contexts
                .iter()
                .map(|(id, c)| (*id, c.shape()))
                .collect::<Vec<_>>(),
            (
                &self.policies,
                &self.control_applied,
                &self.ownership_receipts
            )
        )
    }
    /// Stable alpha-renaming across every live reference, including suspended waits
    /// and mailbox/ownership references which can outlive an allocated tag.
    pub fn canonicalize(&mut self) {
        let mut ids = BTreeMap::new();
        let mut add = |id: RequestId| {
            let next = RequestId(ids.len() as u128 + 1);
            ids.entry(id).or_insert(next);
        };
        for c in self.contexts.values() {
            for bank in std::iter::once(&c.bank).chain(c.suspended.iter().map(|s| &s.bank)) {
                for r in bank
                    .resources
                    .tags
                    .iter()
                    .chain(&bank.resources.dma)
                    .flatten()
                {
                    if let Some(id) = r.identity {
                        add(id)
                    }
                }
            }
            for w in c
                .wait
                .iter()
                .chain(c.suspended.iter().filter_map(|s| s.wait.as_ref()))
            {
                add(w.identity);
                if let Some(id) = w.request {
                    add(id)
                }
                for id in &w.fence {
                    add(*id)
                }
                if let Some(m) = &w.message {
                    add(m.identity)
                }
            }
        }
        for q in self.mailboxes.values() {
            for m in q {
                add(m.identity)
            }
        }
        for o in &self.ownership {
            if let Ownership::Transferring { request, .. } = o.state {
                add(request)
            }
        }
        for id in &self.ownership_receipts {
            add(*id);
        }
        self.rename(&ids);
        for c in self.contexts.values_mut() {
            c.bank.normalize();
            if let Some(s) = &mut c.suspended {
                s.bank.normalize();
            }
        }
    }
    fn rename(&mut self, map: &BTreeMap<RequestId, RequestId>) {
        let rename_wait = |w: &mut WaitFacts| {
            w.identity = map[&w.identity];
            w.request = w.request.map(|id| map[&id]);
            w.fence = w.fence.iter().map(|id| map[id]).collect();
            if let Some(m) = &mut w.message {
                m.identity = map[&m.identity]
            }
        };
        for c in self.contexts.values_mut() {
            for bank in
                std::iter::once(&mut c.bank).chain(c.suspended.iter_mut().map(|s| &mut s.bank))
            {
                for r in bank
                    .resources
                    .tags
                    .iter_mut()
                    .chain(&mut bank.resources.dma)
                    .flatten()
                {
                    r.identity = r.identity.map(|id| map[&id]);
                }
            }
            for w in c
                .wait
                .iter_mut()
                .chain(c.suspended.iter_mut().filter_map(|s| s.wait.as_mut()))
            {
                rename_wait(w);
            }
        }
        for q in self.mailboxes.values_mut() {
            for m in q {
                m.identity = map[&m.identity]
            }
        }
        self.ownership_receipts = self.ownership_receipts.iter().map(|id| map[id]).collect();
        for o in &mut self.ownership {
            if let Ownership::Transferring { request, .. } = &mut o.state {
                *request = map[request]
            }
        }
    }
    pub fn bind_new_requests(&mut self, names: &mut Names) -> Result<()> {
        for c in self.contexts.values_mut() {
            for r in c
                .bank
                .resources
                .tags
                .iter_mut()
                .chain(&mut c.bank.resources.dma)
                .flatten()
            {
                if r.identity.is_none() {
                    r.identity = Some(names.fresh()?);
                }
            }
        }
        Ok(())
    }
    pub fn live_ids(&self) -> BTreeSet<RequestId> {
        let mut ids = BTreeSet::new();
        for c in self.contexts.values() {
            for b in std::iter::once(&c.bank).chain(c.suspended.iter().map(|s| &s.bank)) {
                ids.extend(
                    b.resources
                        .tags
                        .iter()
                        .chain(&b.resources.dma)
                        .flatten()
                        .filter_map(|r| r.identity),
                );
            }
            for w in c
                .wait
                .iter()
                .chain(c.suspended.iter().filter_map(|s| s.wait.as_ref()))
            {
                ids.insert(w.identity);
                ids.extend(w.request);
                ids.extend(&w.fence);
                if let Some(m) = &w.message {
                    ids.insert(m.identity);
                }
            }
        }
        for q in self.mailboxes.values() {
            ids.extend(q.iter().map(|m| m.identity));
        }
        for o in &self.ownership {
            if let Ownership::Transferring { request, .. } = o.state {
                ids.insert(request);
            }
        }
        ids.extend(&self.ownership_receipts);
        ids
    }
    pub fn rebase(&mut self, names: &mut Names) -> Result<()> {
        let map = self
            .live_ids()
            .into_iter()
            .map(|id| Ok((id, names.fresh()?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        self.rename(&map);
        Ok(())
    }
    pub fn join(&mut self, b: &Self, widen: bool) -> Result<bool> {
        if self.identity != b.identity {
            return Err(error(
                "analysis identity",
                "facts belong to different exact inputs",
                "never reuse stale state",
            ));
        }
        let mut b = b.clone();
        b.canonicalize();
        self.canonicalize();
        if self.key() != b.key() {
            return Err(error(
                "analysis shape",
                "incompatible execution/resource ownership shapes",
                "partition these states",
            ));
        }
        let old = self.clone();
        for (id, a) in &mut self.contexts {
            a.join(&b.contexts[id], widen)?;
        }
        for (a, b) in self.cores.iter_mut().zip(&b.cores) {
            for (a, b) in a.ports.iter_mut().flatten().zip(b.ports.iter().flatten()) {
                *a = (*a).max(*b)
            }
        }
        for (id, q) in &mut self.mailboxes {
            for (a, b) in q.iter_mut().zip(&b.mailboxes[id]) {
                if a.identity != b.identity {
                    return Err(error(
                        "mailbox identity",
                        "messages differ",
                        "partition delivery histories",
                    ));
                }
                a.value = a.value.join(&b.value, widen);
            }
        }
        Ok(*self != old)
    }
    /// Subset checking is explicit and does not invoke join or widening.
    pub fn entails(&self, b: &Self) -> bool {
        let (mut a, mut b) = (self.clone(), b.clone());
        a.canonicalize();
        b.canonicalize();
        a.identity == b.identity
            && a.key() == b.key()
            && a.contexts.iter().all(|(id, c)| c.entails(&b.contexts[id]))
            && a.cores.iter().zip(&b.cores).all(|(a, b)| {
                a.ports
                    .iter()
                    .flatten()
                    .zip(b.ports.iter().flatten())
                    .all(|(a, b)| a <= b)
            })
            && a.mailboxes.iter().all(|(id, q)| {
                q.iter()
                    .zip(&b.mailboxes[id])
                    .all(|(a, b)| a.identity == b.identity && a.value.entails(&b.value))
            })
    }
    pub fn estimated_bytes(&self) -> usize {
        // Deliberately over-account tree nodes, allocator capacity, keys, driver
        // indexes and checker projections. This is a deterministic limit, not RSS.
        let value = |v: &Value| 256 + v.dependencies.len() * 256;
        let wait = |w: &WaitFacts| {
            1024 + 256 * w.fence.len() + w.message.as_ref().map_or(0, |m| value(&m.value))
        };
        let mut n = 4096 + std::mem::size_of::<Self>() + self.key().len() * 8;
        n += self.cores.len() * 2048 + self.ownership.len() * 256;
        n += 256 * (self.control_applied.len() + self.ownership_receipts.len());
        n += self.policies.iter().map(|p| 256 + p.len()).sum::<usize>();
        for c in self.contexts.values() {
            n += 2048;
            for w in c
                .wait
                .iter()
                .chain(c.suspended.iter().filter_map(|s| s.wait.as_ref()))
            {
                n += wait(w);
            }
            for b in std::iter::once(&c.bank).chain(c.suspended.iter().map(|s| &s.bank)) {
                n += 2 * std::mem::size_of::<BankFacts>();
                n += 256
                    * (b.registers.ready.len()
                        + b.registers.exclusive.len()
                        + b.registers.exhaustive.len()
                        + b.resources.act.len()
                        + b.resources.speculation.len()
                        + b.resources.stores.len()
                        + b.resources.commit.len());
                for v in b
                    .registers
                    .scalar
                    .iter()
                    .chain(&b.registers.vector)
                    .chain(&b.registers.branch)
                    .chain([&b.registers.lc, &b.registers.ec])
                {
                    n += value(v);
                }
                for p in &b.registers.predicates {
                    n += 256 * p.dependencies.len();
                }
                for p in b.registers.preparations.iter().flatten() {
                    n += 256 * p.targets.len();
                }
                for r in b.resources.tags.iter().chain(&b.resources.dma).flatten() {
                    n += 1024 + r.leases.len() * 256;
                    n += r.operands.iter().map(value).sum::<usize>();
                    if let TagAction::Fill { sets, .. } = &r.action {
                        n += 256 * sets.len();
                    }
                }
                if let Some(cache) = &b.resources.cache {
                    n += 256
                        * (cache.resident.len()
                            + cache.pinned.len()
                            + cache.dirty.len()
                            + cache.busy.len());
                }
            }
        }
        for q in self.mailboxes.values() {
            n += 256 + q.iter().map(|m| 256 + value(&m.value)).sum::<usize>();
        }
        n
    }
    pub fn unsupported(&mut self, s: &str) {
        self.policies.insert(s.into());
    }
    pub fn request(&self, ctx: ContextId, id: RequestId) -> Option<&Request> {
        let b = self.contexts.get(&ctx)?.user_bank();
        b.resources
            .tags
            .iter()
            .chain(&b.resources.dma)
            .flatten()
            .find(|r| r.identity == Some(id))
    }
    pub fn request_mut(&mut self, ctx: ContextId, id: RequestId) -> Option<&mut Request> {
        let b = self.contexts.get_mut(&ctx)?.user_bank_mut();
        b.resources
            .tags
            .iter_mut()
            .chain(&mut b.resources.dma)
            .flatten()
            .find(|r| r.identity == Some(id))
    }
}
