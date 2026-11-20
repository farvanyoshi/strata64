//! Boundary/issue relation for the unified abstract state, shared by inference
//! and certificate checking. This is not concrete ISA execution.
use super::{
    VerificationResult as Result, faults,
    inputs::AnalysisInputs,
    memory::{self, DynamicCheck, DynamicCheckKind, Environment, Evidence},
    model::*,
    request::{Names, RequestId, RequestStatus},
    state::*,
    time::Countdown,
    transfer,
};
use crate::v1::{Access, Bank, Bundle, Opcode, deployment::ContextId, diagnostic::Cause};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Debug)]
pub(crate) struct Transition {
    pub label: String,
    pub state: AnalysisState,
    pub actor: Option<ContextId>,
    pub issue_pc: Option<usize>,
    pub evidence: Evidence,
    pub resume: Option<ResumeTransition>,
    pub host_resume: Option<HostResumeTransition>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct HostResumeTransition {
    pub context: ContextId,
    pub epc: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ResumeTransition {
    pub context: ContextId,
    pub handler_entry: usize,
    pub issue_pc: usize,
    pub epc: usize,
    pub alternate: bool,
}
fn ids(s: &AnalysisState) -> Vec<ContextId> {
    s.contexts.keys().copied().collect()
}
fn edge(label: impl Into<String>, state: AnalysisState) -> Transition {
    Transition {
        label: label.into(),
        state,
        actor: None,
        issue_pc: None,
        evidence: Evidence::default(),
        resume: None,
        host_resume: None,
    }
}
fn next_stage(s: &mut AnalysisState, inputs: &AnalysisInputs<'_>) {
    s.stage = match s.stage {
        Stage::Issue(core) if core + 1 < inputs.profile().cores() => Stage::Issue(core + 1),
        Stage::Issue(_) => Stage::Advance,
        Stage::Advance => Stage::Fixed,
        Stage::Fixed => Stage::External(0),
        Stage::External(n) if n < s.contexts.len() => Stage::External(n + 1),
        Stage::External(_) => Stage::Latch(0),
        Stage::Latch(n) if n + 1 < s.contexts.len() => Stage::Latch(n + 1),
        Stage::Latch(_) => Stage::Interrupt(0),
        Stage::Interrupt(n) if n + 1 < s.contexts.len() => Stage::Interrupt(n + 1),
        Stage::Interrupt(_) => Stage::Publish(0),
        Stage::Publish(n) if n + 1 < s.contexts.len() => Stage::Publish(n + 1),
        Stage::Publish(_) => Stage::Issue(0),
    };
}
pub(crate) fn issuing_context(s: &AnalysisState, inputs: &AnalysisInputs<'_>) -> Option<ContextId> {
    let Stage::Issue(core) = s.stage else {
        return None;
    };
    let mut copy = s.clone();
    select(&mut copy, core, inputs);
    active_owner(&copy, core, inputs)
}
fn active_owner(s: &AnalysisState, core: u8, inputs: &AnalysisInputs<'_>) -> Option<ContextId> {
    if inputs.deployment().mode() & 2 != 0 {
        let id = ContextId {
            core,
            thread: s.phase,
        };
        return s
            .contexts
            .get(&id)
            .filter(|c| matches!(c.execution, Execution::Running))
            .map(|_| id);
    }
    s.cores[core as usize].owner.and_then(|thread| {
        let id = ContextId { core, thread };
        s.contexts
            .get(&id)
            .filter(|c| matches!(c.execution, Execution::Running))
            .map(|_| id)
    })
}
fn select(s: &mut AnalysisState, core: u8, inputs: &AnalysisInputs<'_>) {
    if inputs.deployment().mode() & 2 != 0 {
        return;
    }
    let cf = &s.cores[core as usize];
    if let Some(thread) = cf.owner
        && s.contexts
            .get(&ContextId { core, thread })
            .is_some_and(|c| {
                matches!(
                    c.execution,
                    Execution::Running
                        | Execution::Delay(_)
                        | Execution::HandlerFetch(_)
                        | Execution::ResumeFetch(_)
                        | Execution::Draining(_)
                )
            })
    {
        return;
    }
    let cursor = s.cores[core as usize].cursor;
    let owner = (0..inputs.profile().contexts())
        .map(|n| (cursor + n) % inputs.profile().contexts())
        .find(|thread| {
            s.contexts
                .get(&ContextId {
                    core,
                    thread: *thread,
                })
                .is_some_and(|c| matches!(c.execution, Execution::Running))
        });
    s.cores[core as usize].owner = owner;
}
fn release(s: &mut AnalysisState, id: ContextId) {
    let core = &mut s.cores[id.core as usize];
    if core.owner == Some(id.thread) {
        core.owner = None;
        core.cursor = (id.thread + 1) % 4;
    }
}
fn check_ports(s: &mut AnalysisState, inputs: &AnalysisInputs<'_>) -> Result<()> {
    for c in &mut s.cores {
        c.ports = [[0; 17]; 7]
    }
    for (id, c) in &s.contexts {
        for b in std::iter::once(&c.bank).chain(c.suspended.iter().map(|s| &s.bank)) {
            for (a, b) in s.cores[id.core as usize]
                .ports
                .iter_mut()
                .flatten()
                .zip(b.registers.ports.iter().flatten())
            {
                *a += *b as u16;
            }
        }
    }
    let w = inputs.profile().writeback();
    let limits = [
        w.scalar,
        w.vector,
        w.predicate_bits,
        w.branch,
        w.lc,
        w.ec,
        w.rrb,
    ];
    for (core, c) in s.cores.iter().enumerate() {
        for (bank, p) in c.ports.iter().enumerate() {
            if p.iter().any(|n| *n > limits[bank] as u16) {
                return Err(error(
                    "whole-core writeback",
                    &format!("core {core} bank {bank} has conflicting fixed writes"),
                    "reschedule physical completion cycles across contexts",
                ));
            }
        }
    }
    Ok(())
}
pub(crate) fn invalidate_memory(s: &mut AnalysisState, source: (ContextId, bool), f: &Footprint) {
    invalidate_write(s, source, f, true, true);
}
fn invalidate_write(
    s: &mut AnalysisState,
    source: (ContextId, bool),
    f: &Footprint,
    guaranteed: bool,
    visible: bool,
) {
    if f.empty() {
        return;
    }
    if visible && let Space::Local(core) = f.space {
        s.cores[core as usize].words.retain(|address, _| {
            *address as u128 + 8 <= f.starts.min() as u128
                || *address as u128 >= f.starts.max() as u128 + f.bytes as u128
        });
        s.cores[core as usize].pending_words.retain(|address, _| {
            *address as u128 + 8 <= f.starts.min() as u128
                || *address as u128 >= f.starts.max() as u128 + f.bytes as u128
        });
    }
    for (id, c) in &mut s.contexts {
        for (saved, bank) in std::iter::once((false, &mut c.bank))
            .chain(c.suspended.iter_mut().map(|u| (true, &mut u.bank)))
        {
            let mut write = f.clone();
            if (*id, saved) != source {
                write.affine = None;
            }
            // The receiving record's affine name is also bank-local. Removing
            // the writer's name prevents an accidental cross-bank equality.
            bank.invalidate_on_write(&write, guaranteed);
        }
    }
}
fn finish_resume(c: &mut ContextFacts) -> Result<()> {
    let saved = c.suspended.take().ok_or_else(|| {
        error(
            "resume state",
            "no suspended user bank",
            "derive resumption from a suspension",
        )
    })?;
    c.pc = saved.pc;
    c.bank = saved.bank;
    c.wait = saved.wait;
    c.execution = saved.execution;
    if c.wait.is_some() {
        // ResumeFetch has already supplied the mandatory retry cycle. The
        // original minimum/deadline aged during it; renewing a minimum here
        // would add a second cycle and hide an earliest legal continuation.
        c.execution = Execution::Waiting;
    }
    c.entry = saved.resume_entry;
    Ok(())
}
fn tick_context(c: &mut ContextFacts) -> Result<()> {
    c.bank.age(1);
    if let Some(saved) = &mut c.suspended {
        saved.bank.age(1);
    }
    for b in std::iter::once(&mut c.bank).chain(c.suspended.iter_mut().map(|u| &mut u.bank)) {
        for r in b.resources.dma.iter_mut().flatten() {
            if r.bytes == 0 && r.eligible {
                r.status = RequestStatus::SUCCESS;
                r.progress.confirmed = r.successful_progress();
            }
        }
    }
    if let Some(w) = c.waiting_mut() {
        w.minimum = w.minimum.tick();
        if let Some(t) = &mut w.deadline {
            *t = t.tick();
        }
    }
    let execution = c.execution.clone();
    c.execution = match execution {
        Execution::Delay(t) => {
            let t = t.tick();
            if t.zero() {
                Execution::Running
            } else {
                Execution::Delay(t)
            }
        }
        Execution::Draining(t) => {
            let t = t.tick();
            if t.zero() {
                Execution::HandlerFetch(Countdown::exact(1))
            } else {
                Execution::Draining(t)
            }
        }
        Execution::HandlerFetch(t) => {
            let t = t.tick();
            if t.zero() {
                c.entry = EntryKind::HandlerAfterDrain;
                Execution::Running
            } else {
                Execution::HandlerFetch(t)
            }
        }
        Execution::ResumeFetch(t) => {
            let t = t.tick();
            if t.zero() {
                finish_resume(c)?;
                c.execution.clone()
            } else {
                Execution::ResumeFetch(t)
            }
        }
        other => other,
    };
    Ok(())
}
fn split_timers(
    mut states: Vec<AnalysisState>,
    working_limit: usize,
) -> Result<Vec<AnalysisState>> {
    // Splitting near/far timing partitions is mandatory before joining. The
    // transition working-set limit is enforced incrementally, before cloning.
    let keys = states.first().map(ids).unwrap_or_default();
    for id in keys {
        for field in 0..6 {
            let mut next = vec![];
            for state in states {
                let c = &state.contexts[&id];
                let timer = match field {
                    0 => c.execution.timer(),
                    1 => c.suspended.as_ref().and_then(|s| s.execution.timer()),
                    2 => c.waiting().and_then(|w| w.deadline),
                    3 => c.waiting().map(|w| w.minimum),
                    4 => c.waiting().map(|w| w.publication),
                    _ => None,
                };
                if let Some(timer) = timer {
                    let parts = if field == 4 {
                        timer.split_publication()
                    } else {
                        timer.split()
                    };
                    for part in parts {
                        if next
                            .len()
                            .saturating_add(1)
                            .saturating_mul(state.estimated_bytes())
                            > working_limit
                        {
                            return Err(error(
                                "transition memory",
                                "timing split exceeds the transition working-set limit",
                                "simplify independent timing states",
                            ));
                        }
                        let mut s = state.clone();
                        let c = s.contexts.get_mut(&id).unwrap();
                        match field {
                            0 => *c.execution.timer_mut().unwrap() = part,
                            1 => {
                                *c.suspended.as_mut().unwrap().execution.timer_mut().unwrap() = part
                            }
                            2 => c.waiting_mut().unwrap().deadline = Some(part),
                            3 => c.waiting_mut().unwrap().minimum = part,
                            4 => c.waiting_mut().unwrap().publication = part,
                            _ => {}
                        }
                        next.push(s);
                    }
                } else {
                    next.push(state)
                }
            }
            states = next;
        }
    }
    Ok(states)
}
fn suspend(
    s: &mut AnalysisState,
    id: ContextId,
    cause: Cause,
    inputs: &AnalysisInputs<'_>,
) -> Result<()> {
    let selected = inputs.for_core(id.core)?;
    let inputs = &selected;
    let c = &s.contexts[&id];
    if c.bank.handler || c.suspended.is_some() {
        s.contexts.get_mut(&id).unwrap().execution = Execution::DoubleFault;
        release(s, id);
        return Ok(());
    }
    let bank = c.bank.clone();
    let drain = bank
        .registers
        .ready
        .values()
        .copied()
        .max()
        .unwrap_or(0)
        .max(bank.resources.commit_remaining);
    if drain > inputs.profile().drain_bound {
        return Err(error(
            "drain bound",
            "fixed prefix exceeds profile drain bound",
            "correct fixed-effect reservations",
        ));
    }
    let retryable = !matches!(
        cause,
        Cause::Deadline | Cause::External | Cause::DoubleFault
    );
    let failure = c
        .wait
        .as_ref()
        .and_then(|w| w.failure.map(|request| (w.pc, request)))
        .map(|(pc, request)| failure_record(s, id, pc, request))
        .transpose()?;
    let c = s.contexts.get_mut(&id).unwrap();
    c.suspended = Some(Box::new(Suspended {
        pc: c.pc,
        origin_pc: c.pc,
        handler_entry: (c.special.tvec != 0).then_some(c.special.tvec),
        bank,
        execution: c.execution.clone(),
        wait: c.wait.take(),
        cause,
        failure,
        discarded: vec![],
        retryable,
        resume_entry: EntryKind::Retry,
        drain,
    }));
    c.special.epc = c.pc;
    c.special.retry = retryable;
    c.special.alternate = false;
    c.bank = BankFacts::reset(true);
    c.bank.handler = true;
    let trap = inputs
        .deployment()
        .ranges()
        .iter()
        .find(|r| r.context == id && r.kind == crate::v1::deployment::RangeKind::Trap)
        .unwrap();
    c.bank.registers.scalar[4] = Value::constant(trap.base);
    c.bank.registers.scalar[7] = Value::constant(trap.base + trap.bytes);
    if c.special.tvec == 0 {
        c.execution = Execution::Faulted;
    } else {
        c.pc = c.special.tvec;
        if !inputs.image().handlers().iter().any(|h| h.pc == c.pc) {
            return Err(error(
                "handler entry",
                "TVEC is not a declared handler root",
                "use inspected supervisor handler metadata",
            ));
        }
        let c = s.contexts.get_mut(&id).unwrap();
        c.execution = if drain == 0 {
            Execution::HandlerFetch(Countdown::exact(1))
        } else {
            Execution::Draining(Countdown::exact(drain as u64))
        };
    }
    release(s, id);
    Ok(())
}
fn failure_record(
    s: &AnalysisState,
    id: ContextId,
    wait_pc: usize,
    request: RequestId,
) -> Result<FailedRequest> {
    let (dma, tag, _, _) = request_slots(s, id)
        .into_iter()
        .find(|r| r.2 == request)
        .ok_or_else(|| {
            error(
                "failure evidence",
                "latched error names a retired request before trap entry",
                "preserve its request until recovery snapshots the error",
            )
        })?;
    let q = s.request(id, request).unwrap();
    Ok(FailedRequest {
        identity: request,
        dma,
        tag,
        site: q.site,
        wait_pc,
        operation: q.operation,
        bytes: q.bytes,
        max_progress: q.progress_bound(),
        progress: q.progress.clone(),
    })
}
fn fault_edge(
    state: &AnalysisState,
    id: ContextId,
    cause: Cause,
    inputs: &AnalysisInputs<'_>,
) -> Result<Transition> {
    let mut s = state.clone();
    suspend(&mut s, id, cause, inputs)?;
    next_stage(&mut s, inputs);
    let mut t = edge(format!("fault:{id:?}:{cause:?}"), s);
    t.actor = Some(id);
    t.issue_pc = Some(state.contexts[&id].pc);
    Ok(t)
}
fn request_slots(s: &AnalysisState, id: ContextId) -> Vec<(bool, u8, RequestId, u16)> {
    let b = s.contexts[&id].user_bank();
    let mut slots: Vec<_> = b
        .resources
        .tags
        .iter()
        .enumerate()
        .filter_map(|(n, r)| {
            r.as_ref()
                .map(|r| (false, n as u8, r.identity.unwrap(), r.order))
        })
        .chain(b.resources.dma.iter().enumerate().filter_map(|(n, r)| {
            r.as_ref()
                .map(|r| (true, n as u8, r.identity.unwrap(), r.order))
        }))
        .collect();
    slots.sort_by_key(|r| r.3);
    slots
}
fn externally_writing(r: &Request) -> bool {
    let op = r.operation;
    if op == Opcode::ScFill {
        return r.work.max() > r.extent.max();
    }
    matches!(
        op,
        Opcode::Stg
            | Opcode::AmoAdd
            | Opcode::AmoCas
            | Opcode::AmoSwap
            | Opcode::DmaPut
            | Opcode::DmaCopy
            | Opcode::DmaScatter
            | Opcode::ScFill
            | Opcode::ScFlush
            | Opcode::MboxSend
    )
}
fn external_writes(r: &Request) -> Vec<Footprint> {
    if !externally_writing(r) || r.progress.confirmed.max() == 0 {
        return vec![];
    }
    r.leases.iter().filter(|f| f.write).cloned().collect()
}
/// Exact nominal identity check. A retired token is never resolved by tag index.
pub(crate) fn complete(
    s: &mut AnalysisState,
    context: ContextId,
    id: RequestId,
    success: bool,
    progress: super::domain::WordRange,
) -> Result<()> {
    let r = s.request_mut(context, id).ok_or_else(|| {
        error(
            "stale generation",
            "completion does not name a live allocation",
            "reject stale events; do not look up by tag index alone",
        )
    })?;
    if !r.eligible || !r.status.may_pending() {
        return Err(error(
            "request completion",
            "request is not eligible/pending",
            "complete each allocation once in issue order",
        ));
    }
    if progress.max() > r.progress_bound() || progress.min() < r.progress.confirmed.min() {
        return Err(error(
            "request progress",
            "progress regressed or exceeded request bounds",
            "retain confirmed progress and exact units",
        ));
    }
    r.status = if success {
        RequestStatus::SUCCESS
    } else {
        RequestStatus::ERROR
    };
    r.progress.confirmed = progress;
    r.progress.irreversible |= externally_writing(r) && progress.max() != 0;
    let writes = external_writes(r);
    let saved = s.contexts[&context].suspended.is_some();
    for f in writes {
        // Error prefixes, conditional atomics and victim envelopes do not
        // establish a write to every reserved byte.
        invalidate_write(s, (context, saved), &f, false, true);
    }
    Ok(())
}
/// Each concrete eligible success uses min(remaining, capacity) bytes.
/// Preserve amounts admitted by the countdown's residues and charge each
/// alternative before retaining it.
fn service_wait(
    state: AnalysisState,
    id: ContextId,
    may_be_unready: bool,
    out: &mut Vec<AnalysisState>,
    limit: usize,
) -> Result<()> {
    let publication = state.contexts[&id].waiting().unwrap().publication;
    if publication.zero() {
        out.push(state);
        return Ok(());
    }
    let capacity = u64::from(state.cores[id.core as usize].dma_available.ok_or_else(|| {
        error(
            "DMA wait service",
            "an arriving DMA wait observes an abstract service remainder",
            "retain exact service while an inbound wait can receive a response",
        )
    })?);
    if capacity == 0 {
        out.push(state);
        return Ok(());
    }
    let lo = publication.lo.min(capacity);
    let hi = publication.hi.min(capacity);
    if may_be_unready {
        working(out.len() + 3, state.estimated_bytes(), limit)?;
        out.push(state.clone());
    }
    for used in (lo..=hi).filter(|&n| n == capacity || publication.contains(n)) {
        working(out.len() + 3, state.estimated_bytes(), limit)?;
        let mut next = state.clone();
        next.contexts
            .get_mut(&id)
            .unwrap()
            .waiting_mut()
            .unwrap()
            .publication = if used < capacity {
            Countdown::exact(0)
        } else {
            publication.subtract(used)
        };
        next.cores[id.core as usize].dma_available = Some((capacity - used) as u32);
        out.push(next);
    }
    Ok(())
}
/// A possible local-endpoint write can consume service during the
/// external phase. Chunks are 32 bytes except at descriptor boundaries.
/// Keep the possible remainders for later arrivals in this boundary.
fn debit_external_service(
    state: AnalysisState,
    before: &AnalysisState,
    requests: &[&Request],
    limit: usize,
) -> Result<Vec<AnalysisState>> {
    let mut states = vec![state];
    for core in 0..states[0].cores.len() {
        let (step, remaining) = requests
            .iter()
            .filter_map(|r| {
                if !externally_writing(r)
                    || r.work.max() == 0
                    || !r
                        .leases
                        .iter()
                        .any(|f| f.space == Space::Local(core as u8) && !f.empty())
                {
                    return None;
                }
                let width = match r.operation {
                    Opcode::ScFill | Opcode::ScFlush => 32,
                    Opcode::DmaPut | Opcode::DmaCopy => r.extent.singleton().unwrap_or(1),
                    Opcode::DmaScatter => r
                        .extent
                        .singleton()
                        .zip(r.operands[1].range.singleton())
                        .and_then(|(extent, count)| extent.checked_div(count))
                        .unwrap_or(1),
                    _ => return None,
                };
                let bound = if r.progress.blocks {
                    r.work.max()
                } else {
                    r.work.max().saturating_sub(r.progress.confirmed.min())
                };
                Some((1u32 << width.trailing_zeros().min(5), bound))
            })
            .fold((32, 0u64), |(step, total), (width, bound)| {
                (step.min(width), total.saturating_add(bound))
            });
        if remaining == 0 {
            continue;
        }
        // Nothing can start a wait until issue, and the next fixed phase
        // replenishes service before it could be used. Keep the uncertainty
        // in the checked state instead of branching on an unobservable count.
        if !before.can_admit_inbound(core) {
            for state in &mut states {
                state.cores[core].dma_available = None;
            }
            continue;
        }
        let mut next = vec![];
        for s in states {
            let available = s.cores[core].dma_available.ok_or_else(|| {
                error(
                    "DMA wait service",
                    "pending inbound response requires exact remaining service",
                    "keep the service reservation until after external arrivals",
                )
            })?;
            let capacity = u64::from(available).min(remaining) as u32;
            working(
                next.len() + (capacity / step) as usize + 3,
                s.estimated_bytes(),
                limit,
            )?;
            for used in (0..=capacity).step_by(step as usize) {
                let mut alternative = s.clone();
                alternative.cores[core].dma_available = Some(available - used);
                next.push(alternative);
            }
        }
        states = next;
    }
    Ok(states)
}

fn external(
    s: &AnalysisState,
    n: usize,
    inputs: &AnalysisInputs<'_>,
    names: &mut Names,
    working_limit: usize,
) -> Result<Vec<Transition>> {
    if n >= s.contexts.len() {
        let mut next = s.clone();
        next_stage(&mut next, inputs);
        return Ok(vec![edge("external-done", next)]);
    }
    let id = ids(s)[n];
    let mut out = vec![];
    let slots = request_slots(s, id);
    let mut possible_writes = vec![];
    let mut none = s.clone();
    next_stage(&mut none, inputs);
    for &(dma, _, request, _) in &slots {
        let r = none.request_mut(id, request).unwrap();
        if dma && r.eligible && r.status.may_pending() {
            possible_writes.push(s.request(id, request).unwrap());
            r.progress.confirmed =
                super::domain::WordRange::new(r.progress.confirmed.min(), r.progress_bound(), 1)
                    .unwrap();
            r.progress.irreversible |= externally_writing(r) && r.bytes != 0;
            let writes = external_writes(r);
            let saved = none.contexts[&id].suspended.is_some();
            for f in writes {
                invalidate_write(&mut none, (id, saved), &f, false, true);
            }
        }
    }
    for next in debit_external_service(none, s, &possible_writes, working_limit)? {
        out.push(edge(format!("external-none:{id:?}"), next));
    }
    // Re-enter this context stage after completion so any ordered prefix can
    // finish in one boundary. Completed entries cannot complete twice.
    let mut prefix = s.clone();
    for (_, _, request, _) in &slots {
        let r = prefix.request(id, *request).unwrap();
        if r.eligible && r.status.may_pending() {
            for success in [true, false] {
                if !success && r.bytes == 0 {
                    continue;
                }
                let deliveries = if r.operation == Opcode::MboxSend && !success {
                    vec![false, true]
                } else {
                    vec![r.operation == Opcode::MboxSend]
                };
                for delivered in deliveries {
                    let mut next = prefix.clone();
                    let progress = if r.operation == Opcode::MboxSend {
                        super::domain::WordRange::constant(if delivered { 8 } else { 0 })
                    } else if success {
                        r.successful_progress()
                            .intersect(r.progress.confirmed.min(), r.progress_bound())
                            .ok_or_else(|| {
                                error(
                                    "request progress",
                                    "successful extent excludes retained progress",
                                    "preserve size/progress correlation or reject the abstraction",
                                )
                            })?
                    } else {
                        super::domain::WordRange::new(
                            r.progress.confirmed.min(),
                            r.progress_bound(),
                            1,
                        )
                        .unwrap()
                    };
                    complete(&mut next, id, *request, success, progress)?;
                    if delivered {
                        let route = r.operands.first().and_then(|v| v.range.singleton());
                        if let Some(route) = route
                            && route < ((inputs.profile().cores() as u64) << 2)
                        {
                            let dst = ContextId {
                                core: (route >> 2) as u8,
                                thread: (route & 3) as u8,
                            };
                            let q = next.mailboxes.get_mut(&dst).unwrap();
                            if q.len() >= inputs.profile().mailbox_depth as usize {
                                continue;
                            }
                            let mut value =
                                r.operands.get(1).cloned().unwrap_or_else(Value::unknown);
                            value.poison = false;
                            value.affine = None;
                            value.dependencies.clear();
                            q.push_back(Message {
                                identity: names.fresh()?,
                                release: r.release,
                                sender: Some(id),
                                value,
                            });
                        } else {
                            // Unknown routing is an unresolved ownership/routing proof,
                            // never an implicit message delivery to an invented context.
                            next.unsupported(
                                "unknown mailbox routing requires an independent routing proof",
                            );
                        }
                    }
                    let label = format!("external:{id:?}:{}:{success}", r.order);
                    for next in debit_external_service(next, s, &[r], working_limit)? {
                        if success
                            && next.contexts[&id].waiting().is_some_and(|wait| {
                                wait.kind == WaitKind::Dma && wait.request == Some(*request)
                            })
                        {
                            // Serve the newly arrived wait with the capacity
                            // left by fixed work and earlier external chunks.
                            let mut serviced = vec![];
                            service_wait(next, id, false, &mut serviced, working_limit)?;
                            out.extend(
                                serviced.into_iter().map(|state| edge(label.clone(), state)),
                            );
                        } else {
                            out.push(edge(label.clone(), next));
                        }
                    }
                }
            }
        }
        // A joined status can be pending OR terminal. Later requests must be
        // explored under its terminal alternatives, preserving issue order.
        let Some(terminal) = r.status.terminal() else {
            break;
        };
        prefix.request_mut(id, *request).unwrap().status = terminal;
    }
    Ok(out)
}
fn wait_ready(s: &AnalysisState, id: ContextId, w: &WaitFacts) -> (bool, bool) {
    match w.kind {
        WaitKind::Mailbox => (!s.mailboxes[&id].is_empty(), false),
        WaitKind::Fence => (
            w.fence
                .iter()
                .all(|r| s.request(id, *r).is_some_and(|q| q.status.may_success())),
            w.fence
                .iter()
                .any(|r| s.request(id, *r).is_some_and(|q| q.status.may_error())),
        ),
        _ => w
            .request
            .and_then(|r| s.request(id, r))
            .map(|r| {
                (
                    r.status.may_success() && w.publication.zero(),
                    r.status.may_error(),
                )
            })
            .unwrap_or((false, false)),
    }
}
fn wait_certainly_ready(s: &AnalysisState, id: ContextId, w: &WaitFacts) -> bool {
    if !w.publication.zero() || w.original_budget.is_some_and(|budget| budget != 1) {
        return false;
    }
    match w.kind {
        WaitKind::Mailbox => !s.mailboxes[&id].is_empty(),
        WaitKind::Fence => w.fence.iter().all(|request| {
            s.request(id, *request)
                .is_some_and(|q| q.status == RequestStatus::SUCCESS)
        }),
        _ => w
            .request
            .and_then(|r| s.request(id, r))
            .is_some_and(|q| q.status == RequestStatus::SUCCESS),
    }
}
fn wait_may_finish_one(
    s: &AnalysisState,
    id: ContextId,
    w: &WaitFacts,
    inputs: &AnalysisInputs<'_>,
) -> bool {
    if w.original_budget.is_some_and(|budget| budget != 1)
        || w.publication.lo > inputs.profile().local_ports().dma_bytes as u64
    {
        return false;
    }
    let possible = |request| {
        s.request(id, request)
            .is_some_and(|q| q.status.may_success() || q.status.may_pending())
    };
    match w.kind {
        WaitKind::Mailbox => true,
        WaitKind::Fence => w.fence.iter().all(|r| possible(*r)),
        _ => w.request.is_some_and(possible),
    }
}
fn select_wait_success(s: &mut AnalysisState, id: ContextId, w: &WaitFacts) {
    for request in w.request.iter().chain(&w.fence) {
        s.request_mut(id, *request).unwrap().status = RequestStatus::SUCCESS;
    }
}
fn latch(s: &AnalysisState, n: usize, inputs: &AnalysisInputs<'_>) -> Result<Vec<Transition>> {
    let id = ids(s)[n];
    let Some(w) = s.contexts[&id].waiting() else {
        let mut next = s.clone();
        next_stage(&mut next, inputs);
        return Ok(vec![edge("latch-idle", next)]);
    };
    if w.outcome != Outcome::Pending {
        let mut next = s.clone();
        next_stage(&mut next, inputs);
        return Ok(vec![edge("latch-retained", next)]);
    }
    if w.request
        .iter()
        .chain(&w.fence)
        .any(|r| s.request(id, *r).is_none())
    {
        // Discard invalidates the suspended wait. Its original time keeps
        // advancing, but missing allocations cannot become vacuous fence
        // success or a new error report. Only an authorized alternate may leave
        // this state; eret to the original wait is rejected below.
        let mut next = s.clone();
        next_stage(&mut next, inputs);
        return Ok(vec![edge("latch-discarded-wait", next)]);
    }
    let (ready, failed) = wait_ready(s, id, w);
    let due = w.deadline.is_some_and(Countdown::zero);
    let eligible = due || w.original_budget.is_none() && w.minimum.zero();
    let mut outcomes = vec![];
    if !eligible {
        outcomes.push(Outcome::Pending)
    } else {
        if ready {
            outcomes.push(Outcome::Success)
        }
        if failed {
            outcomes.push(Outcome::External)
        }
        if due && !ready && !failed {
            outcomes.push(Outcome::Deadline)
        } else if !due && !ready && !failed {
            outcomes.push(Outcome::Pending)
        }
        // A joined response state can still be pending; preserve that path.
        let maybe_pending = w
            .request
            .and_then(|r| s.request(id, r))
            .is_some_and(|r| r.status.may_pending())
            || w.kind == WaitKind::Fence
                && w.fence
                    .iter()
                    .any(|r| s.request(id, *r).is_some_and(|r| r.status.may_pending()));
        if maybe_pending {
            outcomes.push(if due {
                Outcome::Deadline
            } else {
                Outcome::Pending
            });
        }
    }
    outcomes.sort();
    outcomes.dedup();
    let mut out = vec![];
    for outcome in outcomes {
        let failures: Vec<_> = if outcome == Outcome::External {
            w.request
                .iter()
                .chain(&w.fence)
                .copied()
                .filter(|request| {
                    s.request(id, *request)
                        .is_some_and(|q| q.status.may_error())
                })
                .map(Some)
                .collect()
        } else {
            vec![None]
        };
        if failures.is_empty() {
            return Err(error(
                "failure evidence",
                "external outcome has no failing allocation",
                "retain the original failed request",
            ));
        }
        for failure in failures {
            let mut next = s.clone();
            let completed =
                failure.or_else(|| (outcome == Outcome::Success).then_some(w.request).flatten());
            // A zero-work DMA/cache/staging command can become ready locally.
            // Only a fabric response implies that its external prefix ended.
            if let Some(request) = completed.filter(|r| s.request(id, *r).unwrap().bytes != 0) {
                let order = s.request(id, request).unwrap().order;
                let prefix: Option<Vec<_>> = request_slots(s, id)
                    .into_iter()
                    .filter(|(_, _, _, prior_order)| *prior_order < order)
                    .map(|(_, _, r, _)| {
                        s.request(id, r)
                            .unwrap()
                            .status
                            .terminal()
                            .map(|status| (r, status))
                    })
                    .collect();
                let Some(prefix) = prefix else { continue };
                for (r, status) in prefix {
                    next.request_mut(id, r).unwrap().status = status;
                }
            }
            let message = if outcome == Outcome::Success && w.kind == WaitKind::Mailbox {
                s.mailboxes[&id].front().cloned()
            } else {
                None
            };
            if let Some(request) = w.request {
                if outcome == Outcome::Success {
                    next.request_mut(id, request).unwrap().status = RequestStatus::SUCCESS;
                }
                if outcome == Outcome::External {
                    next.request_mut(id, request).unwrap().status = RequestStatus::ERROR;
                }
            }
            if w.kind == WaitKind::Fence && outcome == Outcome::Success {
                for request in &w.fence {
                    next.request_mut(id, *request).unwrap().status = RequestStatus::SUCCESS;
                }
            }
            if let Some(request) = failure {
                next.request_mut(id, request).unwrap().status = RequestStatus::ERROR;
                if next.contexts[&id].suspended.is_some() {
                    let record = failure_record(&next, id, w.pc, request)?;
                    next.contexts
                        .get_mut(&id)
                        .unwrap()
                        .suspended
                        .as_mut()
                        .unwrap()
                        .failure = Some(record);
                }
            }
            let wait = next.contexts.get_mut(&id).unwrap().waiting_mut().unwrap();
            wait.outcome = outcome;
            wait.failure = failure;
            wait.message = message;
            next_stage(&mut next, inputs);
            out.push(edge(format!("latch:{id:?}:{outcome:?}"), next));
        }
    }
    Ok(out)
}
fn interrupt(s: &AnalysisState, n: usize, inputs: &AnalysisInputs<'_>) -> Result<Vec<Transition>> {
    let id = ids(s)[n];
    let c = &s.contexts[&id];
    let mut none = s.clone();
    next_stage(&mut none, inputs);
    let must_interrupt = c.special.irq_must & c.special.irq_mask != 0;
    let mut out = if must_interrupt {
        vec![]
    } else {
        vec![edge("interrupt-none", none)]
    };
    if inputs.deployment().mode() & 4 == 0
        || c.bank.handler
        || c.suspended.is_some()
        || c.bank.resources.commit_remaining != 0
        || matches!(
            c.execution,
            Execution::Halted | Execution::Faulted | Execution::DoubleFault
        )
    {
        if out.is_empty() {
            let mut next = s.clone();
            next_stage(&mut next, inputs);
            out.push(edge("interrupt-masked", next));
        }
        return Ok(out);
    }
    // Every enabled external source may become pending; lowest source wins.
    // The environment choice is made before publication, including wait success.
    for bit in 0..16 {
        if c.special.irq_mask & (1 << bit) == 0 {
            continue;
        }
        let mut next = s.clone();
        let ctx = next.contexts.get_mut(&id).unwrap();
        ctx.special.irq_may |= 1 << bit;
        ctx.special.irq_must |= 1 << bit;
        suspend(&mut next, id, Cause::interrupt(bit).unwrap(), inputs)?;
        next_stage(&mut next, inputs);
        out.push(edge(format!("interrupt:{id:?}:{bit}"), next));
        if c.special.irq_must & (1 << bit) != 0 {
            break;
        }
    }
    Ok(out)
}
fn publish(s: &AnalysisState, n: usize, inputs: &AnalysisInputs<'_>) -> Result<Vec<Transition>> {
    let id = ids(s)[n];
    let c = &s.contexts[&id];
    let mut next = s.clone();
    if c.suspended.is_none()
        && matches!(c.execution, Execution::Waiting)
        && let Some(w) = &c.wait
        && w.outcome != Outcome::Pending
        && w.minimum.zero()
    {
        if matches!(w.outcome, Outcome::Deadline | Outcome::External) {
            suspend(
                &mut next,
                id,
                if w.outcome == Outcome::Deadline {
                    Cause::Deadline
                } else {
                    Cause::External
                },
                inputs,
            )?;
        } else {
            let mut writes = vec![];
            let mut value = Value::unknown();
            match w.kind {
                WaitKind::Async | WaitKind::Dma => {
                    let request = w.request.unwrap();
                    let b = &mut next.contexts.get_mut(&id).unwrap().bank;
                    let r = b
                        .resources
                        .tags
                        .iter()
                        .chain(&b.resources.dma)
                        .flatten()
                        .find(|r| r.identity == Some(request))
                        .unwrap();
                    if matches!(r.operation, Opcode::Stg | Opcode::MboxSend) {
                        value = Value::constant(0)
                    }
                    let (dma, tag, _, _) = request_slots(s, id)
                        .into_iter()
                        .find(|r| r.2 == request)
                        .unwrap();
                    writes = memory::consume_request(b, dma, tag)?;
                    if next.ownership.iter().any(
                        |o| matches!(o.state,Ownership::Transferring{request:r,..} if r==request),
                    ) {
                        next.ownership_receipts.insert(request);
                    }
                }
                WaitKind::Mailbox => {
                    let m = next
                        .mailboxes
                        .get_mut(&id)
                        .unwrap()
                        .pop_front()
                        .ok_or_else(|| {
                            error(
                                "mailbox publication",
                                "latched message disappeared",
                                "retain FIFO ownership during suspension",
                            )
                        })?;
                    if w.message
                        .as_ref()
                        .is_none_or(|old| old.identity != m.identity)
                    {
                        return Err(error(
                            "mailbox identity",
                            "different message at publication",
                            "preserve the latched receive",
                        ));
                    }
                    if let Some(release) = m.release {
                        let object=next.ownership.iter_mut().find(|o| matches!(o.state,Ownership::Released {from,to,request} if request==release && Some(from)==m.sender && to==id))
                            .ok_or_else(|| error("ownership acquire","message does not match a live released allocation","consume the generation-bound release for this receiver"))?;
                        if !next.ownership_receipts.remove(&release)
                            || m.value.range.singleton()
                                != Some(super::ownership::pointer(object, id))
                        {
                            return Err(error(
                                "ownership acquire",
                                "missing producer receipt or altered payload",
                                "complete the producer consuming wait before release",
                            ));
                        }
                        let (from, to, request) = object.state.transfer().unwrap();
                        if let Some(cache) = next
                            .contexts
                            .get_mut(&id)
                            .unwrap()
                            .bank
                            .resources
                            .cache
                            .as_mut()
                        {
                            let start = super::ownership::pointer(object, id) / cache.line;
                            let end = (super::ownership::pointer(object, id) + object.bytes - 1)
                                / cache.line;
                            cache.fresh.retain(|l| *l < start || *l > end);
                        }
                        object.state = Ownership::Acquired { from, to, request };
                        // The message consumed this linear delivery authorization.
                        // Terminal sender tags retain their allocation, captured
                        // operands and irreversible enqueue progress, not a second
                        // permission to deliver the already-acquired object.
                        for c in next.contexts.values_mut() {
                            for bank in std::iter::once(&mut c.bank)
                                .chain(c.suspended.iter_mut().map(|u| &mut u.bank))
                            {
                                for q in bank
                                    .resources
                                    .tags
                                    .iter_mut()
                                    .flatten()
                                    .filter(|q| q.release == Some(release))
                                {
                                    if q.status.may_pending() || q.progress.confirmed.min() != 8 {
                                        return Err(error(
                                            "release token consumption",
                                            "sender may still deliver this allocation",
                                            "establish atomic terminal enqueue before acquisition",
                                        ));
                                    }
                                    q.release = None;
                                }
                            }
                        }
                    }
                    value = m.value;
                }
                WaitKind::Fence => {}
            }
            let c = next.contexts.get_mut(&id).unwrap();
            if let Some(dst) = w.destination
                && !dst.constant()
            {
                c.bank.forget_scalar(dst.index);
                c.bank.registers.scalar[dst.index as usize] = Value {
                    poison: false,
                    ..value
                };
            }
            c.pc = w.continuation;
            c.wait = None;
            c.execution = Execution::Running;
            c.entry = EntryKind::ControlFlow;
            for (f, guaranteed) in writes {
                invalidate_write(&mut next, (id, false), &f, guaranteed, true);
            }
        }
    }
    next_stage(&mut next, inputs);
    Ok(vec![edge(format!("publish:{id:?}"), next)])
}
fn privilege(pc: usize, bank: &BankFacts, inputs: &AnalysisInputs<'_>) -> Result<()> {
    let region = inputs
        .image()
        .regions()
        .iter()
        .find(|r| {
            r.executable && pc as u64 >= r.base && (pc as u64) < r.base + r.bytes.len() as u64 / 4
        })
        .ok_or_else(|| {
            error(
                "execution region",
                "PC is not executable",
                "use a verified bundle start",
            )
        })?;
    if region.supervisor && !bank.supervisor {
        return Err(error(
            "privilege edge",
            "user enters supervisor code",
            "use a checked trap entry",
        ));
    }
    Ok(())
}
fn begin_wait(
    s: &AnalysisState,
    id: ContextId,
    b: &Bundle,
    inputs: &AnalysisInputs<'_>,
    names: &mut Names,
) -> Result<Vec<Transition>> {
    let ctx = &s.contexts[&id];
    let bank = &ctx.bank;
    let i = &b.instructions[0];
    if bank.handler || !bank.resources.stores.is_empty() || bank.resources.commit_remaining != 0 {
        return Err(error(
            "wait epoch",
            "wait in handler/epoch/commit",
            "close resources before waiting",
        ));
    }
    for a in i.accesses() {
        let r = match a {
            Access::Read(r) => r,
            Access::Write(w) => w.register,
        }
        .physical(bank.registers.rrb);
        if bank.registers.ready.contains_key(&r) {
            return Err(error(
                "register readiness",
                "wait operand/destination has a pending write",
                "wait for its old result before beginning the wait",
            ));
        }
    }
    let (kind, request, destination) = match i.opcode {
        Opcode::LdgWait => (
            WaitKind::Async,
            bank.resources.tags[i.ra as usize]
                .as_ref()
                .and_then(|r| r.identity),
            Some(bank.physical(Bank::Scalar, i.rd)),
        ),
        Opcode::DmaWait => (
            WaitKind::Dma,
            bank.resources.dma[i.rd as usize]
                .as_ref()
                .and_then(|r| r.identity),
            None,
        ),
        Opcode::MboxRecv => (
            WaitKind::Mailbox,
            None,
            Some(bank.physical(Bank::Scalar, i.rd)),
        ),
        _ => (WaitKind::Fence, None, None),
    };
    if matches!(kind, WaitKind::Async | WaitKind::Dma) && request.is_none() {
        return Err(error(
            "wait lifetime",
            "wait names a free tag",
            "reserve it on every incoming path",
        ));
    }
    let class = match kind {
        WaitKind::Async => 0,
        WaitKind::Dma => 1,
        WaitKind::Mailbox => 2,
        WaitKind::Fence => 3,
    };
    let original_budget =
        (inputs.deployment().mode() & 1 != 0).then_some(ctx.special.budgets[class]);
    let fence = if kind == WaitKind::Fence {
        request_slots(s, id).into_iter().map(|r| r.2).collect()
    } else {
        BTreeSet::new()
    };
    let extent = if kind == WaitKind::Dma {
        s.request(id, request.unwrap())
            .unwrap()
            .publication_extent()
    } else {
        super::domain::WordRange::constant(0)
    };
    let no_op_possible = request
        .and_then(|r| s.request(id, r))
        .is_some_and(|r| matches!(r.action, TagAction::Fill { .. }));
    let publications = if no_op_possible && extent.max() != 0 {
        vec![super::domain::WordRange::constant(0), extent]
    } else {
        vec![extent]
    };
    let mut out = vec![];
    let publications: BTreeSet<_> = publications
        .into_iter()
        .flat_map(|extent| Countdown::from_range(extent).split_publication())
        .collect();
    for publication in publications {
        let wait = WaitFacts {
            identity: names.fresh()?,
            pc: b.pc,
            continuation: b.end,
            kind,
            destination,
            request,
            fence: fence.clone(),
            original_budget,
            deadline: original_budget.map(Countdown::exact),
            minimum: Countdown::exact(1),
            outcome: Outcome::Pending,
            failure: None,
            message: None,
            publication,
        };
        let certain = wait_certainly_ready(s, id, &wait);
        // A response/publication at the first boundary can still give D=1.
        // Keep a deferred-owner alternative until that boundary as well as
        // the conservative eager-yield alternative. Neither invents readiness.
        let decisions: &[bool] = if inputs.deployment().mode() & 2 != 0 || certain {
            &[false]
        } else if wait_may_finish_one(s, id, &wait, inputs) {
            &[false, true]
        } else {
            &[true]
        };
        for yield_owner in decisions {
            let mut next = s.clone();
            if !yield_owner && inputs.deployment().mode() & 2 == 0 {
                if certain {
                    select_wait_success(&mut next, id, &wait);
                }
                // If it remains blocked at the first issue opportunity, pick
                // from the issuing owner's successor rather than an old cursor.
                next.cores[id.core as usize].cursor = (id.thread + 1) % inputs.profile().contexts();
            }
            let c = next.contexts.get_mut(&id).unwrap();
            c.execution = Execution::Waiting;
            c.wait = Some(wait.clone());
            c.entry = EntryKind::ControlFlow;
            if *yield_owner {
                release(&mut next, id);
                select(&mut next, id.core, inputs);
            }
            next_stage(&mut next, inputs);
            let mut t = edge(
                format!(
                    "wait-start:{id:?}:{}..{}:yield={yield_owner}",
                    publication.lo, publication.hi
                ),
                next,
            );
            t.actor = Some(id);
            t.issue_pc = Some(b.pc);
            t.evidence.dynamic.insert(DynamicCheck {
                context: id,
                pc: b.pc,
                kind: DynamicCheckKind::WaitDeadlineAndExternalError,
            });
            // Special wait dispatch bypasses memory_effects. Retain the
            // captured generations as explicit runtime obligations here.
            if request.is_some() || !fence.is_empty() {
                t.evidence.dynamic.insert(DynamicCheck {
                    context: id,
                    pc: b.pc,
                    kind: DynamicCheckKind::TagGeneration,
                });
            }
            out.push(t);
        }
    }
    Ok(out)
}
fn selector(value: u64) -> Result<(u8, u8, u8)> {
    let index = (value & 63) as u8;
    let bank = ((value >> 6) & 3) as u8;
    let chunk = ((value >> 8) & 3) as u8;
    if value >> 10 != 0
        || bank != 1 && chunk != 0
        || bank == 1 && index > 31
        || bank == 2 && index > 15
        || bank == 3 && index > 10
    {
        return Err(error(
            "repair selector",
            "reserved selector fields",
            "select a physical r/v/p/b/counter field",
        ));
    }
    Ok((bank, index, chunk))
}
fn repair_write(s: &mut AnalysisState, id: ContextId, i: &crate::v1::Instruction) -> Result<()> {
    let c = s.contexts.get_mut(&id).unwrap();
    if !c.bank.handler || c.suspended.is_none() {
        return Err(error(
            "repair window",
            "window is only available in a drained handler",
            "derive a trap entry first",
        ));
    }
    if !c.bank.quiet()
        || c.bank
            .registers
            .ready
            .contains_key(&c.bank.physical(Bank::Scalar, i.ra))
    {
        return Err(error(
            "quiet point",
            "repair has pending handler writes",
            "finish the handler pipeline first",
        ));
    }
    let mut source = c.bank.r(i.ra).clone();
    source.poison = false;
    source.affine = None;
    source.dependencies.clear();
    if i.rd == 32 {
        let value = source.range.singleton().ok_or_else(|| {
            error(
                "repair selector",
                "selector is not known",
                "prove a finite physical selector",
            )
        })?;
        selector(value)?;
        c.special.selector = Some(value as u16);
        return Ok(());
    }
    let (bank, index, _chunk) = selector(c.special.selector.ok_or_else(|| {
        error(
            "repair selector",
            "CTXSEL has not been established",
            "select the saved physical field first",
        )
    })? as u64)?;
    let saved = &mut c.suspended.as_mut().unwrap().bank;
    if !saved.registers.ready.is_empty() || saved.resources.commit_remaining != 0 {
        return Err(error(
            "repair drain",
            "saved writes have not drained",
            "wait for handler entry",
        ));
    }
    if i.rd == 34 {
        if bank > 1 || source.range.max() > 1 {
            return Err(error(
                "repair poison",
                "poison write needs a data register and value 0/1",
                "use the physical scalar/vector selector",
            ));
        }
        if bank == 0 && index != 0 {
            saved.forget_scalar(index);
            saved.registers.scalar[index as usize].poison = source.range.max() != 0;
        } else if bank == 1 {
            saved.registers.vector[index as usize].poison = source.range.max() != 0;
        }
    } else {
        match bank {
            0 if index != 0 => {
                saved.forget_scalar(index);
                saved.registers.scalar[index as usize] = source;
            }
            1 => {
                let old = &saved.registers.vector[index as usize];
                let mut value = Value::unknown();
                value.poison = false;
                value.dependencies = old.dependencies.clone();
                saved.registers.vector[index as usize] = value;
            }
            2 if index != 0 => {
                if source.range.max() > 1 {
                    return Err(error(
                        "repair predicate",
                        "predicate data exceeds 0/1",
                        "prove a boolean value",
                    ));
                }
                saved.forget_predicate(index);
                saved.registers.predicates[index as usize].truth = if source.range.max() == 0 {
                    1
                } else if source.range.min() == 1 {
                    2
                } else {
                    3
                };
            }
            3 => match index {
                0..=7 => {
                    saved.registers.branch[index as usize] = source;
                    saved.registers.preparations[index as usize] = None;
                }
                8 => saved.registers.lc = source,
                9 => saved.registers.ec = source,
                10 => {
                    let rrb = source
                        .range
                        .singleton()
                        .filter(|v| *v < 64)
                        .ok_or_else(|| {
                            error(
                                "repair mapping",
                                "RRB is not proven in 0..63",
                                "establish a known mapping",
                            )
                        })?;
                    saved.registers.rrb = rrb as u8;
                }
                _ => unreachable!(),
            },
            _ => {}
        }
    }
    Ok(())
}
fn read_special(c: &ContextFacts, register: u8) -> Result<Option<Value>> {
    if matches!(register, 38 | 39) {
        let Some(saved) = &c.suspended else {
            return Ok(Some(Value::unknown()));
        };
        let Some(f) = &saved.failure else {
            return Ok(Some(Value::unknown()));
        };
        // A saved interrupt can contain a newly latched error without that
        // error being the reported cause. Retained CSR contents are unproved.
        if saved.cause != Cause::External {
            return Ok(Some(Value::unknown()));
        }
        let range = if register == 39 {
            f.progress.confirmed
        } else {
            let low = 1 + 2 * u64::from(f.dma) + 4 * f.tag as u64;
            super::domain::WordRange::new(low, (u64::MAX - 63) + low, 64).unwrap()
        };
        return Ok(Some(Value {
            range,
            ..Value::constant(0)
        }));
    }
    if matches!(register, 32..=34) {
        let saved = c.suspended.as_ref().ok_or_else(|| {
            error(
                "repair window",
                "no suspended context",
                "read windows only after drain",
            )
        })?;
        if register == 32 {
            return Ok(c.special.selector.map(|v| Value::constant(v as u64)));
        }
        let (bank, index, _) = selector(c.special.selector.ok_or_else(|| {
            error(
                "repair selector",
                "no physical selection",
                "set CTXSEL first",
            )
        })? as u64)?;
        let mut value = if register == 34 {
            if bank > 1 {
                return Err(error(
                    "repair poison",
                    "control/predicate has no poison bit",
                    "select a data register",
                ));
            }
            let poison = if bank == 0 {
                saved.bank.registers.scalar[index as usize].poison
            } else {
                saved.bank.registers.vector[index as usize].poison
            };
            if poison {
                Value::unknown()
            } else {
                Value::constant(0)
            }
        } else {
            match bank {
                0 => saved.bank.registers.scalar[index as usize].clone(),
                1 => Value::unknown(),
                2 => {
                    let t = saved.bank.registers.predicates[index as usize].truth;
                    Value {
                        range: if t == 1 {
                            super::domain::WordRange::constant(0)
                        } else if t == 2 {
                            super::domain::WordRange::constant(1)
                        } else {
                            super::domain::WordRange::new(0, 1, 1).unwrap()
                        },
                        ..Value::constant(0)
                    }
                }
                _ => match index {
                    0..=7 => saved.bank.registers.branch[index as usize].clone(),
                    8 => saved.bank.registers.lc.clone(),
                    9 => saved.bank.registers.ec.clone(),
                    10 => Value::constant(saved.bank.registers.rrb as u64),
                    _ => unreachable!(),
                },
            }
        };
        if register == 34 && value.range.singleton().is_none() {
            value.range = super::domain::WordRange::new(0, 1, 1).unwrap();
        }
        value.poison = false;
        value.affine = None;
        value.dependencies.clear();
        return Ok(Some(value));
    }
    Ok(None)
}
/// Snapshot only potentially active reads. Their conditional writes are applied
/// inside the ordinary transfer relation using pre-issue guard alternatives.
fn control_reads(
    b: &Bundle,
    c: &ContextFacts,
    inputs: &AnalysisInputs<'_>,
) -> Result<BTreeMap<u8, Value>> {
    let mut reads = BTreeMap::new();
    for i in &b.instructions {
        if i.opcode != Opcode::MovSr
            || c.bank.registers.predicates[c.bank.p(i.guard) as usize].truth & 2 == 0
            || matches!(i.ra, 32..=34) && c.suspended.is_none()
        {
            continue;
        }
        // The absent-window case above remains an architectural issue fault,
        // rather than a demand to prove that every read is dynamically valid.
        if let Some(value) = read_special(c, i.ra)? {
            reads.insert(i.ra, value);
        }
        let value = match i.ra {
            1 => Some(inputs.deployment().mode() as u64),
            16 => Some(c.special.tvec as u64),
            17 => Some(c.special.epc as u64),
            18 => c.suspended.as_ref().map(|s| s.cause as u64),
            22 => Some(c.special.retry as u64 | ((c.special.alternate as u64) << 1)),
            24..=27 => Some(c.special.budgets[(i.ra - 24) as usize]),
            28 => Some(c.special.irq_mask as u64),
            _ => None,
        };
        if let Some(value) = value {
            reads.insert(i.ra, Value::constant(value));
        }
    }
    Ok(reads)
}
fn special_write(
    s: &mut AnalysisState,
    id: ContextId,
    i: &crate::v1::Instruction,
    inputs: &AnalysisInputs<'_>,
) -> Result<bool> {
    let selected = inputs.for_core(id.core)?;
    let inputs = &selected;
    if i.opcode != Opcode::MovRs || !matches!(i.rd,1|16..=22|24..=29|32..=34) {
        return Ok(false);
    }
    let c = &s.contexts[&id];
    if !c.bank.supervisor {
        return Err(error(
            "privilege",
            "special write requires supervisor",
            "use a privileged entry",
        ));
    }
    if !c.bank.quiet() {
        return Err(error(
            "quiet point",
            "special write has open resources",
            "drain and consume resources",
        ));
    }
    if matches!(i.rd, 32..=34) {
        repair_write(s, id, i)?;
        return Ok(true);
    }
    let source = c.bank.r(i.ra);
    if c.bank
        .registers
        .ready
        .contains_key(&c.bank.physical(Bank::Scalar, i.ra))
    {
        return Err(error(
            "register readiness",
            "special source is pending",
            "delay the write",
        ));
    }
    let value = source.range.singleton().ok_or_else(|| {
        error(
            "special value",
            "control value is not proven constant",
            "establish a bounded control value",
        )
    })?;
    match i.rd {
        1 => {
            if value != inputs.deployment().mode() as u64 {
                return Err(error(
                    "deployment mode",
                    "dynamic MODE change needs a new checked deployment",
                    "revalidate scheduling and core-wide ownership",
                ));
            }
            if s.contexts.iter().any(|(other, c)| {
                other.core == id.core
                    && (!c.bank.quiet() || c.suspended.is_some() || c.wait.is_some())
            }) {
                return Err(error(
                    "core quiescence",
                    "another context has resources or a suspended wait",
                    "quiesce the complete core",
                ));
            }
        }
        16 => {
            let pc = usize::try_from(value).map_err(|_| {
                error(
                    "handler target",
                    "TVEC exceeds host size",
                    "use a bundle PC",
                )
            })?;
            if pc != 0 && !inputs.image().handlers().iter().any(|h| h.pc == pc) {
                return Err(error(
                    "handler entry",
                    "TVEC is not declared supervisor metadata",
                    "declare the handler root",
                ));
            }
            s.contexts.get_mut(&id).unwrap().special.tvec = pc;
        }
        17 => {
            let pc = usize::try_from(value)
                .map_err(|_| error("resume target", "EPC overflow", "use a bundle PC"))?;
            if !inputs.program().bundles().contains_key(&pc) {
                return Err(error(
                    "resume target",
                    "EPC is not a bundle start",
                    "use a checked quiet alternate",
                ));
            }
            if c.suspended.is_none() {
                return Err(error(
                    "repair window",
                    "EPC write outside a suspension",
                    "derive a drained handler entry",
                ));
            }
            s.contexts.get_mut(&id).unwrap().special.epc = pc;
        }
        22 => {
            if value > 3 {
                return Err(error(
                    "trap status",
                    "reserved TSTATUS bits",
                    "use retry/alternate flags",
                ));
            }
            let c = s.contexts.get_mut(&id).unwrap();
            if c.suspended.is_none() {
                return Err(error(
                    "trap status",
                    "no suspended context",
                    "enter through a trap",
                ));
            }
            c.special.retry = value & 1 != 0;
            c.special.alternate = value & 2 != 0;
        }
        24..=27 => {
            if value == 0 {
                return Err(error(
                    "wait budget",
                    "zero duration",
                    "use a positive budget",
                ));
            }
            s.contexts.get_mut(&id).unwrap().special.budgets[(i.rd - 24) as usize] = value;
        }
        28 => {
            if value > 0xffff {
                return Err(error("IRQ mask", "reserved bits", "mask to 16 sources"));
            }
            s.contexts.get_mut(&id).unwrap().special.irq_mask = value as u16;
        }
        29 => {
            if value > 0xffff {
                return Err(error(
                    "IRQ pending",
                    "reserved bits",
                    "use a 16-bit acknowledge",
                ));
            }
            let c = s.contexts.get_mut(&id).unwrap();
            c.special.irq_may &= !(value as u16);
            c.special.irq_must &= !(value as u16);
        }
        _ => {
            return Err(error(
                "special register",
                "write to a read-only trap register",
                "use a writable control register",
            ));
        }
    }
    Ok(true)
}
fn issue(
    s: &AnalysisState,
    core: u8,
    inputs: &AnalysisInputs<'_>,
    names: &mut Names,
    working_limit: usize,
) -> Result<Vec<Transition>> {
    let mut base = s.clone();
    select(&mut base, core, inputs);
    let Some(id) = active_owner(&base, core, inputs) else {
        next_stage(&mut base, inputs);
        return Ok(vec![edge(format!("idle:{core}"), base)]);
    };
    let selected = inputs.for_core(core)?;
    let inputs = &selected;
    let c = &base.contexts[&id];
    let b = inputs.program().bundles().get(&c.pc).ok_or_else(|| {
        error(
            "control target",
            "PC is not a bundle start",
            "fix the control edge",
        )
    })?;
    privilege(c.pc, &c.bank, inputs)?;
    // Mandatory policy precedes every special dispatcher and fault shortcut.
    super::handler::check_issue(b, c)?;
    transfer::check_entry(b.pc, &c.bank, inputs.program())?;
    let guards: BTreeSet<_> = b
        .instructions
        .iter()
        .map(|i| c.bank.p(i.guard))
        .chain(b.instructions.iter().filter_map(|i| match i.descriptor {
            crate::v1::Descriptor::Predicate(p) => Some(c.bank.p(p)),
            _ => None,
        }))
        .filter(|p| c.bank.registers.predicates[*p as usize].truth == 3)
        .collect();
    let targets = match b.instructions.last().unwrap().opcode {
        Opcode::BrRet => inputs.program().control().returns.len().max(1),
        Opcode::BrReg => c.bank.registers.preparations[b.instructions.last().unwrap().rd as usize]
            .as_ref()
            .map_or(1, |p| p.targets.len().max(1)),
        _ => 1,
    };
    let alternatives = (1usize << guards.len().min(16))
        .saturating_mul(targets)
        .saturating_mul(2)
        .saturating_add(10);
    if base.estimated_bytes().saturating_mul(alternatives) > working_limit {
        return Err(error(
            "transition memory",
            "issue alternatives and scratch exceed the working-set limit",
            "split the bundle/control targets or increase the explicit limit",
        ));
    }
    let last = b.instructions.last().unwrap();
    let mut env = Environment {
        code_regions: Some(inputs.image().regions()),
        local_words: Some(&base.cores[id.core as usize].words),
        context: id,
        deployment: inputs.deployment(),
        profile: inputs.profile(),
        proofs: inputs.proofs(),
        ownership: Some(&base.ownership),
        control_reads: None,
    };
    if matches!(
        last.opcode,
        Opcode::LdgWait | Opcode::DmaWait | Opcode::MboxRecv | Opcode::Fence
    ) {
        return begin_wait(&base, id, b, inputs, names);
    }
    transfer::check_issue_contract(b, &c.bank)?;
    let issue_faults = faults::issue(b, c, inputs, &env)?;
    if issue_faults.definite && last.opcode != Opcode::Trap {
        let evidence = transfer::audit(b, &c.bank, inputs.program(), &env)?;
        return issue_faults
            .candidates
            .iter()
            .map(|(syllable, cause, kind)| {
                let mut t = fault_edge(&base, id, *cause, inputs)?;
                t.label = format!("{}:syllable{}", t.label, syllable);
                t.evidence = evidence.clone();
                t.evidence.dynamic.insert(DynamicCheck {
                    context: id,
                    pc: b.pc,
                    kind: kind.clone(),
                });
                Ok(t)
            })
            .collect();
    }
    let control_reads = control_reads(b, c, inputs)?;
    env.control_reads = Some(&control_reads);
    let mut out = vec![];
    if last.opcode == Opcode::Eret {
        if !c.bank.handler || !c.bank.quiet() {
            return Err(error(
                "resume entry",
                "eret needs a quiet handler bank",
                "complete handler writes first",
            ));
        }
        let saved = c.suspended.as_ref().ok_or_else(|| {
            error(
                "resume entry",
                "no suspended user state",
                "derive the handler from a checked predecessor",
            )
        })?;
        if c.special.epc == saved.pc {
            if saved.wait.as_ref().is_some_and(|w| {
                w.request.is_some_and(|r| base.request(id, r).is_none())
                    || w.fence.iter().any(|r| base.request(id, *r).is_none())
            }) {
                return Err(error(
                    "retry contract",
                    "original suspended wait references a discarded allocation",
                    "use an independently authorized quiet alternate; never reissue or consume the retired request",
                ));
            }
            if !saved.retryable || !c.special.retry {
                return Err(error(
                    "retry contract",
                    "failure is not automatically retryable",
                    "use an authorized recovery path",
                ));
            }
        } else if !c.special.alternate || !saved.bank.quiet() {
            return Err(error(
                "alternate entry",
                "alternate restart is not authorized and quiet",
                "resolve resources and validate the alternate contract",
            ));
        }
        let resume = ResumeTransition {
            context: id,
            handler_entry: saved.handler_entry.ok_or_else(|| {
                error(
                    "resume origin",
                    "instruction handler has no checked original entry",
                    "derive dispatch through a declared handler root",
                )
            })?,
            issue_pc: b.pc,
            epc: c.special.epc,
            alternate: c.special.epc != saved.pc,
        };
        let mut next = base.clone();
        let c = next.contexts.get_mut(&id).unwrap();
        if c.special.epc != saved.pc {
            let target = c.special.epc;
            let saved = c.suspended.as_mut().unwrap();
            saved.pc = target;
            saved.resume_entry = EntryKind::AlternateQuiet;
            saved.execution = Execution::Running;
            saved.wait = None;
        }
        next.contexts.get_mut(&id).unwrap().execution = Execution::ResumeFetch(Countdown::exact(1));
        next_stage(&mut next, inputs);
        let mut transition = edge(format!("eret:{id:?}"), next);
        transition.resume = Some(resume);
        return Ok(vec![transition]);
    }
    if last.opcode == Opcode::TagCancel {
        if !c.bank.handler || c.suspended.is_none() {
            return Err(error(
                "tag cancellation",
                "discard requires a drained handler entry",
                "do not cancel normal pending work",
            ));
        }
        let mut next = base.clone();
        let saved = next
            .contexts
            .get_mut(&id)
            .unwrap()
            .suspended
            .as_mut()
            .unwrap();
        let dma = last.ra != 0;
        let table = if dma {
            &saved.bank.resources.dma[..]
        } else {
            &saved.bank.resources.tags[..]
        };
        let record = table[last.rd as usize].as_ref().map(|q| DiscardedRequest {
            identity: q.identity.unwrap(),
            dma,
            tag: last.rd,
            site: q.site,
            discard_pc: b.pc,
            operation: q.operation,
            bytes: q.bytes,
            max_progress: q.progress_bound(),
            status: q.status,
            progress: q.progress.clone(),
        });
        memory::discard_request(&mut saved.bank, dma, last.rd)?;
        saved.discarded.push(record.unwrap());
        let c = next.contexts.get_mut(&id).unwrap();
        c.pc = b.end;
        c.execution = Execution::Delay(Countdown::exact(1));
        next_stage(&mut next, inputs);
        let mut t = edge(format!("tag-discard:{id:?}"), next);
        t.actor = Some(id);
        t.issue_pc = Some(b.pc);
        t.evidence.dynamic.insert(DynamicCheck {
            context: id,
            pc: b.pc,
            kind: DynamicCheckKind::TagGeneration,
        });
        return Ok(vec![t]);
    }
    if last.opcode == Opcode::Halt {
        let (_, evidence) = transfer::issue(b, &c.bank, inputs.program(), &env)?;
        let mut next = base.clone();
        next.contexts.get_mut(&id).unwrap().execution = Execution::Halted;
        release(&mut next, id);
        next_stage(&mut next, inputs);
        let mut t = edge(format!("halt:{id:?}"), next);
        t.actor = Some(id);
        t.issue_pc = Some(b.pc);
        t.evidence = evidence;
        return Ok(vec![t]);
    }
    if last.opcode == Opcode::Trap {
        return Ok(vec![fault_edge(&base, id, Cause::Trap, inputs)?]);
    }
    let mut special = base.clone();
    if special_write(&mut special, id, last, inputs)? {
        let c = special.contexts.get_mut(&id).unwrap();
        c.pc = b.end;
        c.entry = EntryKind::ControlFlow;
        c.execution = Execution::Delay(Countdown::exact(1));
        next_stage(&mut special, inputs);
        let mut t = edge(format!("special:{id:?}:{}", last.rd), special);
        t.actor = Some(id);
        t.issue_pc = Some(b.pc);
        t.evidence.dynamic.insert(DynamicCheck {
            context: id,
            pc: b.pc,
            kind: DynamicCheckKind::OperandPoison,
        });
        out.push(t);
    } else {
        let (edges, evidence) = transfer::issue(b, &c.bank, inputs.program(), &env)?;
        for e in edges {
            let mut next = base.clone();
            let c = next.contexts.get_mut(&id).unwrap();
            c.pc = e.pc;
            c.bank = e.state;
            c.entry = EntryKind::ControlFlow;
            c.execution = Execution::Delay(e.duration);
            for (_, _, f) in &e.accesses {
                if matches!(f.space, Space::Local(_)) && !f.empty() {
                    let owned = next.ownership.iter().any(|o| {
                        Some(o.core)
                            == match f.space {
                                Space::Local(core) => Some(core),
                                _ => None,
                            }
                            && o.state.holder() == Some(id)
                            && f.starts.min() >= o.base
                            && f.starts.max() as u128 + f.bytes as u128
                                <= o.base as u128 + o.bytes as u128
                    });
                    if !owned {
                        return Err(error(
                            "deployment ownership",
                            "access has unknown/transferring ownership",
                            "establish a checked ownership transition before access",
                        ));
                    }
                }
            }
            if last.opcode == Opcode::Halt {
                next.contexts.get_mut(&id).unwrap().execution = Execution::Halted;
                release(&mut next, id);
            }
            next.bind_new_requests(names)?;
            super::ownership::capture_release(&base, &mut next, id, b.pc)?;
            // A reservation is not a write. Inbound data and speculative
            // commit invalidate at their respective publication boundaries.
            for (_, syllable, f) in &e.accesses {
                if f.write {
                    let i = b
                        .instructions
                        .iter()
                        .find(|i| i.syllable == *syllable)
                        .unwrap();
                    if matches!(i.opcode, Opcode::ScStw | Opcode::ScStd) {
                        if memory::cache_hit(i, &base.contexts[&id].bank) != Some(false) {
                            invalidate_write(&mut next, (id, false), f, false, true);
                        }
                    } else {
                        // Buffering invalidates aliases but does not alter
                        // committed local bytes or unforwarded load data.
                        invalidate_write(&mut next, (id, false), f, true, i.opcode != Opcode::StS);
                    }
                }
            }
            for i in &b.instructions {
                if i.opcode == Opcode::StLsd
                    && base.contexts[&id].bank.registers.predicates
                        [base.contexts[&id].bank.p(i.guard) as usize]
                        .truth
                        == 2
                    && let crate::v1::Descriptor::Memory(m) = i.descriptor
                    && let Some(f) = env.local(base.contexts[&id].bank.r(i.ra), m.offset, 8, true)
                    && let Some(address) = f.starts.singleton()
                    && address.is_multiple_of(8)
                    && !base.contexts[&id].bank.r(i.rd).poison
                    && !base.contexts[&id].bank.r(i.ra).poison
                    && let Some(value) = base.contexts[&id].bank.r(i.rd).range.singleton()
                {
                    if inputs
                        .proofs()
                        .inputs()
                        .iter()
                        .any(|p| matches!(p, crate::v1::deployment::ProofInput::LoopBound { .. }))
                        && base.contexts[&id].bank.registers.lc.range.singleton() == Some(value)
                    {
                        next.cores[id.core as usize].partition_words.insert(address);
                        if next.cores[id.core as usize].partition_words.len() > 32 {
                            return Err(error(
                                "loop precision growth",
                                "more than 32 concrete counter spill cells",
                                "reuse checked preservation slots or simplify the loop proof",
                            ));
                        }
                    }
                    next.cores[id.core as usize]
                        .pending_words
                        .insert(address, value);
                }
            }
            check_ports(&mut next, inputs)?;
            next_stage(&mut next, inputs);
            let mut t = edge(format!("issue:{id:?}:{}", b.pc), next);
            t.actor = Some(id);
            t.issue_pc = Some(b.pc);
            t.evidence = evidence.clone();
            out.push(t);
        }
    }
    // Static obligations above are independent of dynamic issue cancellation.
    for (syllable, cause, kind) in issue_faults.candidates {
        let mut t = fault_edge(&base, id, cause, inputs)?;
        t.label = format!("{}:syllable{}", t.label, syllable);
        t.evidence.dynamic.insert(DynamicCheck {
            context: id,
            pc: b.pc,
            kind,
        });
        out.push(t);
    }
    Ok(out)
}
fn working(states: usize, bytes: usize, limit: usize) -> Result<()> {
    if states.saturating_mul(bytes) > limit {
        Err(error(
            "transition memory",
            "service alternatives exceed the working-set limit",
            "reduce concurrent timing/resource alternatives",
        ))
    } else {
        Ok(())
    }
}
fn fixed(
    mut state: AnalysisState,
    inputs: &AnalysisInputs<'_>,
    limit: usize,
) -> Result<Vec<Transition>> {
    for core in &mut state.cores {
        core.commit_used = [false; 4];
    }
    for (id, c) in &state.contexts {
        state.cores[id.core as usize].commit_used[id.thread as usize] =
            c.bank.resources.commit_remaining != 0
                || c.suspended
                    .as_ref()
                    .is_some_and(|s| s.bank.resources.commit_remaining != 0);
    }
    let publications: Vec<_> = state
        .contexts
        .iter()
        .flat_map(|(id, c)| {
            std::iter::once((false, &c.bank))
                .chain(c.suspended.iter().map(|u| (true, &u.bank)))
                .filter(|(_, bank)| bank.resources.commit_remaining == 1)
                .flat_map(move |(saved, bank)| {
                    bank.resources
                        .commit
                        .iter()
                        .zip(&bank.resources.commit_values)
                        .map(move |(f, v)| ((*id, saved), f.clone(), v.clone()))
                })
        })
        .collect();
    for c in state.contexts.values_mut() {
        tick_context(c)?;
    }
    for (source, f, data) in publications {
        invalidate_memory(&mut state, source, &f);
        if let Space::Local(core) = f.space
            && f.bytes == 8
            && let Some(address) = f.starts.singleton()
            && address.is_multiple_of(8)
            && !data.poison
            && let Some(word) = data.range.singleton()
        {
            state.cores[core as usize].words.insert(address, word);
        }
    }
    for c in &mut state.cores {
        c.words.extend(std::mem::take(&mut c.pending_words));
        c.dma_available = Some(inputs.profile().local_ports().dma_bytes);
    }
    let mut states = vec![state];
    for core in 0..inputs.profile().cores() {
        let mut available = states;
        let owners: Vec<_> = available[0]
            .contexts
            .keys()
            .filter(|id| id.core == core)
            .copied()
            .collect();
        if !owners.is_empty() {
            let start = available[0].cores[core as usize].dma_cursor % owners.len();
            for n in 0..owners.len() {
                let id = owners[(start + n) % owners.len()];
                let mut after = vec![];
                for s in available {
                    let request = s.contexts[&id]
                        .waiting()
                        .and_then(|w| w.request)
                        .and_then(|r| s.request(id, r));
                    let Some(r) = request.filter(|r| r.status.may_success()) else {
                        after.push(s);
                        continue;
                    };
                    let may_be_unready = r.status.may_pending() || r.status.may_error();
                    service_wait(s, id, may_be_unready, &mut after, limit)?;
                }
                available = after;
            }
            for s in &mut available {
                s.cores[core as usize].dma_cursor = (start + 1) % owners.len();
            }
        }
        states = available;
    }
    states
        .into_iter()
        .map(|mut s| {
            check_ports(&mut s, inputs)?;
            next_stage(&mut s, inputs);
            Ok(edge("fixed-publication", s))
        })
        .collect()
}
fn skip_empty(state: &mut AnalysisState, inputs: &AnalysisInputs<'_>) {
    // Deterministic empty boundary substeps have no intermediate observable
    // state. Folding only these no-ops keeps the cycle/interrupt boundaries exact
    // without retaining redundant copies of every register bank.
    loop {
        let noop = match state.stage {
            Stage::Issue(core) => {
                // A physically present but undeployed core has no issue or
                // owner-selection effects. Keep stopped-context host boundaries
                // (including zero-time returns) rather than folding those away.
                !inputs
                    .deployment()
                    .entries()
                    .iter()
                    .any(|e| e.context.core == core)
                    && !state
                        .contexts
                        .values()
                        .any(|c| matches!(c.execution, Execution::Faulted))
            }
            Stage::External(n) => {
                n >= state.contexts.len()
                    || !request_slots(state, ids(state)[n])
                        .iter()
                        .any(|(_, _, r, _)| {
                            state
                                .request(ids(state)[n], *r)
                                .is_some_and(|r| r.eligible && r.status.may_pending())
                        })
            }
            Stage::Latch(n) => state.contexts[&ids(state)[n]]
                .waiting()
                .is_none_or(|w| w.outcome != Outcome::Pending),
            Stage::Interrupt(n) => {
                let c = &state.contexts[&ids(state)[n]];
                inputs.deployment().mode() & 4 == 0
                    || c.special.irq_mask == 0
                    || c.bank.handler
                    || c.suspended.is_some()
                    || c.bank.resources.commit_remaining != 0
                    || matches!(
                        c.execution,
                        Execution::Halted | Execution::Faulted | Execution::DoubleFault
                    )
            }
            Stage::Publish(n) => {
                let c = &state.contexts[&ids(state)[n]];
                c.suspended.is_some()
                    || !matches!(c.execution, Execution::Waiting)
                    || c.wait
                        .as_ref()
                        .is_none_or(|w| w.outcome == Outcome::Pending || !w.minimum.zero())
            }
            _ => false,
        };
        if !noop {
            break;
        }
        next_stage(state, inputs);
    }
}
fn host_returns(
    s: &AnalysisState,
    inputs: &AnalysisInputs<'_>,
    limit: usize,
) -> Result<(bool, Vec<Transition>)> {
    let eligible: Vec<_> = s
        .contexts
        .iter()
        .filter_map(|(id, c)| {
            let selected = inputs.for_core(id.core).ok()?;
            let inputs = &selected;
            let u = c.suspended.as_ref()?;
            if !matches!(c.execution, Execution::Faulted)
                || u.handler_entry.is_some()
                || !u.retryable
                || !c.special.retry
                || c.special.epc != u.pc
                || !u.bank.registers.ready.is_empty()
                || u.bank.resources.commit_remaining != 0
                || !inputs.program().bundles().contains_key(&u.pc)
                || matches!(
                    u.cause,
                    Cause::Deadline | Cause::External | Cause::DoubleFault
                )
                || u.wait.as_ref().is_some_and(|w| {
                    w.request.is_some_and(|r| s.request(*id, r).is_none())
                        || w.fence.iter().any(|r| s.request(*id, *r).is_none())
                })
            {
                None
            } else {
                Some((*id, u.pc))
            }
        })
        .collect();
    if eligible.is_empty() {
        return Ok((false, vec![]));
    }
    if !matches!(s.stage, Stage::Issue(_)) {
        return Ok((true, vec![]));
    }
    working(
        eligible.len() + 2,
        s.estimated_bytes().saturating_add(256),
        limit,
    )?;
    Ok((
        true,
        eligible
            .into_iter()
            .map(|(id, epc)| {
                let mut next = s.clone();
                next.contexts.get_mut(&id).unwrap().execution =
                    Execution::ResumeFetch(Countdown::exact(1));
                let mut t = edge(format!("host-resume:{id:?}"), next);
                t.host_resume = Some(HostResumeTransition { context: id, epc });
                t
            })
            .collect(),
    ))
}
pub(crate) fn successors(
    s: &AnalysisState,
    inputs: &AnalysisInputs<'_>,
    names: &mut Names,
    working_limit: usize,
) -> Result<Vec<Transition>> {
    if s.estimated_bytes().saturating_mul(3) > working_limit {
        return Err(error(
            "transition memory",
            "input and successor scratch exceed the working-set limit",
            "reduce state size or increase the explicit memory limit",
        ));
    }
    if s.identity != inputs.identity() {
        return Err(error(
            "analysis identity",
            "state belongs to different exact inputs",
            "derive fresh analysis inputs",
        ));
    }
    let (host_ready, host) = host_returns(s, inputs, working_limit)?;
    if s.contexts.values().all(|c| {
        matches!(
            c.execution,
            Execution::Halted | Execution::Faulted | Execution::DoubleFault
        ) && c.bank.registers.ready.is_empty()
            && c.bank.resources.commit_remaining == 0
            && c.suspended.as_ref().is_none_or(|u| {
                u.bank.registers.ready.is_empty() && u.bank.resources.commit_remaining == 0
            })
    }) && (matches!(s.stage, Stage::Issue(_)) || !host_ready)
    {
        return Ok(host);
    }
    if let Some(edge) = control(s, inputs)? {
        return Ok(vec![edge]);
    }
    let mut state = s.clone();
    state.rebase(names)?;
    let mut out = match state.stage {
        Stage::Issue(core) => issue(&state, core, inputs, names, working_limit)?,
        Stage::Advance => {
            state.phase = (state.phase + 1) % 4;
            next_stage(&mut state, inputs);
            vec![edge("advance", state)]
        }
        Stage::Fixed => fixed(state, inputs, working_limit)?,
        Stage::External(n) => external(&state, n, inputs, names, working_limit)?,
        Stage::Latch(n) => latch(&state, n, inputs)?,
        Stage::Interrupt(n) => interrupt(&state, n, inputs)?,
        Stage::Publish(n) => publish(&state, n, inputs)?,
    };
    out.extend(host);
    let estimate = out.iter().map(|e| e.state.estimated_bytes()).sum::<usize>();
    if estimate > working_limit {
        return Err(error(
            "transition memory",
            "transition working-set estimate exceeds the configured limit",
            "reduce state alternatives",
        ));
    }
    let mut result = vec![];
    let mut bytes = estimate;
    for transition in out.drain(..) {
        for mut state in split_timers(vec![transition.state.clone()], working_limit)? {
            if transition.host_resume.is_none() {
                skip_empty(&mut state, inputs);
            }
            for c in state.contexts.values_mut() {
                c.bank.retire_dead_origins();
                if let Some(u) = &mut c.suspended {
                    u.bank.retire_dead_origins();
                }
            }
            state.canonicalize();
            bytes = bytes.saturating_add(state.estimated_bytes());
            if bytes > working_limit {
                return Err(error(
                    "transition memory",
                    "combined timer alternatives exceed the working-set limit",
                    "reduce independent timing alternatives",
                ));
            }
            result.push(Transition {
                state,
                ..transition.clone()
            });
        }
    }
    Ok(result)
}
fn control(s: &AnalysisState, inputs: &AnalysisInputs<'_>) -> Result<Option<Transition>> {
    use super::inputs::ControlIntent;
    let Stage::Issue(core) = s.stage else {
        return Ok(None);
    };
    for (index, p) in inputs.proposals().iter().enumerate() {
        if s.control_applied.contains(&index)
            || p.context.core != core
            || !matches!(s.contexts[&p.context].execution, Execution::Running)
            || s.contexts[&p.context].pc != p.at_pc
        {
            continue;
        }
        let base = match p.intent {
            ControlIntent::ForgetOwnership { base }
            | ControlIntent::BeginOwnership { base, .. }
            | ControlIntent::PublishOwnership { base } => base,
        };
        let object = s
            .ownership
            .iter()
            .position(|o| {
                o.core == p.context.core
                    && o.base == base
                    && o.kind == crate::v1::deployment::RangeKind::Owned
            })
            .ok_or_else(|| {
                error(
                    "ownership object",
                    "transferable object is absent",
                    "reference its declared range",
                )
            })?;
        let mut next = s.clone();
        match p.intent {
            ControlIntent::ForgetOwnership { .. } => {
                next.ownership[object].state = Ownership::Unknown
            }
            ControlIntent::BeginOwnership {
                target, dma, tag, ..
            } => {
                if s.ownership[object].state.holder() != Some(p.context) {
                    return Err(error(
                        "ownership transfer",
                        "requester does not own the object",
                        "establish ownership before proposing transfer",
                    ));
                }
                super::ownership::begin(s, p, inputs)?;
                let bank = s.contexts[&p.context].user_bank();
                let request = if dma {
                    bank.resources.dma[tag as usize].as_ref()
                } else {
                    bank.resources.tags[tag as usize].as_ref()
                }
                .ok_or_else(|| {
                    error(
                        "ownership request",
                        "transfer names a free tag",
                        "bind the live allocation before it is consumed",
                    )
                })?;
                let o = &s.ownership[object];
                if !request.leases.iter().any(|f| {
                    f.space == Space::Local(o.core)
                        && f.starts.max() <= o.base
                        && f.starts.min() as u128 + f.bytes as u128
                            >= o.base as u128 + o.bytes as u128
                }) {
                    return Err(error(
                        "ownership lease",
                        "request does not protect the proposed object",
                        "use a lease covering the complete owned object",
                    ));
                }
                next.ownership[object].state = Ownership::Transferring {
                    from: p.context,
                    to: target,
                    request: request.identity.unwrap(),
                };
            }
            ControlIntent::PublishOwnership { .. } => {
                let Ownership::Transferring { from, to, request } = s.ownership[object].state
                else {
                    return Err(error(
                        "ownership publication",
                        "no matching pending transfer",
                        "derive publication from its transfer intent",
                    ));
                };
                if from != p.context || !s.ownership_receipts.contains(&request) {
                    return Err(error(
                        "ownership publication",
                        "inbound data/lease has not been successfully consumed",
                        "wait for this allocation before publishing ownership",
                    ));
                }
                if from == to {
                    next.ownership[object].state = Ownership::Owned(to);
                    next.ownership_receipts.remove(&request);
                } else {
                    super::ownership::release(s, p, inputs)?;
                    next.ownership[object].state = Ownership::Released { from, to, request };
                }
            }
        }
        next.control_applied.insert(index);

        return Ok(Some(edge(format!("ownership-control:{index}"), next)));
    }
    Ok(None)
}
