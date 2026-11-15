//! Trap entry switches the issue bank. Scheduled results retain their
//! original bank and may drain independently of the trap's fetch.
use super::*;

#[derive(Clone)]
pub(super) struct Interrupted {
    pub user: Context,
    pub fault: FaultRecord,
    pub delay: u64,
    pub handler: Option<usize>,
    pub discarded: Vec<(usize, fabric::Request)>,
    pub anchor: Option<Result<Arc<crate::v1::verify::resume::ResumeAnchor>>>,
}

#[derive(Clone, Default)]
pub(super) struct Control {
    pub last: Option<FaultRecord>,
    pub epc: usize,
    pub retry: bool,
    pub skip: bool,
    pub selector: Option<u16>,
}

pub(super) fn raise(
    m: &mut Machine,
    id: ContextId,
    f: Fault,
    external: Option<ExternalProgress>,
    trace: &mut Vec<TraceRecord>,
) {
    let current = &m.contexts[&id];
    let cause = if current.saved.is_some() {
        Cause::DoubleFault
    } else {
        f.cause
    };
    let record = FaultRecord {
        context: id,
        pc: current.pc,
        cause,
        bad_address: f.address,
        detected_cycle: m.cycle,
        ready_cycle: m.cores[id.core as usize].drain(id, m.cycle),
        retryable: !matches!(
            cause,
            Cause::Deadline | Cause::External | Cause::DoubleFault
        ),
        external,
        message: f.detail.into(),
    };
    m.release(id);
    trace.push(m.trace(id, TraceKind::Fault(record.clone())));
    if cause == Cause::DoubleFault {
        let c = m.contexts.get_mut(&id).unwrap();
        c.trap.last = Some(record.clone());
        c.fault = Some(record);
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
    let core = &mut m.cores[id.core as usize];
    let profile = m.installed.approval().profile();
    let original = m.contexts.get_mut(&id).unwrap();
    let handler = (original.tvec != 0).then_some(original.tvec);
    let pc = handler.unwrap_or(record.pc);
    let at = record.ready_cycle + u128::from(profile.trap_fetch);
    let mut active = Context::new(pc, at, 0, original.waits);
    active.issues = original.issues;
    active.entry = original.entry;
    active.regs.scalar[4] = trap_range.base;
    active.regs.scalar[7] = trap_range.base + trap_range.bytes;
    active.tvec = original.tvec;
    active.irq_mask = original.irq_mask;
    active.irq_pending = original.irq_pending;
    active.irq_levels = original.irq_levels;
    active.trap = Control {
        last: Some(record.clone()),
        epc: record.pc,
        retry: record.retryable,
        skip: false,
        selector: original.trap.selector,
    };
    let permits = &m.installed.permissions()[id.core as usize];
    if handler.is_some() {
        active.fetch.bundle = core.code.bundle(pc, permits, profile.max_syllables);
        core.count_fetch(0);
    } else {
        active.fault = Some(record.clone());
    }
    let user = std::mem::replace(original, active);
    let delay = user.fetch.ready.saturating_sub(m.cycle) as u64;
    original.saved = Some(Box::new(Interrupted {
        user,
        fault: record,
        delay,
        handler,
        discarded: vec![],
        anchor: None,
    }));
}

pub(super) fn admitted(m: &Machine, id: ContextId, c: &Context) -> bool {
    c.saved.as_ref().is_none_or(|saved| {
        m.installed
            .approval()
            .evidence()
            .handler_policy
            .handlers()
            .iter()
            .any(|entry| {
                entry.core().is_none_or(|core| core == id.core)
                    && Some(entry.handler_pc()) == saved.handler
                    && entry
                        .sites()
                        .iter()
                        .any(|site| site.context() == id && site.pc() == c.pc)
            })
    })
}

fn selection(bits: u64) -> Option<(usize, usize, usize)> {
    let n = (bits & 63) as usize;
    let bank = ((bits >> 6) & 3) as usize;
    let chunk = ((bits >> 8) & 3) as usize;
    (bits < 1024 && n < [64, 32, 16, 11][bank] && (bank == 1 || chunk == 0))
        .then_some((bank, n, chunk))
}

pub(super) fn read_window(c: &Context, reg: u8) -> IssueResult<u64> {
    let saved = c
        .saved
        .as_ref()
        .ok_or_else(|| Fault::new(Cause::Privilege, "saved state window requires a handler"))?;
    if reg == 32 {
        return Ok(c.trap.selector.unwrap_or(0).into());
    }
    let (bank, n, chunk) = c
        .trap
        .selector
        .and_then(|v| selection(v.into()))
        .ok_or_else(|| Fault::new(Cause::Illegal, "select saved-bank operand first"))?;
    let regs = &saved.user.regs;
    if reg == 34 {
        return Ok(match bank {
            0 => u64::from(regs.scalar_poison[n]),
            1 => u64::from(regs.vector_poison[n]),
            _ => return Err(Fault::new(Cause::Illegal, "selected bank has no poison bit").into()),
        });
    }
    Ok(match (bank, n) {
        (0, _) => regs.scalar[n],
        (1, _) => regs.vector[n][chunk],
        (2, _) => u64::from(regs.predicate[n]),
        (3, 0..=7) => regs.branch[n],
        (3, 8) => regs.lc,
        (3, 9) => regs.ec,
        (3, 10) => regs.rrb.into(),
        _ => unreachable!("validated selector"),
    })
}

pub(super) fn validate_write(e: &Issue<'_>, reg: u8, value: u64) -> IssueResult<()> {
    let c = e.context;
    let saved = c
        .saved
        .as_ref()
        .ok_or_else(|| Fault::new(Cause::Privilege, "saved-state write requires a handler"))?;
    let invalid = || Fault::new(Cause::Illegal, "invalid saved-state register value");
    match reg {
        17 => {
            let target = usize::try_from(value)
                .ok()
                .filter(|n| e.permits.bundle_starts.contains(n))
                .ok_or_else(|| Fault::at(Cause::Fetch, value, "invalid restart PC"))?;
            if !saved.user.supervisor && control::privileged_target(e.permits, target) {
                return Err(
                    Fault::at(Cause::Privilege, value, "restart PC is supervisor-only").into(),
                );
            }
        }
        22 if value > 3 || (value & 1 != 0 && !saved.fault.retryable) => {
            return Err(invalid().into());
        }
        22 => {}
        32 if selection(value).is_none() => return Err(invalid().into()),
        32 => {}
        33 | 34 => {
            let (bank, index, _) = c
                .trap
                .selector
                .and_then(|n| selection(n.into()))
                .ok_or_else(invalid)?;
            if reg == 34 && (bank > 1 || value > 1)
                || reg == 33 && (bank == 2 && value > 1 || bank == 3 && index == 10 && value >= 64)
            {
                return Err(invalid().into());
            }
        }
        _ => unreachable!("handler window"),
    }
    Ok(())
}

pub(super) fn write(c: &mut Context, reg: u8, value: u64) {
    let user = &mut c.saved.as_mut().unwrap().user;
    match reg {
        17 => c.trap.epc = value as usize,
        22 => {
            c.trap.retry = value & 1 != 0;
            c.trap.skip = value & 2 != 0;
        }
        32 => c.trap.selector = Some(value as u16),
        33 | 34 => {
            let (bank, n, chunk) = selection(c.trap.selector.unwrap().into()).unwrap();
            match (reg, bank, n) {
                (33, 0, 1..=63) => {
                    user.forget_scalar(n as u8);
                    user.memory
                        .ledger
                        .assign(Register::new(Bank::Scalar, n as u8), Default::default());
                    user.regs.scalar[n] = value;
                    user.regs.scalar_poison[n] = false;
                    user.memory.forget_act(n as u8);
                }
                (34, 0, 1..=63) => {
                    user.forget_scalar(n as u8);
                    user.regs.scalar_poison[n] = value != 0;
                    user.memory.forget_act(n as u8);
                }
                (33, 1, _) => {
                    user.regs.vector[n][chunk] = value;
                    user.regs.vector_poison[n] = false;
                }
                (34, 1, _) => user.regs.vector_poison[n] = value != 0,
                (33, 2, 1..=15) => {
                    user.forget_predicate(n as u8);
                    user.memory
                        .ledger
                        .assign(Register::new(Bank::Predicate, n as u8), Default::default());
                    user.regs.predicate[n] = value != 0;
                }
                (33, 3, 0..=7) => {
                    user.regs.branch[n] = value;
                    user.preparations[n] = None;
                    user.memory
                        .ledger
                        .assign(Register::new(Bank::Branch, n as u8), Default::default());
                }
                (33, 3, 8) => {
                    user.memory
                        .ledger
                        .assign(Register::new(Bank::Lc, 0), Default::default());
                    user.regs.lc = value;
                }
                (33, 3, 9) => {
                    user.memory
                        .ledger
                        .assign(Register::new(Bank::Ec, 0), Default::default());
                    user.regs.ec = value;
                }
                (33, 3, 10) => user.regs.rrb = value as u8,
                _ => {}
            }
        }
        _ => unreachable!("checked saved-state write"),
    }
    user.retire_origins();
}
