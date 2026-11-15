use super::super::{
    contracts::encode,
    domain::WordRange,
    model::{Affine, BankFacts, Footprint, Value},
    request::RequestId,
    state::{AnalysisState, Message, Outcome, WaitFacts},
    time::Countdown,
};
use super::*;
use crate::v1::{Bank, diagnostic::Cause, metadata::sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResumeBankId {
    pub context: ContextId,
    pub suspended: bool,
}
/// Actual bits, not interval/provenance assertions. Pending destinations use
/// their bound pipeline payload; the adapter also captures their readiness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResumeRegisters {
    pub scalar: [u64; 64],
    pub vector: [[u64; 4]; 32],
    pub predicate: [bool; 16],
    pub branch: [u64; 8],
    pub lc: u64,
    pub ec: u64,
    pub rrb: u8,
    pub scalar_poison: [bool; 64],
    pub vector_poison: [bool; 32],
}

/// Trusted wire identities, never numbers compared to nominal proof labels.
/// The later runtime adapters are the only non-test constructors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum WireIdentity {
    Request {
        owner: ContextId,
        dma: bool,
        tag: u8,
        generation: u128,
    },
    Wait {
        owner: ContextId,
        sequence: u128,
    },
    Message {
        sender: ContextId,
        sequence: u128,
    },
}
#[derive(Clone, Debug)]
pub(crate) struct ResumeAnchor {
    point: AnalysisState,
    wire: BTreeMap<RequestId, WireIdentity>,
    cycle: u128,
    epoch: u128,
    context: Option<ContextId>,
}
/// Opaque trusted metadata/provenance capture; no public fact-loading API.
#[derive(Clone, Debug)]
pub struct ResumeCapture {
    point: AnalysisState,
    banks: BTreeMap<ResumeBankId, ResumeRegisters>,
    digest: [u8; 32],
    epoch: u128,
    anchored: BTreeSet<ContextId>,
}
pub struct ResumeStateView<'a> {
    pub(super) capture: &'a ResumeCapture,
    pub(super) context: ContextId,
    repair: Option<&'a ResumeRegisters>,
}
impl ResumeCapture {
    pub fn identity(&self) -> AnalysisIdentity {
        self.point.identity
    }
    pub fn image_epoch(&self) -> u128 {
        self.epoch
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn banks(&self) -> impl Iterator<Item = (ResumeBankId, &ResumeRegisters)> {
        self.banks.iter().map(|(id, b)| (*id, b))
    }
    pub fn bank(&self, id: ResumeBankId) -> Option<&ResumeRegisters> {
        self.banks.get(&id)
    }

    /// Engine/installer adapter boundary. Never accepts a public certificate or
    /// converts inferred facts to runtime authority. Exactness is checked here.
    #[allow(clippy::too_many_arguments)] // Atomic backend capture and original anchor.
    pub(crate) fn from_backend(
        inputs: &AnalysisInputs<'_>,
        point: AnalysisState,
        banks: BTreeMap<ResumeBankId, ResumeRegisters>,
        wire: BTreeMap<RequestId, WireIdentity>,
        anchor: &ResumeAnchor,
        cycle: u128,
        epoch: u128,
        options: &VerificationOptions,
    ) -> Result<Self> {
        let mut budget = Budget::new(options)?;
        capture_size(&point, banks.len(), wire.len(), &mut budget)?;
        check_capture(&point, &banks, &wire, inputs, &mut budget)?;
        budget.charge(1 + anchor.point.estimated_bytes() / 128 + anchor.wire.len())?;
        check_anchor(&point, &wire, anchor, cycle, epoch)?;
        let mut bytes = encode::state(&point)?.canonical();
        budget.charge(1 + bytes.len().div_ceil(64) + wire.len())?;
        bytes.extend(inputs.identity().digest());
        bytes.extend(epoch.to_le_bytes());
        bytes.extend(cycle.to_le_bytes());
        bytes.extend(anchor.cycle.to_le_bytes());
        for (id, bank) in &banks {
            bytes.extend([id.context.core, id.context.thread, u8::from(id.suspended)]);
            for word in bank.vector.iter().flatten() {
                bytes.extend(word.to_le_bytes());
            }
        }
        for (nominal, identity) in wire {
            bytes.extend(nominal.0.to_le_bytes());
            match identity {
                WireIdentity::Request {
                    owner,
                    dma,
                    tag,
                    generation,
                } => {
                    bytes.extend([0, owner.core, owner.thread, u8::from(dma), tag]);
                    bytes.extend(generation.to_le_bytes());
                }
                WireIdentity::Wait { owner, sequence } => {
                    bytes.extend([1, owner.core, owner.thread]);
                    bytes.extend(sequence.to_le_bytes());
                }
                WireIdentity::Message { sender, sequence } => {
                    bytes.extend([2, sender.core, sender.thread]);
                    bytes.extend(sequence.to_le_bytes());
                }
            }
        }
        Ok(Self {
            point,
            banks,
            digest: sha256(&bytes),
            epoch,
            anchored: anchor
                .point
                .contexts
                .iter()
                .filter(|(id, _)| anchor.context.is_none_or(|context| context == **id))
                .filter_map(|(id, c)| c.suspended.as_ref().map(|_| *id))
                .collect(),
        })
    }
}
impl ResumeAnchor {
    pub(crate) fn from_backend(
        inputs: &AnalysisInputs<'_>,
        point: AnalysisState,
        banks: &BTreeMap<ResumeBankId, ResumeRegisters>,
        wire: BTreeMap<RequestId, WireIdentity>,
        cycle: u128,
        epoch: u128,
        options: &VerificationOptions,
    ) -> Result<Self> {
        let mut budget = Budget::new(options)?;
        capture_size(&point, banks.len(), wire.len(), &mut budget)?;
        check_capture(&point, banks, &wire, inputs, &mut budget)?;
        if epoch == 0 || !point.contexts.values().any(|c| c.suspended.is_some()) {
            return Err(error(
                "resume anchor",
                "anchor requires an installed image and a suspended context",
                "capture the original suspension before repairs",
            ));
        }
        Ok(Self {
            point,
            wire,
            cycle,
            epoch,
            context: None,
        })
    }

