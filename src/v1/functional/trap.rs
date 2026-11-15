//! Precise suspension and privileged control for the functional backend.
use super::*;
use crate::v1::{
    deployment::RangeKind,
    diagnostic::{ExternalProgress, TagKind},
    verify::{entry::EntryKind, resume::ResumeKind},
};

#[derive(Clone, Default)]
pub(super) struct Control {
    pub tvec: usize,
    pub epc: usize,
    pub retry: bool,
    pub alternate: bool,
    pub mask: u16,
    pub pending: u16,
    pub levels: u16,
    pub selector: Option<u16>,
    pub last_fault: Option<FaultRecord>,
}

#[derive(Clone)]
pub(super) struct Suspension {
    pub user: Context,
    pub fault: FaultRecord,
    pub handler: Option<usize>,
    pub delay: u64,
    pub discarded: Vec<(usize, fabric::LiveRequest)>,
    pub failure: Option<Box<fabric::LiveRequest>>,
    pub resume: Option<(u128, usize, ResumeKind)>,
    pub anchor: Option<Result<Arc<super::resume::Anchor>>>,
}

pub(super) enum Effect {
    Write(u8, u64),
    Discard(u8),
    Return,
}

pub(super) fn record(
    m: &Machine,
    id: ContextId,
    cause: Cause,
    bad_address: Option<u64>,
    external: Option<ExternalProgress>,
    message: &str,
) -> FaultRecord {
    let c = &m.contexts[&id];
    let cause = if c.suspended.is_some() {
        Cause::DoubleFault
    } else {
        cause
    };
    let ready_cycle = c
        .pending
        .iter()
        .map(|r| r.ready_cycle)
        .chain(c.cache_miss_results.iter().map(|(_, at)| *at))
        .chain(c.cache_hits.iter().map(|(at, _, _, _)| *at))
        .chain(c.memory.commit.iter().map(|(at, _)| *at))
        .chain(
            m.cores[id.core as usize]
                .pending_stores
                .iter()
                .filter(|(_, owner, _)| *owner == id)
                .map(|(at, _, _)| *at),
        )
        .max()
        .unwrap_or(m.cycle);
    FaultRecord {
        context: id,
        cause,
        pc: c.pc,
        bad_address,
        detected_cycle: m.cycle,
        ready_cycle,
        retryable: !matches!(
            cause,
            Cause::Deadline | Cause::External | Cause::DoubleFault
        ),
        external,
        message: message.into(),
    }
}

pub(super) fn release(m: &mut Machine, id: ContextId) {
    let core = &mut m.cores[id.core as usize];
    if core.owner == Some(id.thread) {
        core.owner = None;
        core.cursor = (id.thread + 1) % m.installed.approval().profile().contexts();
    }
}

pub(super) fn enter(m: &mut Machine, id: ContextId, f: FaultRecord, trace: &mut Vec<TraceRecord>) {
    release(m, id);
    trace.push(m.trace(id, TraceKind::Fault(f.clone())));
    let c = m.contexts.get_mut(&id).unwrap();
    if c.suspended.is_some() {
        c.trap.last_fault = Some(f.clone());
        c.fault = Some(f);
        return;
    }
    let trap_range = m
        .installed
        .image(id.core)
        .unwrap()
        .deployment()
        .ranges()
        .iter()
        .find(|r| r.context == id && r.kind == RangeKind::Trap)
        .unwrap();
    let handler = (c.trap.tvec != 0).then_some(c.trap.tvec);
    let mut active = Context::new(handler.unwrap_or(c.pc), 0, 0, c.waits);
    active.entry = c.entry;
    active.issue = c.issue;
    active.issue_at = f.ready_cycle + 1;
    active.trap = c.trap.clone();
    active.trap.epc = f.pc;
    active.trap.retry = f.retryable;
    active.trap.alternate = false;
    active.trap.last_fault = Some(f.clone());
    active.registers.scalar[4] = trap_range.base;
    active.registers.scalar[7] = trap_range.base + trap_range.bytes;
    if handler.is_none() {
        active.fault = Some(f.clone());
    } else {
        m.cores[id.core as usize].fetch_counts[0] =
            m.cores[id.core as usize].fetch_counts[0].wrapping_add(1);
    }
    let mut user = std::mem::replace(c, active);
    let delay = user.issue_at.saturating_sub(m.cycle) as u64;
    user.fault = None;
    let failure = user
        .asynchronous
        .wait
        .as_ref()
        .and_then(|w| w.failure)
        .and_then(|key| {
            user.asynchronous
                .requests
                .get(&fabric::slot_index(key.tag.bank, key.tag.index))
                .map(|r| Box::new(r.clone()))
        });
    c.suspended = Some(Box::new(Suspension {
        user,
        fault: f,
        handler,
        delay,
        discarded: vec![],
        failure,
        resume: None,
        anchor: None,
    }));
}

