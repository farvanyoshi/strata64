//! Deliberately small concrete oracle. It uses the closed decoder, but neither
//! inferred facts, operand-effects tables nor verifier transfer functions.
use strata64::v1::{Descriptor, Opcode, decode};
#[derive(Clone, Debug)]
struct Dma {
    destination: usize,
    bytes: usize,
    complete: u64,
}
#[derive(Clone, Debug)]
pub struct Outcome {
    pub registers: [u64; 64],
    pub cycles: u64,
    pub issues: usize,
}
pub fn run(words: &[u32], external: u64) -> Result<Outcome, String> {
    let bundles = decode(words).map_err(|e| format!("decode: {e}"))?;
    let mut r = [0u64; 64];
    let mut ready = [0u64; 64];
    let mut pending = vec![];
    let mut memory = [0u8; 128];
    for (n, v) in memory.iter_mut().enumerate() {
        *v = (n as u8).wrapping_mul(17).wrapping_add(3);
    }
    let mut stores: Vec<(u64, usize, u64)> = vec![];
    let mut tags: [Option<Dma>; 8] = std::array::from_fn(|_| None);
    let mut cycle = 0u64;
    let mut issues = 0;
    for b in bundles {
        for &(at, dst, value) in &pending {
            if at <= cycle && dst != 0 {
                r[dst] = value;
            }
        }
        pending.retain(|(at, _, _)| *at > cycle);
        for &(at, address, value) in &stores {
            if at <= cycle {
                memory[address..address + 8].copy_from_slice(&value.to_le_bytes());
            }
        }
        stores.retain(|(at, _, _)| *at > cycle);
        let snapshot = r;
        let mut writes = vec![];
        let mut occupied = std::collections::BTreeSet::new();
        let mut duration = 1;
        let read = |index: u8| -> Result<u64, String> {
            if index != 0 && ready[index as usize] > cycle {
                Err(format!(
                    "PC {} cycle {cycle}: early r{index}, ready {}",
                    b.pc, ready[index as usize]
                ))
            } else {
                Ok(snapshot[index as usize])
            }
        };
        for i in &b.instructions {
            if i.guard != 0 {
                return Err("oracle only covers unguarded reduced programs".into());
            }
            use Opcode::*;
            let result = match i.opcode {
                Movi => Some((i.rd, i.immediate().unwrap() as u64, 1)),
                Mov => Some((i.rd, read(i.ra)?, 1)),
                Add => Some((i.rd, read(i.ra)?.wrapping_add(read(i.rb)?), 1)),
                Sub => Some((i.rd, read(i.ra)?.wrapping_sub(read(i.rb)?), 1)),
                And => Some((i.rd, read(i.ra)? & read(i.rb)?, 1)),
                Or => Some((i.rd, read(i.ra)? | read(i.rb)?, 1)),
                Xor => Some((i.rd, read(i.ra)? ^ read(i.rb)?, 1)),
                Addi => Some((
                    i.rd,
                    read(i.ra)?.wrapping_add_signed(i.immediate().unwrap()),
                    1,
                )),
                Mul => Some((i.rd, read(i.ra)?.wrapping_mul(read(i.rb)?), 3)),
                Mulhu => Some((
                    i.rd,
                    ((read(i.ra)? as u128 * read(i.rb)? as u128) >> 64) as u64,
                    4,
                )),
                LdLsd | StLsd => {
                    let base = read(i.ra)?;
                    let Descriptor::Memory(m) = i.descriptor else {
                        unreachable!()
                    };
                    let addr = base as i128 + m.offset as i128;
                    if addr < 0 || addr + 8 > memory.len() as i128 || addr % 8 != 0 {
                        return Ok(Outcome {
                            registers: r,
                            cycles: cycle,
                            issues,
                        });
                    }
                    let address = addr as usize;
                    let write = i.opcode == StLsd;
                    for tag in tags.iter().flatten() {
                        if address < tag.destination + tag.bytes && tag.destination < address + 8 {
                            return Err(format!(
                                "PC {}: access through live inbound DMA lease",
                                b.pc
                            ));
                        }
                    }
                    if let Some(n) = m.post {
                        writes.push((i.ra, base.wrapping_add_signed(n), 1));
                    }
                    if write {
                        stores.push((cycle + 1, address, read(i.rd)?));
                        None
                    } else {
                        Some((
                            i.rd,
                            u64::from_le_bytes(memory[address..address + 8].try_into().unwrap()),
                            3,
                        ))
                    }
                }
                DmaGet => {
                    let destination = read(i.rd)? as usize;
                    let bytes = read(i.rb)? as usize;
                    let _ = read(i.ra)?;
                    let Descriptor::Dma { tag, .. } = i.descriptor else {
                        unreachable!()
                    };
                    if tags[tag as usize].is_some() {
                        return Err(format!("PC {}: tag reuse", b.pc));
                    }
                    if bytes != 0
                        && destination
                            .checked_add(bytes)
                            .is_none_or(|end| end > memory.len())
                    {
                        return Ok(Outcome {
                            registers: r,
                            cycles: cycle,
                            issues,
                        });
                    }
                    for old in tags.iter().flatten() {
                        if bytes != 0
                            && old.bytes != 0
                            && destination < old.destination + old.bytes
                            && old.destination < destination + bytes
                        {
                            return Err(format!("PC {}: overlapping DMA leases", b.pc));
                        }
                    }
                    tags[tag as usize] = Some(Dma {
                        destination,
                        bytes,
                        complete: cycle + external.max(1),
                    });
                    None
                }
                DmaWait => {
                    let tag = tags[i.rd as usize]
                        .take()
                        .ok_or_else(|| format!("PC {}: free tag wait", b.pc))?;
                    duration = tag
                        .complete
                        .saturating_sub(cycle)
                        .saturating_add((tag.bytes as u64).div_ceil(32))
                        .max(1);
                    if tag.bytes != 0 {
                        memory[tag.destination..tag.destination + tag.bytes].fill(0x55);
                    }
                    None
                }
                Fence => {
                    duration = tags
                        .iter()
                        .flatten()
                        .map(|t| t.complete.saturating_sub(cycle))
                        .max()
                        .unwrap_or(0)
                        .max(1);
                    None
                }
                NopN => {
                    duration = i.immediate().unwrap().max(1) as u64;
                    None
                }
                Halt => {
                    if ready.iter().any(|n| *n > cycle) || tags.iter().any(Option::is_some) {
                        return Err(format!("PC {}: nonquiet halt", b.pc));
                    }
                    return Ok(Outcome {
                        registers: r,
                        cycles: cycle + 1,
                        issues: issues + 1,
                    });
                }
                _ => return Err(format!("reduced oracle does not cover {:?}", i.opcode)),
            };
            if let Some(result) = result {
                writes.push(result);
            }
        }
        for (dst, value, latency) in writes {
            if dst == 0 {
                continue;
            }
            let index = dst as usize;
            if ready[index] > cycle || !occupied.insert(index) {
                return Err(format!("PC {}: overlapping r{dst} writes", b.pc));
            }
            let at = cycle + latency;
            ready[index] = at;
            pending.push((at, index, value));
        }
        for at in cycle + 1..=cycle + duration.min(17) {
            if pending.iter().filter(|(due, _, _)| *due == at).count() > 9 {
                return Err(format!("PC {}: scalar writeback overflow", b.pc));
            }
        }
        cycle += duration;
        issues += 1;
    }
    Err("reduced program has no halt".into())
}