    pub(crate) fn for_context(mut self, context: ContextId) -> Self {
        self.context = Some(context);
        self
    }
}
impl<'a> ResumeStateView<'a> {
    pub fn new(
        capture: &'a ResumeCapture,
        context: ContextId,
        repair: Option<&'a ResumeRegisters>,
    ) -> Result<Self> {
        let c = capture.point.contexts.get(&context).ok_or_else(|| {
            error(
                "resume context",
                "context is not captured",
                "select an enabled suspended context",
            )
        })?;
        if c.suspended.is_none() || !capture.anchored.contains(&context) {
            return Err(error(
                "resume context",
                "context has no suspended bank",
                "capture a fault boundary first",
            ));
        }
        Ok(Self {
            capture,
            context,
            repair,
        })
    }
    pub fn context(&self) -> ContextId {
        self.context
    }
    pub fn image_epoch(&self) -> u128 {
        self.capture.epoch
    }
    pub fn bank(&self, id: ResumeBankId) -> Option<&ResumeRegisters> {
        if id
            == (ResumeBankId {
                context: self.context,
                suspended: true,
            })
            && self.repair.is_some()
        {
            self.repair
        } else {
            self.capture.bank(id)
        }
    }
    pub(super) fn project(
        &self,
        inputs: &AnalysisInputs<'_>,
        budget: &mut Budget,
    ) -> Result<AnalysisState> {
        let estimate = self.capture.point.estimated_bytes();
        budget.charge(1 + estimate / 256)?;
        if estimate.saturating_mul(4) > budget.working_limit {
            return Err(error(
                "resume matching memory",
                "joint projection exceeds working memory",
                "reduce state or increase the explicit limit",
            ));
        }
        budget.replace_memory(0, estimate)?;
        let mut point = self.capture.point.clone();
        for (id, old) in &self.capture.banks {
            let data = self.bank(*id).unwrap();
            let c = point.contexts.get_mut(&id.context).unwrap();
            let bank = if id.suspended {
                &mut c.suspended.as_mut().unwrap().bank
            } else {
                &mut c.bank
            };
            apply_bank(bank, old, data)?;
        }
        super::super::checker::validate_runtime_state(&point, inputs, budget)?;
        Ok(point)
    }
    pub(super) fn state_digest(
        &self,
        point: &AnalysisState,
        budget: &mut Budget,
    ) -> Result<[u8; 32]> {
        let mut bytes = encode::state(point)?.canonical();
        bytes.extend(self.capture.digest);
        bytes.extend([self.context.core, self.context.thread]);
        for id in self.capture.banks.keys() {
            for word in self.bank(*id).unwrap().vector.iter().flatten() {
                bytes.extend(word.to_le_bytes());
            }
        }
        budget.charge(1 + bytes.len().div_ceil(64))?;
        if bytes.len().saturating_mul(4) > budget.working_limit {
            return Err(error(
                "resume matching memory",
                "match digest exceeds working memory",
                "increase the explicit limit or reduce state",
            ));
        }
        Ok(sha256(&bytes))
    }
}

fn capture_size(
    point: &AnalysisState,
    banks: usize,
    identities: usize,
    budget: &mut Budget,
) -> Result<()> {
    let estimate = point
        .estimated_bytes()
        .saturating_add(banks.saturating_mul(4096))
        .saturating_add(identities.saturating_mul(256));
    if estimate.saturating_mul(4) > budget.working_limit {
        return Err(error(
            "resume capture memory",
            "capture exceeds the working limit before traversal",
            "reduce captured state or increase the explicit limit",
        ));
    }
    budget.replace_memory(0, estimate)?;
    budget.charge(1 + estimate / 128)
}

fn exact(range: WordRange) -> Result<u64> {
    range.singleton().ok_or_else(|| {
        error(
            "unsupported resume mapping",
            "runtime capture contains an abstract numeric interval",
            "capture actual bits and exact command parameters; never pass inferred facts",
        )
    })
}
fn timer(t: Countdown) -> Result<()> {
    if t == Countdown::exact(t.lo) {
        Ok(())
    } else {
        Err(error(
            "unsupported resume mapping",
            "runtime capture has an abstract countdown",
            "capture exact remaining modeled cycles",
        ))
    }
}
fn affine(v: &mut Value, bits: u64) {
    v.range = WordRange::constant(bits);
    v.affine = Some(Affine {
        scale: 1,
        symbol: 1,
        offset: bits as i128,
    });
}
fn check_registers(bank: &BankFacts, r: &ResumeRegisters) -> Result<()> {
    if let Some(cache) = &bank.resources.cache {
        let mut ways = BTreeMap::new();
        for line in &cache.resident {
            *ways.entry(cache.set(*line)).or_insert(0usize) += 1;
        }
        if ways.values().any(|n| *n > cache.ways as usize)
            || !cache.pinned.is_subset(&cache.resident)
            || ways.len() != cache.occupied.len()
            || ways
                .iter()
                .any(|(set, n)| cache.occupied.get(set).copied().map(usize::from) != Some(*n))
            || cache
                .pinned
                .iter()
                .map(|line| cache.set(*line))
                .collect::<BTreeSet<_>>()
                .len()
                != cache.pinned.len()
        {
            return Err(error(
                "resume cache",
                "concrete resident/pin set exceeds physical ways",
                "capture actual resident tags and pinned ways",
            ));
        }
    }
    if bank
        .registers
        .branch
        .iter()
        .chain([&bank.registers.lc, &bank.registers.ec])
        .any(|v| v.poison)
    {
        return Err(error(
            "resume capture",
            "unpoisoned branch/counter state contains poison",
            "capture actual architectural control state",
        ));
    }
    if r.scalar[0] != 0 || r.scalar_poison[0] || !r.predicate[0] || r.rrb >= 64 {
        return Err(error(
            "resume registers",
            "invalid physical constants or mapping",
            "preserve r0, p0 and the six-bit RRB",
        ));
    }
    for (v, bits) in bank
        .registers
        .scalar
        .iter()
        .zip(r.scalar)
        .chain(bank.registers.branch.iter().zip(r.branch))
        .chain([(&bank.registers.lc, r.lc), (&bank.registers.ec, r.ec)])
    {
        if exact(v.range)? != bits {
            return Err(error(
                "resume capture",
                "register bits disagree with trusted logical/pipeline capture",
                "capture atomically, including bound pending payloads",
            ));
        }
    }
    for (n, v) in bank.registers.vector.iter().enumerate() {
        if !Value::vector_words(r.vector[n]).entails(v.range) {
            return Err(error(
                "unsupported resume mapping",
                "vector lane bits disagree with the trusted lane summary",
                "capture all four vector words and pending payloads atomically",
            ));
        }
        if v.poison != r.vector_poison[n] {
            return Err(error(
                "resume capture",
                "vector poison disagrees with capture",
                "capture value and poison atomically",
            ));
        }
    }
    if bank
        .registers
        .scalar
        .iter()
        .map(|v| v.poison)
        .ne(r.scalar_poison)
        || bank
            .registers
            .predicates
            .iter()
            .enumerate()
            .any(|(n, p)| p.truth != if r.predicate[n] { 2 } else { 1 })
        || bank.registers.rrb != r.rrb
    {
        return Err(error(
            "resume capture",
            "poison, predicates or mapping disagree with concrete bank",
            "capture one actual state, not possible alternatives",
        ));
    }
    Ok(())
}
fn apply_bank(bank: &mut BankFacts, old: &ResumeRegisters, data: &ResumeRegisters) -> Result<()> {
    if data.scalar[0] != 0 || data.scalar_poison[0] || !data.predicate[0] || data.rrb >= 64 {
        return Err(error(
            "resume registers",
            "repair corrupts physical constants/mapping",
            "preserve r0/p0 and valid RRB",
        ));
    }
    for n in 1..64 {
        if old.scalar[n] != data.scalar[n] || old.scalar_poison[n] != data.scalar_poison[n] {
            if bank
                .registers
                .ready
                .contains_key(&crate::v1::Register::new(Bank::Scalar, n as u8))
            {
                return Err(error(
                    "resume pending repair",
                    "repair changes a pending physical destination",
                    "finish fixed writes before repair",
                ));
            }
            bank.forget_scalar(n as u8);
            bank.registers.scalar[n].dependencies.clear();
        }
        affine(&mut bank.registers.scalar[n], data.scalar[n]);
        bank.registers.scalar[n].poison = data.scalar_poison[n];
    }
    for n in 0..32 {
        if old.vector[n] != data.vector[n] || old.vector_poison[n] != data.vector_poison[n] {
            if bank
                .registers
                .ready
                .contains_key(&crate::v1::Register::new(Bank::Vector, n as u8))
            {
                return Err(error(
                    "resume pending repair",
                    "repair changes a pending vector destination",
                    "finish fixed writes before repair",
                ));
            }
            for id in bank.resources.act.iter().filter_map(|a| a.origin) {
                bank.resources.speculation.get_mut(&id).unwrap().checked = false;
            }
            bank.resources.act.clear();
            bank.registers.vector[n].dependencies.clear();
        }
        bank.registers.vector[n].range = Value::vector_words(data.vector[n]);
        bank.registers.vector[n].affine = None;
        bank.registers.vector[n].poison = data.vector_poison[n];
    }
    for n in 1..16 {
        if old.predicate[n] != data.predicate[n] {
            bank.forget_predicate(n as u8);
        }
        bank.registers.predicates[n].truth = if data.predicate[n] { 2 } else { 1 };
    }
    bank.registers.exclusive.clear();
    bank.registers.exhaustive.clear();
    for a in 1..16 {
        for b in a + 1..16 {
            if !data.predicate[a] || !data.predicate[b] {
                bank.registers.exclusive.insert((a as u8, b as u8));
            }
            if data.predicate[a] || data.predicate[b] {
                bank.registers.exhaustive.insert((a as u8, b as u8));
            }
        }
    }
    for n in 0..8 {
        if old.branch[n] != data.branch[n] {
            if bank
                .registers
                .ready
                .contains_key(&crate::v1::Register::new(Bank::Branch, n as u8))
            {
                return Err(error(
                    "resume pending repair",
                    "repair changes a pending branch destination",
                    "finish fixed writes before repair",
                ));
            }
            bank.registers.preparations[n] = None;
            bank.registers.branch[n].dependencies.clear();
        }
        affine(&mut bank.registers.branch[n], data.branch[n]);
    }
    if old.lc != data.lc {
        if bank
            .registers
            .ready
            .contains_key(&crate::v1::Register::new(Bank::Lc, 0))
        {
            return Err(error(
                "resume pending repair",
                "repair changes pending LC",
                "finish fixed writes before repair",
            ));
        }
        bank.registers.lc.dependencies.clear();
    }
    if old.ec != data.ec {
        if bank
            .registers
            .ready
            .contains_key(&crate::v1::Register::new(Bank::Ec, 0))
        {
            return Err(error(
                "resume pending repair",
                "repair changes pending EC",
                "finish fixed writes before repair",
            ));
        }
        bank.registers.ec.dependencies.clear();
    }
    affine(&mut bank.registers.lc, data.lc);
    affine(&mut bank.registers.ec, data.ec);
    if old.rrb != data.rrb
        && bank
            .registers
            .ready
            .contains_key(&crate::v1::Register::new(Bank::Rrb, 0))
    {
        return Err(error(
            "resume pending repair",
            "repair changes pending RRB",
            "finish fixed writes before repair",
        ));
    }
    bank.registers.rrb = data.rrb;
    // Point affine facts are numeric equalities to one bank-local constant base,
    // not a claim that runtime values have compiler-inferred provenance.
    let normalize = |f: &mut Footprint| -> Result<()> {
        let x = exact(f.starts)?;
        f.affine = Some(Affine {
            scale: 1,
            symbol: 1,
            offset: x as i128,
        });
        Ok(())
    };
    for f in bank
        .resources
        .stores
        .iter_mut()
        .chain(&mut bank.resources.commit)
    {
        normalize(f)?;
    }
    for v in bank
        .resources
        .store_values
        .iter_mut()
        .chain(&mut bank.resources.commit_values)
    {
        let x = exact(v.range)?;
        affine(v, x);
    }
    for a in &mut bank.resources.act {
        normalize(&mut a.footprint)?;
    }
    for s in bank.resources.speculation.values_mut() {
        normalize(&mut s.footprint)?;
    }
    for r in bank
        .resources
        .tags
        .iter_mut()
        .chain(&mut bank.resources.dma)
        .flatten()
    {
        for f in &mut r.leases {
            normalize(f)?;
        }
        for v in &mut r.operands {
            let x = exact(v.range)?;
            affine(v, x);
        }
    }
    if old != data {
        bank.retire_dead_origins();
    }
    Ok(())
}

fn check_capture(
    point: &AnalysisState,
    banks: &BTreeMap<ResumeBankId, ResumeRegisters>,
    wire: &BTreeMap<RequestId, WireIdentity>,
    inputs: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<()> {
    if point.identity != inputs.identity() {
        return Err(error(
            "resume binding",
            "runtime snapshot has a different input binding",
            "capture the exact installed image/profile",
        ));
    }
    super::super::checker::validate_runtime_state(point, inputs, budget)?;
    let ids = point.live_ids();
    if ids.iter().ne(wire.keys()) || wire.values().collect::<BTreeSet<_>>().len() != wire.len() {
        return Err(error(
            "resume identity",
            "wire mapping is incomplete or aliases distinct allocations",
            "retain a bijection for all current and retired references",
        ));
    }
    let mut count = 0;
    for (id, c) in &point.contexts {
        if c.special.irq_may != c.special.irq_must {
            return Err(error(
                "resume capture",
                "interrupt pending bits contain possible alternatives",
                "capture actual pending interrupt bits atomically",
            ));
        }
        for (saved, bank) in
            std::iter::once((false, &c.bank)).chain(c.suspended.iter().map(|u| (true, &u.bank)))
        {
            budget.charge(1 + bank.estimated_capture_work())?;
            if bank.resources.act_possible
                != bank
                    .resources
                    .act
                    .iter()
                    .filter(|a| a.valid)
                    .map(|a| a.destination)
                    .collect()
            {
                return Err(error(
                    "resume capture",
                    "ACT validity contains possible alternatives",
                    "capture actual ACT validity and insertion state before resuming",
                ));
            }
            count += 1;
            check_registers(
                bank,
                banks
                    .get(&ResumeBankId {
                        context: *id,
                        suspended: saved,
                    })
                    .ok_or_else(|| {
                        error(
                            "resume capture",
                            "physical bank is absent",
                            "capture active and suspended banks for every context",
                        )
                    })?,
            )?;
            for r in bank
                .resources
                .tags
                .iter()
                .enumerate()
                .map(|(k, r)| (false, k, r))
                .chain(
                    bank.resources
                        .dma
                        .iter()
                        .enumerate()
                        .map(|(k, r)| (true, k, r)),
                )
            {
                if let (dma, tag, Some(q)) = r {
                    if !matches!(wire[&q.identity.unwrap()], WireIdentity::Request{owner,dma:d,tag:t,generation:g} if owner==*id&&dma==d&&tag==t as usize&&g!=0)
                    {
                        return Err(error(
                            "resume identity",
                            "allocation has the wrong wire owner/tag/generation",
                            "retain its actual nonreused allocation identity",
                        ));
                    }
                    if !matches!(q.status.bits(), 1 | 2 | 4) {
                        return Err(error(
                            "resume capture",
                            "request has a union of possible statuses",
                            "capture its actual status",
                        ));
                    }
                    exact(q.extent)?;
                    exact(q.progress.confirmed)?;
                    for v in &q.operands {
                        exact(v.range)?;
                    }
                }
            }
            for v in bank
                .resources
                .store_values
                .iter()
                .chain(&bank.resources.commit_values)
            {
                exact(v.range)?;
            }
            for f in bank
                .resources
                .stores
                .iter()
                .chain(&bank.resources.commit)
                .chain(bank.resources.act.iter().map(|a| &a.footprint))
                .chain(bank.resources.speculation.values().map(|s| &s.footprint))
                .chain(
                    bank.resources
                        .tags
                        .iter()
                        .chain(&bank.resources.dma)
                        .flatten()
                        .flat_map(|q| &q.leases),
                )
            {
                exact(f.starts)?;
            }
        }
        if let Some(t) = c.execution.timer() {
            timer(t)?;
        }
        if let Some(u) = &c.suspended {
            if let Some(t) = u.execution.timer() {
                timer(t)?;
            }
            if let Some(f) = &u.failure {
                exact(f.progress.confirmed)?;
                wire_request(wire[&f.identity], *id, f.dma, f.tag)?;
            }
            for d in &u.discarded {
                exact(d.progress.confirmed)?;
                wire_request(wire[&d.identity], *id, d.dma, d.tag)?;
                if !matches!(d.status.bits(), 2 | 4) {
                    return Err(error(
                        "resume capture",
                        "discard history has an abstract terminal status",
                        "retain the actual terminal result",
                    ));
                }
            }
        }
        for w in c
            .wait
            .iter()
            .chain(c.suspended.iter().filter_map(|u| u.wait.as_ref()))
        {
            if !matches!(wire[&w.identity],WireIdentity::Wait{owner,sequence} if owner==*id&&sequence!=0)
            {
                return Err(error(
                    "resume identity",
                    "wait identity is not its original owner/sequence",
                    "retain the original wait allocation",
                ));
            }
            timer(w.minimum)?;
            timer(w.publication)?;
            if let Some(t) = w.deadline {
                timer(t)?;
            }
            if let Some(m) = &w.message {
                exact(m.value.range)?;
                message_identity(m, wire)?;
            }
        }
    }
    for m in point.mailboxes.values().flatten() {
        exact(m.value.range)?;
        message_identity(m, wire)?;
    }
    if count != banks.len() {
        return Err(error(
            "resume capture",
            "capture contains extra banks",
            "capture exactly the enabled physical banks",
        ));
    }
    Ok(())
}
impl BankFacts {
    fn estimated_capture_work(&self) -> usize {
        128 + self.resources.cache.as_ref().map_or(0, |c| {
            16 * (c.resident.len()
                + c.pinned.len()
                + c.occupied.len()
                + c.absent.len()
                + c.fresh.len()
                + c.remote.len())
        }) + self
            .resources
            .tags
            .iter()
            .chain(&self.resources.dma)
            .flatten()
            .map(|q| q.leases.len() + q.operands.len())
            .sum::<usize>()
    }
}

fn wire_request(identity: WireIdentity, context: ContextId, dma: bool, tag: u8) -> Result<()> {
    if matches!(identity,WireIdentity::Request{owner,dma:d,tag:t,generation} if owner==context&&dma==d&&tag==t&&generation!=0)
    {
        Ok(())
    } else {
        Err(error(
            "resume identity",
            "retained request has the wrong wire kind/owner/tag/generation",
            "retain the original hardware allocation identity",
        ))
    }
}
fn message_identity(message: &Message, wire: &BTreeMap<RequestId, WireIdentity>) -> Result<()> {
    let sender = message.sender.ok_or_else(|| {
        error(
            "unsupported resume mapping",
            "message has no proven sender",
            "retain trusted message routing/provenance",
        )
    })?;
    if matches!(wire[&message.identity], WireIdentity::Request{owner,generation,..} if owner==sender&&generation!=0)
        || matches!(wire[&message.identity], WireIdentity::Message{sender:s,sequence} if s==sender&&sequence!=0)
    {
        Ok(())
    } else {
        Err(error(
            "resume identity",
            "message sender/sequence does not match its wire identity",
            "retain per-sender message allocation identity",
        ))
    }
}
fn aged(t: Countdown, elapsed: u128) -> Countdown {
    Countdown::exact(t.lo.saturating_sub(elapsed.min(u64::MAX as u128) as u64))
}
fn wait_key(
    w: &WaitFacts,
    wire: &BTreeMap<RequestId, WireIdentity>,
) -> (WireIdentity, usize, usize, Option<u64>) {
    (wire[&w.identity], w.pc, w.continuation, w.original_budget)
}
fn check_anchor(
    point: &AnalysisState,
    wire: &BTreeMap<RequestId, WireIdentity>,
    anchor: &ResumeAnchor,
    cycle: u128,
    epoch: u128,
) -> Result<()> {
    if epoch == 0
        || epoch != anchor.epoch
        || point.identity != anchor.point.identity
        || cycle < anchor.cycle
    {
        return Err(error(
            "resume anchor",
            "image epoch/binding changed or modeled time moved backwards",
            "use the original installed suspension anchor",
        ));
    }
    let elapsed = cycle - anchor.cycle;
    if point.phase != ((anchor.point.phase as u128 + elapsed) % 4) as u8 {
        return Err(error(
            "resume phase",
            "phase disagrees with elapsed modeled core cycles",
            "capture scheduler phase and time atomically",
        ));
    }
    for (id, old) in &anchor.point.contexts {
        if anchor.context.is_some_and(|context| context != *id) {
            continue;
        }
        let Some(a) = &old.suspended else {
            continue;
        };
        let b = point
            .contexts
            .get(id)
            .and_then(|c| c.suspended.as_ref())
            .ok_or_else(|| {
                error(
                    "resume anchor",
                    "original suspended bank disappeared",
                    "retain suspension provenance until validated return",
                )
            })?;
        if (a.origin_pc, a.handler_entry, a.cause, a.retryable)
            != (b.origin_pc, b.handler_entry, b.cause, b.retryable)
            || (a.pc, a.resume_entry) != (b.pc, b.resume_entry)
            || a.execution != b.execution
        {
            return Err(error(
                "resume anchor",
                "original fault identity or saved explicit delay changed",
                "preserve the original suspended instruction and remaining delay",
            ));
        }
        match (&a.failure, &b.failure) {
            (None, None) => {}
            (None, Some(failure))
                if a.wait
                    .as_ref()
                    .is_some_and(|w| w.outcome == Outcome::Pending)
                    && b.wait.as_ref().is_some_and(|w| {
                        w.outcome == Outcome::External && w.failure == Some(failure.identity)
                    })
                    && a.cause != Cause::External => {}
            (Some(a), Some(b))
                if anchor.wire[&a.identity] == wire[&b.identity]
                    && (
                        a.dma,
                        a.tag,
                        a.site,
                        a.wait_pc,
                        a.operation,
                        a.bytes,
                        a.max_progress,
                        &a.progress,
                    ) == (
                        b.dma,
                        b.tag,
                        b.site,
                        b.wait_pc,
                        b.operation,
                        b.bytes,
                        b.max_progress,
                        &b.progress,
                    ) => {}
            _ => {
                return Err(error(
                    "resume history",
                    "selected external failure was changed or erased",
                    "retain the original failed allocation and irreversible progress",
                ));
            }
        }
        for (old, new) in a
            .bank
            .registers
            .preparations
            .iter()
            .zip(&b.bank.registers.preparations)
        {
            match (old, new) {
                (_, None) => {}
                (Some(a), Some(b))
                    if a.targets == b.targets
                        && b.age == (a.age as u128 + elapsed).min(4) as u8 => {}
                _ => {
                    return Err(error(
                        "resume preparation",
                        "repair invented a preparation or changed its modeled age",
                        "retain or invalidate the original token; never fabricate readiness",
                    ));
                }
            }
        }
        for q in a
            .bank
            .resources
            .tags
            .iter()
            .chain(&a.bank.resources.dma)
            .flatten()
        {
            let key = anchor.wire[&q.identity.unwrap()];
            if let Some(now) = b
                .bank
                .resources
                .tags
                .iter()
                .chain(&b.bank.resources.dma)
                .flatten()
                .find(|r| wire[&r.identity.unwrap()] == key)
            {
                if (q.site, q.operation, q.bytes, q.extent)
                    != (now.site, now.operation, now.bytes, now.extent)
                    || q.operands.len() != now.operands.len()
                    || q.operands
                        .iter()
                        .zip(&now.operands)
                        .any(|(a, b)| (a.range, a.poison) != (b.range, b.poison))
                    || q.progress.confirmed.min() > now.progress.confirmed.min()
                    || q.progress.blocks != now.progress.blocks
                    || q.progress.irreversible && !now.progress.irreversible
                    || q.status.bits() != 1
                        && (q.status != now.status || q.progress != now.progress)
                {
                    return Err(error(
                        "resume request",
                        "original command/status/progress was rewritten",
                        "retain command captures and monotonic external effects",
                    ));
                }
            } else if let Some(now) = b.discarded.iter().find(|r| wire[&r.identity] == key) {
                if (q.site, q.operation, q.bytes, q.progress.blocks)
                    != (now.site, now.operation, now.bytes, now.progress.blocks)
                    || q.progress.confirmed.min() > now.progress.confirmed.min()
                    || q.progress.irreversible && !now.progress.irreversible
                    || q.status.bits() != 1
                        && (q.status != now.status || q.progress != now.progress)
                {
                    return Err(error(
                        "resume history",
                        "discard changed original command or irreversible effects",
                        "retain the terminal allocation's actual history",
                    ));
                }
            } else {
                return Err(error(
                    "resume identity",
                    "original allocation disappeared without terminal discard history",
                    "preserve the allocation or its checked terminal history",
                ));
            }
        }
        match (&a.wait, &b.wait) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                if wait_key(a, &anchor.wire) != wait_key(b, wire)
                    || a.deadline.map(|t| aged(t, elapsed)) != b.deadline
                {
                    return Err(error(
                        "resume deadline",
                        "original wait identity/budget/deadline was replaced or renewed",
                        "retain the original wait and age only by modeled cycles",
                    ));
                }
                if aged(a.minimum, elapsed) != b.minimum
                    || b.publication.lo > a.publication.lo
                    || a.outcome != Outcome::Pending && a.outcome != b.outcome
                    || a.failure.is_some()
                        && a.failure.map(|r| anchor.wire[&r]) != b.failure.map(|r| wire[&r])
                {
                    return Err(error(
                        "resume wait",
                        "latched wait result or original minimum delay was replaced",
                        "retain latched outcomes and age the original delay",
                    ));
                }
                let resolve = |r: Option<RequestId>, map: &BTreeMap<RequestId, WireIdentity>| {
                    r.map(|r| map[&r])
                };
                if resolve(a.request, &anchor.wire) != resolve(b.request, wire)
                    || a.fence
                        .iter()
                        .map(|r| anchor.wire[r])
                        .collect::<BTreeSet<_>>()
                        != b.fence.iter().map(|r| wire[r]).collect::<BTreeSet<_>>()
                {
                    return Err(error(
                        "resume identity",
                        "suspended wait allocation was changed",
                        "never match a stale wait to a reused tag",
                    ));
                }
            }
            _ => {
                return Err(error(
                    "resume wait",
                    "wait was abandoned before the checked return boundary",
                    "retain it until the explicit alternate transition",
                ));
            }
        }
        // Previously retired effects remain retired; status/progress cannot be
        // rewritten to pretend an external write never occurred.
        for d in &a.discarded {
            let b = b
                .discarded
                .iter()
                .find(|q| wire[&q.identity] == anchor.wire[&d.identity])
                .ok_or_else(|| {
                    error(
                        "resume history",
                        "retired request history was erased",
                        "retain terminal external effects across repairs",
                    )
                })?;
            if (d.status, d.progress.clone(), d.site, d.operation)
                != (b.status, b.progress.clone(), b.site, b.operation)
            {
                return Err(error(
                    "resume history",
                    "retired status/progress was changed",
                    "do not invent rollback of external effects",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod cache_capture_tests {
    use super::*;
    #[test]
    fn concrete_way_counts_and_single_pin_limit_cannot_be_abstracted() {
        let mut b = BankFacts::reset(true);
        b.resources.cache = Some(super::super::super::model::Cache {
            base: 4096,
            line: 64,
            sets: 1,
            ways: 2,
            resident: BTreeSet::from([0, 1]),
            absent: Default::default(),
            fresh: Default::default(),
            remote: Default::default(),
            occupied: BTreeMap::from([(0, 2)]),
            pinned: BTreeSet::from([0]),
            dirty: BTreeSet::new(),
            busy: BTreeMap::new(),
        });
        let r = ResumeRegisters {
            scalar: [0; 64],
            vector: [[0; 4]; 32],
            predicate: std::array::from_fn(|p| p == 0),
            branch: [0; 8],
            lc: 0,
            ec: 0,
            rrb: 0,
            scalar_poison: [false; 64],
            vector_poison: [false; 32],
        };
        check_registers(&b, &r).unwrap();
        for count in [1, 3] {
            let mut bad = b.clone();
            bad.resources
                .cache
                .as_mut()
                .unwrap()
                .occupied
                .insert(0, count);
            assert!(check_registers(&bad, &r).is_err());
        }
        b.resources.cache.as_mut().unwrap().pinned.insert(1);
        assert!(check_registers(&b, &r).is_err());
    }
}