pub(super) fn advance(m: &mut Machine) {
    let now = m.cycle;
    for (&id, c) in &mut m.contexts {
        let Some(saved) = &c.suspended else { continue };
        if let Some((at, pc, kind)) = saved.resume
            && at <= now
        {
            let saved = c.suspended.take().unwrap();
            let mut user = saved.user;
            user.issue = c.issue;
            user.waits = c.waits;
            user.trap = c.trap.clone();
            user.pc = pc;
            user.entry = if kind == ResumeKind::QuietAlternate {
                EntryKind::AlternateQuiet
            } else {
                EntryKind::Retry
            };
            user.issue_at = now
                + if kind == ResumeKind::ExplicitDelay {
                    u128::from(saved.delay)
                } else {
                    0
                };
            if kind == ResumeKind::QuietAlternate {
                user.asynchronous.wait = None;
            }
            let core = &m.cores[id.core as usize];
            user.fetch = core.rom.get(&pc).cloned();
            *c = user;
        } else if saved.handler.is_some() && c.issue_at == now && saved.fault.ready_cycle + 1 == now
        {
            c.entry = EntryKind::HandlerAfterDrain;
        }
    }
}

pub(super) fn prepare_return(m: &mut Machine, id: ContextId, pc: usize, kind: ResumeKind) {
    let c = m.contexts.get_mut(&id).unwrap();
    c.fault = None;
    c.suspended.as_mut().unwrap().resume = Some((m.cycle + 1, pc, kind));
    c.issue_at = m.cycle + 1;
    let core = &mut m.cores[id.core as usize];
    core.fetch_counts[0] = core.fetch_counts[0].wrapping_add(1);
}

pub(super) fn interrupt(m: &mut Machine, trace: &mut Vec<TraceRecord>) {
    let mut take = Vec::new();
    for (&id, c) in &mut m.contexts {
        c.trap.pending |= c.trap.levels;
        let pending = c.trap.pending & c.trap.mask;
        if m.cores[id.core as usize].mode & 4 != 0
            && pending != 0
            && c.suspended.is_none()
            && c.fault.is_none()
            && !c.halted
            && c.memory.commit.is_none()
        {
            take.push((
                id,
                Cause::interrupt(pending.trailing_zeros() as u8).unwrap(),
            ));
        }
    }
    for (id, cause) in take {
        let fault = record(m, id, cause, None, None, "external interrupt");
        enter(m, id, fault, trace);
    }
}

fn selection(value: u64) -> Issued<(usize, usize, usize)> {
    let bank = ((value >> 6) & 3) as usize;
    let index = (value & 63) as usize;
    let chunk = ((value >> 8) & 3) as usize;
    if value >= 1024 || (bank != 1 && chunk != 0) || index >= [64, 32, 16, 11][bank] {
        return Err(Problem::new(
            Cause::Illegal,
            "reserved saved-state selector fields",
        ));
    }
    Ok((bank, index, chunk))
}

fn saved(c: &Context) -> Issued<&Suspension> {
    c.suspended.as_deref().ok_or_else(|| {
        Problem::new(
            Cause::Privilege,
            "saved-state window requires a drained handler",
        )
    })
}

fn selected(c: &Context) -> Issued<(usize, usize, usize)> {
    selection(
        c.trap
            .selector
            .ok_or_else(|| Problem::new(Cause::Illegal, "set CTXSEL before accessing saved state"))?
            .into(),
    )
}

