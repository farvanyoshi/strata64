use super::*;
use crate::v1::Descriptor;

pub(super) fn supports(i: &Instruction) -> bool {
    use Opcode::*;
    matches!(
        i.opcode,
        MovRs
            | MovSr
            | TagCancel
            | Eret
            | Br
            | BrCall
            | BrRet
            | BrReg
            | Bprep
            | NopN
            | Halt
            | Trap
            | ChkS
            | ChkA
            | Bget
            | Bset
            | LcGet
            | LcSet
            | BrCloop
            | BrCtop
            | LoopSet
    )
}

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>, out: &mut Changes) -> Issued<()> {
    use Opcode::*;
    let c = e.context;
    let now = e.machine.cycle;
    let at = now + 1;
    let write = |out: &mut Changes, bank, index, value| {
        out.narrow(c, Register::new(bank, index), value, at)
    };
    match i.opcode {
        Br => {
            out.next = target(i, e)?;
            out.duration = 3;
        }
        BrCall | BrRet => {
            if !c.quiet() || c.registers.rrb != 0 {
                return Err(Problem::new(
                    Cause::Resource,
                    "native transfer requires quiet state with RRB zero",
                ));
            }
            let pc = if i.opcode == BrCall {
                write(out, Bank::Branch, 0, e.bundle.end as u64)?;
                out.call = true;
                target(i, e)?
            } else {
                let address = c.control(Bank::Branch, 0)?;
                let pc = checked_target(address, e)?;
                let map = &e.machine.installed.permissions()[usize::from(e.id.core)].return_bitmap;
                if !map
                    .get(pc / 32)
                    .is_some_and(|word| word & (1 << (pc % 32)) != 0)
                {
                    return Err(Problem::at(
                        Cause::Fetch,
                        address,
                        "b0 is outside the verified return set",
                    ));
                }
                pc
            };
            out.next = pc;
            out.prepared_fetch = c
                .preparations
                .iter()
                .flatten()
                .find(|p| p.pc == pc && p.ready_cycle <= now)
                .map(fetch);
            out.duration = if out.prepared_fetch.is_some() { 1 } else { 3 };
        }
        BrReg => {
            let addr = c.control(Bank::Branch, i.rd)?;
            let pc = checked_target(addr, e)?;
            let prep = c.preparations[usize::from(i.rd)]
                .as_ref()
                .filter(|p| p.pc == pc)
                .ok_or_else(|| {
                    Problem::at(
                        Cause::Fetch,
                        addr,
                        "no current preparation token for register branch",
                    )
                })?;
            if !e.machine.installed.permissions()[usize::from(e.id.core)]
                .control
                .indirect
                .contains(&pc)
            {
                return Err(Problem::at(
                    Cause::Fetch,
                    addr,
                    "register branch is outside the verified indirect target set",
                ));
            }
            out.next = pc;
            if prep.ready_cycle <= now {
                out.prepared_fetch = Some(fetch(prep));
            } else {
                out.duration = 3;
            }
        }
        Bprep => {
            let pc = i
                .target(e.bundle.end)
                .ok()
                .filter(|pc| e.core.rom.contains_key(pc))
                .ok_or_else(|| {
                    Problem::new(
                        Cause::Fetch,
                        "preparation target is not a verified bundle start",
                    )
                })?;
            write(out, Bank::Branch, i.rd, pc as u64)?;
            out.prepare = Some(PreparationState {
                slot: i.rd,
                pc,
                generation: c.prep_generations[usize::from(i.rd)]
                    .checked_add(1)
                    .ok_or_else(|| {
                        Problem::new(Cause::Resource, "preparation generation exhausted")
                    })?,
                ready_cycle: now
                    + u128::from(e.machine.installed.approval().profile().preparation_cycles),
                words: e.core.rom[&pc].words.clone(),
            });
        }
        Bget => out.scalar(
            c,
            i.rd,
            Word {
                bits: c.control(Bank::Branch, i.ra)?,
                poison: false,
            },
            at,
        )?,
        Bset => write(out, Bank::Branch, i.rd, clean(c.word(i.ra)?)?)?,
        LcGet => out.scalar(
            c,
            i.rd,
            Word {
                bits: c.control(Bank::Lc, 0)?,
                poison: false,
            },
            at,
        )?,
        LcSet => {
            write(out, Bank::Lc, 0, clean(c.word(i.ra)?)?)?;
            out.enable_loop = true;
        }
        LoopSet => {
            require_quiet(c)?;
            let Descriptor::Loop { epilogue } = i.descriptor else {
                unreachable!()
            };
            write(out, Bank::Lc, 0, clean(c.word(i.ra)?)?)?;
            write(out, Bank::Ec, 0, epilogue.into())?;
            write(out, Bank::Rrb, 0, 0)?;
            for p in 8..16 {
                write(out, Bank::Predicate, p, u64::from(p == 8))?;
            }
            out.enable_loop = true;
        }
        BrCloop | BrCtop => {
            let lc = c.control(Bank::Lc, 0)?;
            let epilogue = if i.opcode == BrCtop {
                for p in 8..16 {
                    c.pred(p)?;
                }
                c.control(Bank::Ec, 0)?
            } else {
                0
            };
            out.enable_loop = true;
            if lc > 0 || epilogue > 1 {
                if lc > 0 {
                    write(out, Bank::Lc, 0, lc - 1)?;
                } else {
                    write(out, Bank::Ec, 0, epilogue - 1)?;
                }
                if i.opcode == BrCtop {
                    let rrb = c.control(Bank::Rrb, 0)?;
                    write(out, Bank::Rrb, 0, rrb.wrapping_sub(1) & 63)?;
                    write(
                        out,
                        Bank::Predicate,
                        c.physical(Bank::Predicate, 15).index,
                        u64::from(lc > 0),
                    )?;
                }
                out.next = target(i, e)?;
                out.interval = Some((out.next, e.bundle.end));
            }
        }
        NopN => out.duration = (i.immediate().unwrap() as u64).max(1),
        Halt => {
            require_quiet(c)?;
            out.halt = true;
        }
        Trap => return Err(Problem::new(Cause::Trap, "explicit trap")),
        TagCancel | Eret => out.trap = Some(trap::evaluate(i, e)?),
        ChkS | ChkA => {
            let reg = c.physical(Bank::Scalar, i.rd).index;
            let good = !c.word(i.rd)?.poison
                && (i.opcode == ChkS || c.memory.act.iter().any(|a| a.scalar == reg && a.valid));
            if good {
                let dest = Register::new(Bank::Scalar, reg);
                let matched = c.provenance.act.get(&reg).copied();
                let ids = c
                    .provenance
                    .get(dest)
                    .into_iter()
                    .filter(|id| {
                        !c.provenance.origins[id].alias
                            || (i.opcode == ChkA
                                && matched == Some(*id)
                                && !out.writes.iter().any(|w| w.destination == dest))
                    })
                    .collect();
                out.checks.push((ids, e.bundle.pc));
            } else {
                out.next = target(i, e)?;
                out.duration = 3;
            }
        }
        MovSr => {
            let value = special_read(i.ra, e)?;
            out.scalar(
                c,
                i.rd,
                Word {
                    bits: value,
                    poison: false,
                },
                at,
            )?;
        }
        MovRs => {
            require_quiet(c)?;
            let value = clean(c.word(i.ra)?)?;
            if i.rd >= 16 && !c.supervisor || i.rd == 1 && !c.supervisor {
                return Err(Problem::new(
                    Cause::Privilege,
                    "special write requires supervisor privilege",
                ));
            }
            if let Some(effect) = trap::write(e, i.rd, value)? {
                out.trap = Some(effect);
                return Ok(());
            }
            match i.rd {
                1 => {
                    if value > 7 {
                        return Err(Problem::new(Cause::Illegal, "MODE sets reserved bits"));
                    }
                    if e.machine.contexts.iter().any(|(id, c)| {
                        id.core == e.id.core && (!c.quiet() || c.suspended.is_some())
                    }) {
                        return Err(Problem::new(
                            Cause::Resource,
                            "MODE requires core-wide quiet state",
                        ));
                    }
                    out.mode = Some(value as u8);
                }
                2 => {
                    write(out, Bank::Lc, 0, value)?;
                    out.enable_loop = true;
                }
                3 => write(out, Bank::Ec, 0, value)?,
                4 if value < 64 => write(out, Bank::Rrb, 0, value)?,
                4 => return Err(Problem::new(Cause::Illegal, "RRB must be six bits")),
                8..=15 => write(out, Bank::Branch, i.rd - 8, value)?,
                23 if value <= 1 => {
                    if value == 0
                        && e.machine.installed.permissions()[usize::from(e.id.core)]
                            .code
                            .iter()
                            .any(|p| p.supervisor && (p.first_pc..p.end_pc).contains(&e.bundle.end))
                    {
                        return Err(Problem::at(
                            Cause::Privilege,
                            e.bundle.end as u64,
                            "privilege drop would enter supervisor code",
                        ));
                    }
                    out.supervisor = Some(value != 0);
                }
                23 => return Err(Problem::new(Cause::Illegal, "PRIV must be zero or one")),
                24..=27 if value > 0 => out.wait_budget = Some((usize::from(i.rd - 24), value)),
                24..=27 => {
                    return Err(Problem::new(Cause::Illegal, "wait budget must be positive"));
                }
                _ => {
                    return Err(Problem::new(
                        Cause::Privilege,
                        "special register is read-only",
                    ));
                }
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn special_read(reg: u8, e: &Issue<'_>) -> Issued<u64> {
    let c = e.context;
    if matches!(reg, 16..=22 | 24..=29 | 31..=42) && !c.supervisor {
        return Err(Problem::new(
            Cause::Privilege,
            "special read requires supervisor privilege",
        ));
    }
    if let Some(value) = trap::read(c, reg)? {
        return Ok(value);
    }
    Ok(match reg {
        0 => e.machine.cycle as u64,
        1 => u64::from(e.core.mode),
        2 => c.control(Bank::Lc, 0)?,
        3 => c.control(Bank::Ec, 0)?,
        4 => c.control(Bank::Rrb, 0)?,
        5 => c.issue,
        6 => u64::from(e.id.core),
        7 => u64::from(e.id.thread),
        8..=15 => c.control(Bank::Branch, reg - 8)?,
        23 => u64::from(c.supervisor),
        24..=27 => c.waits[usize::from(reg - 24)],
        30 => u64::from_le_bytes(
            e.machine.installed.identity().profile[..8]
                .try_into()
                .unwrap(),
        ),
        31 => e.machine.installed.identity().epoch as u64,
        40..=42 => e.core.fetch_counts[usize::from(reg - 40)],
        _ => unreachable!(),
    })
}

pub(super) fn clean(word: Word) -> Issued<u64> {
    if word.poison {
        Err(Problem::new(
            Cause::Poison,
            "operation requires an unpoisoned scalar",
        ))
    } else {
        Ok(word.bits)
    }
}

fn require_quiet(c: &Context) -> Issued<()> {
    if !c.quiet() {
        Err(Problem::new(
            Cause::Resource,
            "instruction requires a quiet context",
        ))
    } else {
        Ok(())
    }
}

fn target(i: &Instruction, e: &Issue<'_>) -> Issued<usize> {
    let pc = i
        .target(e.bundle.end)
        .map_err(|_| Problem::new(Cause::Fetch, "relative target out of range"))?;
    checked_target(pc as u64, e)
}

fn checked_target(value: u64, e: &Issue<'_>) -> Issued<usize> {
    let pc = usize::try_from(value)
        .ok()
        .filter(|pc| e.core.rom.contains_key(pc))
        .ok_or_else(|| Problem::at(Cause::Fetch, value, "target is not a verified bundle start"))?;
    if !e.context.supervisor
        && e.machine.installed.permissions()[usize::from(e.id.core)]
            .code
            .iter()
            .any(|p| p.supervisor && (p.first_pc..p.end_pc).contains(&pc))
    {
        return Err(Problem::at(
            Cause::Privilege,
            value,
            "user transfer to supervisor code",
        ));
    }
    Ok(pc)
}

fn fetch(prep: &PreparationState) -> Fetch {
    Fetch {
        pc: prep.pc,
        words: prep.words.clone(),
    }
}
