use super::*;

pub(super) fn clean(word: Word) -> IssueResult<u64> {
    if word.poison {
        Err(Fault::new(Cause::Poison, "operation requires unpoisoned operand").into())
    } else {
        Ok(word.bits)
    }
}

pub(super) fn privileged_target(permits: &CorePermissions, pc: usize) -> bool {
    permits
        .code
        .iter()
        .any(|range| range.supervisor && (range.first_pc..range.end_pc).contains(&pc))
}

pub(super) fn evaluate(
    i: &Instruction,
    e: &Issue<'_>,
    packet: &mut IssuePacket,
) -> IssueResult<()> {
    use Opcode::*;
    let c = e.context;
    let now = e.state.cycle;
    let reg = |bank, n| Register::new(bank, n);
    let direct = || {
        let pc = i
            .target(e.bundle.end)
            .map_err(|_| Fault::new(Cause::Fetch, "branch displacement outside code"))?;
        checked_target(e, pc as u64)
    };
    match i.opcode {
        Br => {
            packet.next = direct()?;
            packet.cost = 3;
        }
        Bprep => {
            if c.generations[i.rd as usize] == u128::MAX {
                return Err(Fault::new(Cause::Resource, "preparation generation exhausted").into());
            }
            let pc = i
                .target(e.bundle.end)
                .map_err(|_| Fault::new(Cause::Fetch, "preparation displacement outside code"))?;
            let fetched = e.executable(pc).ok_or_else(|| {
                Fault::at(
                    Cause::Fetch,
                    pc as u64,
                    "preparation target has no executable bundle",
                )
            })?;
            packet.narrow(e, reg(Bank::Branch, i.rd), pc as u64)?;
            packet.prepare = Some((i.rd, fetched));
        }
        BrReg => {
            let addr = e.counter(Bank::Branch, i.rd)?;
            let pc = checked_target(e, addr)?;
            let token = c.preparations[i.rd as usize]
                .as_ref()
                .filter(|t| t.pc == pc)
                .ok_or_else(|| {
                    Fault::at(Cause::Fetch, addr, "register branch has no matching token")
                })?;
            if !e.permits.control.indirect.contains(&pc) {
                return Err(Fault::at(
                    Cause::Fetch,
                    addr,
                    "register branch target is outside approved indirect set",
                )
                .into());
            }
            packet.next = pc;
            packet.prepared = prepared(token, now);
            packet.cost = if packet.prepared.is_some() { 1 } else { 3 };
        }
        BrCall | BrRet => {
            e.quiet()?;
            if c.regs.rrb != 0 {
                return Err(Fault::new(Cause::Resource, "native transfer needs RRB zero").into());
            }
            let pc = if i.opcode == BrCall {
                let pc = direct()?;
                packet.narrow(e, reg(Bank::Branch, 0), e.bundle.end as u64)?;
                packet.call = true;
                pc
            } else {
                let addr = e.counter(Bank::Branch, 0)?;
                let pc = checked_target(e, addr)?;
                let allowed = e
                    .permits
                    .return_bitmap
                    .get(pc / 32)
                    .is_some_and(|word| word & (1 << (pc % 32)) != 0);
                if !allowed {
                    return Err(Fault::at(
                        Cause::Fetch,
                        addr,
                        "return address is outside approved continuation set",
                    )
                    .into());
                }
                pc
            };
            packet.next = pc;
            packet.prepared = c
                .preparations
                .iter()
                .flatten()
                .filter(|t| t.pc == pc)
                .find_map(|t| prepared(t, now));
            packet.cost = if packet.prepared.is_some() { 1 } else { 3 };
        }
        Bget | LcGet => {
            let (bank, index) = if i.opcode == Bget {
                (Bank::Branch, i.ra)
            } else {
                (Bank::Lc, 0)
            };
            packet.word(
                e,
                i.rd,
                Word {
                    bits: e.counter(bank, index)?,
                    poison: false,
                },
                1,
            )?;
        }
        Bset => packet.narrow(e, reg(Bank::Branch, i.rd), clean(e.scalar(i.ra)?)?)?,
        LcSet | LoopSet => {
            packet.narrow(e, reg(Bank::Lc, 0), clean(e.scalar(i.ra)?)?)?;
            if i.opcode == LoopSet {
                e.quiet()?;
                let Descriptor::Loop { epilogue } = i.descriptor else {
                    unreachable!()
                };
                packet.narrow(e, reg(Bank::Ec, 0), u64::from(epilogue))?;
                packet.narrow(e, reg(Bank::Rrb, 0), 0)?;
                for p in 8..16 {
                    packet.narrow(e, reg(Bank::Predicate, p), u64::from(p == 8))?;
                }
            }
            packet.count_loop = true;
        }
        BrCloop | BrCtop => {
            let lc = e.counter(Bank::Lc, 0)?;
            let ec = if i.opcode == BrCtop {
                for p in 8..16 {
                    let dest = c.mapped(Bank::Predicate, p);
                    e.ready(dest)?;
                    if packet.writes.iter().any(|w| w.destination == dest) {
                        return Err(Fault::new(
                            Cause::Resource,
                            "rotating branch overlaps stage predicate writer",
                        )
                        .into());
                    }
                }
                e.counter(Bank::Ec, 0)?
            } else {
                0
            };
            packet.count_loop = true;
            if lc > 0 || ec > 1 {
                let (counter, value) = if lc > 0 {
                    (Bank::Lc, lc - 1)
                } else {
                    (Bank::Ec, ec - 1)
                };
                packet.narrow(e, reg(counter, 0), value)?;
                if i.opcode == BrCtop {
                    let next_rrb = e.counter(Bank::Rrb, 0)?.wrapping_sub(1) & 63;
                    packet.narrow(e, reg(Bank::Rrb, 0), next_rrb)?;
                    packet.narrow(e, c.mapped(Bank::Predicate, 15), u64::from(lc > 0))?;
                }
                packet.next = direct()?;
                packet.loop_interval = Some(packet.next..e.bundle.end);
            }
        }
        ChkA | ChkS => {
            let value = e.scalar(i.rd)?;
            let physical = c.mapped(Bank::Scalar, i.rd).index;
            if value.poison
                || i.opcode == ChkA && !c.memory.act.iter().any(|a| a.scalar == physical && a.valid)
            {
                packet.next = direct()?;
                packet.cost = 3;
            } else {
                let ledger = &c.memory.ledger;
                let matching = ledger.act.get(&physical);
                let register = Register::new(Bank::Scalar, physical);
                for id in ledger.dependencies(register) {
                    if !ledger.loads[&id].alias || i.opcode == ChkA && matching == Some(&id) {
                        packet.checks.push((id, e.bundle.pc));
                    }
                }
            }
        }
        NopN => packet.cost = i.immediate().unwrap().max(1) as u64,
        Halt => {
            e.quiet()?;
            packet.halt = true;
        }
        Trap => return Err(Fault::new(Cause::Trap, "explicit trap").into()),
        Eret => {
            e.quiet()?;
            if c.saved.as_ref().is_none_or(|saved| saved.handler.is_none()) {
                return Err(Fault::new(Cause::Privilege, "eret requires a drained handler").into());
            }
            packet.returning = true;
        }
        TagCancel => {
            e.quiet()?;
            let saved = c
                .saved
                .as_ref()
                .filter(|s| s.handler.is_some())
                .ok_or_else(|| Fault::new(Cause::Privilege, "tag discard requires a handler"))?;
            let dma = i.ra != 0;
            let slot = i.rd + if dma { 16 } else { 0 };
            let approved = e
                .state
                .installed
                .approval()
                .evidence()
                .resume_contracts
                .recovery_policy()
                .discards()
                .iter()
                .any(|site| {
                    site.context() == e.id
                        && Some(site.handler_pc()) == saved.handler
                        && site.pc() == e.bundle.pc
                        && site.tag() == i.rd
                        && site.is_dma() == dma
                });
            if !approved
                || !saved
                    .user
                    .port
                    .requests
                    .get(&slot)
                    .is_some_and(|r| r.state.outcome.is_some())
            {
                return Err(
                    Fault::new(Cause::Resource, "discard needs checked terminal tag").into(),
                );
            }
            packet.discard = Some(slot);
        }
        MovSr => {
            let n = i.ra;
            if !c.supervisor && matches!(n, 16..=22 | 24..=29 | 31..=42) {
                return Err(
                    Fault::new(Cause::Privilege, "special read requires supervisor").into(),
                );
            }
            let bits = match n {
                2 => e.counter(Bank::Lc, 0)?,
                3 => e.counter(Bank::Ec, 0)?,
                4 => e.counter(Bank::Rrb, 0)?,
                8..=15 => e.counter(Bank::Branch, n - 8)?,
                32..=34 => trap::read_window(c, n)?,
                _ => csr(n, e.state, e.id, c, e.core).unwrap(),
            };
            packet.word(
                e,
                i.rd,
                Word {
                    bits,
                    poison: false,
                },
                1,
            )?;
        }
        MovRs => write_special(i, e, packet)?,
        _ => return Err(IssueError::Unsupported(i.opcode.spec().name)),
    }
    Ok(())
}