pub(super) fn read(c: &Context, reg: u8) -> Issued<Option<u64>> {
    let policy = &c.trap;
    let fault = policy.last_fault.as_ref();
    let progress = fault.and_then(|f| f.external);
    let suspended_wait = c
        .suspended
        .as_ref()
        .and_then(|s| s.user.asynchronous.wait.as_ref());
    Ok(Some(match reg {
        16 => policy.tvec as u64,
        17 => policy.epc as u64,
        18 => fault.map_or(0, |f| f.cause as u64),
        19 => fault.and_then(|f| f.bad_address).unwrap_or(0),
        20 => fault.map_or(0, |f| f.detected_cycle as u64),
        21 => fault.map_or(0, |f| f.ready_cycle as u64),
        22 => u64::from(policy.retry) | u64::from(policy.alternate) << 1,
        28 => policy.mask.into(),
        29 => policy.pending.into(),
        32..=34 => {
            let r = &saved(c)?.user.registers;
            if reg == 32 {
                return Ok(Some(policy.selector.map_or(0, u64::from)));
            }
            let (bank, n, chunk) = selected(c)?;
            if reg == 34 {
                match bank {
                    0 => u64::from(r.scalar_poison[n]),
                    1 => u64::from(r.vector_poison[n]),
                    _ => {
                        return Err(Problem::new(
                            Cause::Illegal,
                            "selected saved field has no poison bit",
                        ));
                    }
                }
            } else {
                match bank {
                    0 => r.scalar[n],
                    1 => r.vector[n][chunk],
                    2 => u64::from(r.predicate[n]),
                    _ => match n {
                        0..=7 => r.branch[n],
                        8 => r.lc,
                        9 => r.ec,
                        _ => r.rrb.into(),
                    },
                }
            }
        }
        35 => suspended_wait.map_or(0, |w| {
            1 | (u64::from(w.expired) << 1) | (w.state.kind as u64) << 2
        }),
        36 => suspended_wait.map_or(0, |w| w.state.start as u64),
        37 => suspended_wait.and_then(|w| w.state.deadline).unwrap_or(0) as u64,
        38 => progress.map_or(0, |p| {
            1 | (u64::from(p.tag.bank == TagKind::Dma) << 1)
                | (u64::from(p.tag.index) << 2)
                | ((p.tag.generation as u64) << 6)
        }),
        39 => progress.map_or(0, |p| p.completed),
        _ => return Ok(None),
    }))
}

pub(super) fn write(e: &Issue<'_>, reg: u8, value: u64) -> Issued<Option<Effect>> {
    let c = e.context;
    let invalid = || Problem::new(Cause::Illegal, "reserved trap control fields");
    match reg {
        16 if value != 0
            && !e
                .machine
                .installed
                .image(e.id.core)
                .unwrap()
                .handlers()
                .iter()
                .any(|h| h.pc as u64 == value) =>
        {
            return Err(Problem::at(
                Cause::Fetch,
                value,
                "TVEC must name a declared handler",
            ));
        }
        17 => {
            saved(c)?;
            if !usize::try_from(value).is_ok_and(|pc| e.core.rom.contains_key(&pc)) {
                return Err(Problem::at(
                    Cause::Fetch,
                    value,
                    "EPC must name an executable bundle",
                ));
            }
        }
        22 => {
            saved(c)?;
            if value > 3 {
                return Err(invalid());
            }
        }
        28 | 29 if value > u16::MAX.into() => return Err(invalid()),
        32 => {
            saved(c)?;
            selection(value)?;
        }
        33 | 34 => {
            saved(c)?;
            let (bank, index, _) = selected(c)?;
            if reg == 34 && (bank > 1 || value > 1)
                || reg == 33
                    && ((bank == 2 && value > 1) || (bank == 3 && index == 10 && value > 63))
            {
                return Err(invalid());
            }
        }
        16 | 28 | 29 => {}
        _ => return Ok(None),
    }
    Ok(Some(Effect::Write(reg, value)))
}

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>) -> Issued<Effect> {
    let c = e.context;
    let u = saved(c)?;
    if !c.quiet() || !c.supervisor || u.handler.is_none() {
        return Err(Problem::new(
            Cause::Resource,
            "trap operation requires a quiet handler",
        ));
    }
    if i.opcode == Opcode::Eret {
        return Ok(Effect::Return);
    }
    let dma = i.ra != 0;
    let slot = fabric::slot_index(if dma { TagKind::Dma } else { TagKind::Async }, i.rd);
    let approved = e
        .machine
        .installed
        .approval()
        .evidence()
        .resume_contracts
        .recovery_policy()
        .discards()
        .iter()
        .any(|site| {
            site.context() == e.id
                && Some(site.handler_pc()) == u.handler
                && site.pc() == e.bundle.pc
                && site.tag() == i.rd
                && site.is_dma() == dma
        });
    if !approved
        || !u
            .user
            .asynchronous
            .requests
            .get(&slot)
            .is_some_and(|r| r.state.outcome.is_some())
    {
        return Err(Problem::new(
            Cause::Resource,
            "discard requires a checked terminal saved allocation",
        ));
    }
    Ok(Effect::Discard(slot))
}