fn checked_target(e: &Issue<'_>, addr: u64) -> IssueResult<usize> {
    let pc = usize::try_from(addr)
        .ok()
        .filter(|pc| e.permits.bundle_starts.contains(pc))
        .ok_or_else(|| {
            Fault::at(
                Cause::Fetch,
                addr,
                "transfer target is not an executable bundle start",
            )
        })?;
    if !e.context.supervisor && privileged_target(e.permits, pc) {
        return Err(Fault::at(Cause::Privilege, addr, "transfer to supervisor code").into());
    }
    Ok(pc)
}

fn prepared(token: &Token, now: u128) -> Option<Fetched> {
    if token.ready > now {
        return None;
    }
    Some(Fetched {
        pc: token.pc,
        words: token.data.clone()?,
    })
}

fn write_special(i: &Instruction, e: &Issue<'_>, packet: &mut IssuePacket) -> IssueResult<()> {
    let c = e.context;
    e.quiet()?;
    let value = clean(e.scalar(i.ra)?)?;
    if (i.rd == 1 || i.rd >= 16) && !c.supervisor {
        return Err(Fault::new(Cause::Privilege, "special write requires supervisor").into());
    }
    let (bank, n) = match i.rd {
        2 => {
            packet.count_loop = true;
            (Bank::Lc, 0)
        }
        3 => (Bank::Ec, 0),
        4 if value < 64 => (Bank::Rrb, 0),
        8..=15 => (Bank::Branch, i.rd - 8),
        1 | 16 | 23..=29 => {
            match i.rd {
                1 if value > 7 => {
                    return Err(Fault::new(Cause::Illegal, "reserved MODE bits").into());
                }
                1 if e.state.contexts.iter().any(|(&id, c)| {
                    id.core == e.id.core
                        && (c.saved.is_some()
                            || !c.port.requests.is_empty()
                            || e.core.drain(id, e.state.cycle) != e.state.cycle
                            || !c.memory.quiet())
                }) =>
                {
                    return Err(Fault::new(Cause::Resource, "MODE needs quiet core").into());
                }
                16 if value != 0
                    && !e
                        .state
                        .installed
                        .image(e.id.core)
                        .unwrap()
                        .handlers()
                        .iter()
                        .any(|h| h.pc as u64 == value) =>
                {
                    return Err(Fault::at(
                        Cause::Fetch,
                        value,
                        "TVEC target is not an approved handler",
                    )
                    .into());
                }
                23 if value > 1 => {
                    return Err(Fault::new(Cause::Illegal, "reserved PRIV bits").into());
                }
                23 if value == 0 && privileged_target(e.permits, e.bundle.end) => {
                    return Err(Fault::at(
                        Cause::Privilege,
                        e.bundle.end as u64,
                        "privilege drop would enter supervisor code",
                    )
                    .into());
                }
                24..=27 if value == 0 => {
                    return Err(Fault::new(Cause::Illegal, "wait budget must be positive").into());
                }
                28..=29 if value > 0xffff => {
                    return Err(Fault::new(Cause::Illegal, "invalid IRQ bit mask").into());
                }
                _ => {}
            }
            packet.special = Some((i.rd, value));
            return Ok(());
        }
        4 => return Err(Fault::new(Cause::Illegal, "RRB is six bits").into()),
        17 | 22 | 32..=34 => {
            trap::validate_write(e, i.rd, value)?;
            packet.special = Some((i.rd, value));
            return Ok(());
        }
        _ => return Err(Fault::new(Cause::Privilege, "special register is read only").into()),
    };
    packet.narrow(e, Register::new(bank, n), value)
}

pub(super) fn csr(n: u8, m: &Machine, id: ContextId, c: &Context, core: &Core) -> Option<u64> {
    let fault = c.trap.last.as_ref();
    let saved_wait = c
        .saved
        .as_ref()
        .and_then(|saved| saved.user.port.wait.as_ref());
    let error = fault.and_then(|f| f.external);
    Some(match n {
        0 => m.cycle as u64,
        1 => core.mode.into(),
        2 => c.regs.lc,
        3 => c.regs.ec,
        4 => c.regs.rrb.into(),
        5 => c.issues,
        6 => id.core.into(),
        7 => id.thread.into(),
        8..=15 => c.regs.branch[(n - 8) as usize],
        16 => c.tvec as u64,
        17 => c.trap.epc as u64,
        18 => fault.map_or(0, |f| f.cause as u64),
        19 => fault.and_then(|f| f.bad_address).unwrap_or(0),
        20 => fault.map_or(0, |f| f.detected_cycle as u64),
        21 => fault.map_or(0, |f| f.ready_cycle as u64),
        22 => u64::from(c.trap.retry) | (u64::from(c.trap.skip) << 1),
        23 => u64::from(c.supervisor),
        24..=27 => c.waits[(n - 24) as usize],
        28 => c.irq_mask.into(),
        29 => c.irq_pending.into(),
        30 => u64::from_le_bytes(m.installed.identity().profile[..8].try_into().unwrap()),
        31 => m.installed.identity().epoch as u64,
        32..=34 => return trap::read_window(c, n).ok(),
        35 => saved_wait.map_or(0, |w| {
            1 | u64::from(w.expired) << 1 | (w.state.kind as u64) << 2
        }),
        36 => saved_wait.map_or(0, |w| w.state.start as u64),
        37 => saved_wait.and_then(|w| w.state.deadline).unwrap_or(0) as u64,
        38 => error.map_or(0, |p| {
            1 | (u64::from(p.tag.bank == crate::v1::diagnostic::TagKind::Dma) << 1)
                | (u64::from(p.tag.index) << 2)
                | ((p.tag.generation as u64) << 6)
        }),
        39 => error.map_or(0, |p| p.completed),
        40..=42 => core.fetch_counts[(n - 40) as usize],
        _ => return None,
    })
}