pub(super) fn apply(m: &mut Machine, id: ContextId, pc: usize, effect: Effect) {
    let c = m.contexts.get_mut(&id).unwrap();
    match effect {
        Effect::Return => unreachable!("checked before issue"),
        Effect::Discard(slot) => {
            let saved = c.suspended.as_mut().unwrap();
            let request = saved.user.asynchronous.requests.remove(&slot).unwrap();
            saved.discarded.push((pc, request));
        }
        Effect::Write(reg, value) => match reg {
            16 => c.trap.tvec = value as usize,
            17 => c.trap.epc = value as usize,
            22 => {
                c.trap.retry = value & 1 != 0;
                c.trap.alternate = value & 2 != 0;
            }
            28 => c.trap.mask = value as u16,
            29 => c.trap.pending &= !(value as u16),
            32 => c.trap.selector = Some(value as u16),
            33 | 34 => {
                let (bank, n, chunk) = selected(c).unwrap();
                let u = &mut c.suspended.as_mut().unwrap().user;
                match (reg, bank) {
                    (34, 0) if n != 0 => {
                        u.registers.scalar_poison[n] = value != 0;
                        let deps = u.provenance.get(Register::new(Bank::Scalar, n as u8));
                        u.forget_scalar(n as u8);
                        if !deps.is_empty() {
                            u.provenance
                                .registers
                                .insert(Register::new(Bank::Scalar, n as u8), deps);
                        }
                    }
                    (34, 1) => u.registers.vector_poison[n] = value != 0,
                    (33, 0) if n != 0 => {
                        u.registers.scalar[n] = value;
                        u.registers.scalar_poison[n] = false;
                        u.forget_scalar(n as u8);
                    }
                    (33, 1) => {
                        u.registers.vector[n][chunk] = value;
                        u.registers.vector_poison[n] = false;
                    }
                    (33, 2) if n != 0 => {
                        u.registers.predicate[n] = value != 0;
                        u.forget_predicate(n as u8);
                        u.provenance.clear(Register::new(Bank::Predicate, n as u8));
                    }
                    (33, 3) => match n {
                        0..=7 => {
                            u.registers.branch[n] = value;
                            u.preparations[n] = None;
                            u.provenance.clear(Register::new(Bank::Branch, n as u8));
                        }
                        8 => {
                            u.registers.lc = value;
                            u.provenance.clear(Register::new(Bank::Lc, 0));
                        }
                        9 => {
                            u.registers.ec = value;
                            u.provenance.clear(Register::new(Bank::Ec, 0));
                        }
                        _ => u.registers.rrb = value as u8,
                    },
                    _ => {}
                }
            }
            _ => unreachable!("validated trap CSR"),
        },
    }
    if let Some(saved) = &mut c.suspended {
        let u = &mut saved.user;
        u.provenance.retire(&u.memory, &u.asynchronous);
    }
}
