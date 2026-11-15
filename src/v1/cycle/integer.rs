use super::*;
use crate::v1::{Format, verify::model::Condition};

pub(super) fn supports(i: &Instruction) -> bool {
    matches!(
        i.opcode.spec().format,
        Format::Rrr
            | Format::Rr
            | Format::Rri
            | Format::Ri
            | Format::Bitfield
            | Format::Select
            | Format::Plogic
            | Format::Cmp
            | Format::Tbit
    )
}

pub(super) fn evaluate(
    i: &Instruction,
    issue: &Issue<'_>,
    out: &mut IssuePacket,
) -> IssueResult<()> {
    use Opcode::*;
    let latency = i.latency().unwrap();
    let c = issue.context;
    let value = match i.opcode {
        Pand | Por | Pnot => {
            let a = issue.predicate(i.ra)?;
            let bit = match i.opcode {
                Pand => a & issue.predicate(i.rb)?,
                Por => a | issue.predicate(i.rb)?,
                _ => !a,
            };
            let dst = c.mapped(Bank::Predicate, i.rd);
            if !dst.constant() {
                let mut facts =
                    provenance::predicate_facts(c, c.mapped(Bank::Predicate, i.ra).index as usize);
                if i.opcode != Pnot {
                    for comparison in provenance::predicate_facts(
                        c,
                        c.mapped(Bank::Predicate, i.rb).index as usize,
                    ) {
                        if !facts.contains(&comparison) {
                            facts.push(comparison);
                        }
                    }
                }
                let mut requirements = [Vec::new(), Vec::new()];
                facts.truncate(16);
                requirements[usize::from(bit)] = facts;
                out.requirements.insert(dst.index, requirements);
            }
            return out.narrow(issue, dst, u64::from(bit));
        }
        Sel => {
            let Descriptor::Predicate(p) = i.descriptor else {
                unreachable!()
            };
            issue.scalar(if issue.predicate(p)? { i.ra } else { i.rb })?
        }
        Mov => issue.scalar(i.ra)?,
        Movi => Word {
            bits: i.immediate().unwrap() as u64,
            poison: false,
        },
        Extr | Dep => {
            let Descriptor::BitField { start, width } = i.descriptor else {
                unreachable!()
            };
            let mask = u64::MAX >> (64 - width);
            if i.opcode == Extr {
                let a = issue.scalar(i.ra)?;
                Word {
                    bits: if a.poison {
                        0
                    } else {
                        (a.bits >> start) & mask
                    },
                    poison: a.poison,
                }
            } else {
                let old = issue.scalar(i.rd)?;
                let insert = issue.scalar(i.rb)?;
                let poison = old.poison || insert.poison;
                Word {
                    bits: if poison {
                        0
                    } else {
                        (old.bits & !(mask << start)) | ((insert.bits & mask) << start)
                    },
                    poison,
                }
            }
        }
        _ if matches!(i.descriptor, Descriptor::Compare(_)) => return compare(i, issue, out, true),
        _ => {
            let a = issue.scalar(i.ra)?;
            let b = if i.opcode.spec().format == Format::Rrr {
                issue.scalar(i.rb)?
            } else {
                Word {
                    bits: i.immediate().unwrap_or_default() as u64,
                    poison: false,
                }
            };
            let poison = a.poison || b.poison;
            Word {
                bits: if poison {
                    0
                } else {
                    alu(i.opcode, a.bits, b.bits)?
                },
                poison,
            }
        }
    };
    out.word(issue, i.rd, value, latency)
}

fn alu(op: Opcode, a: u64, b: u64) -> IssueResult<u64> {
    use Opcode::*;
    let as_signed = a as i64;
    let bs_signed = b as i64;
    Ok(match op {
        Add | Addi => a.wrapping_add(b),
        Sub => a.wrapping_sub(b),
        And => a & b,
        Andn => a & !b,
        Or => a | b,
        Xor => a ^ b,
        Shl | Shli => a.wrapping_shl(b as u32),
        Shr | Shri => a.wrapping_shr(b as u32),
        Sra | Srai => as_signed.wrapping_shr(b as u32) as u64,
        Rot | Roti => a.rotate_right(b as u32),
        Mul => a.wrapping_mul(b),
        Mulhu => ((u128::from(a) * u128::from(b)) >> 64) as u64,
        Mulhs => ((i128::from(as_signed) * i128::from(bs_signed)) >> 64) as u64,
        Min => as_signed.min(bs_signed) as u64,
        Max => as_signed.max(bs_signed) as u64,
        Minu => a.min(b),
        Maxu => a.max(b),
        Popc => a.count_ones().into(),
        Clz => a.leading_zeros().into(),
        Ctz => a.trailing_zeros().into(),
        Bswap => a.swap_bytes(),
        Hmix => {
            let product = u128::from(a ^ b) * 0x9e37_79b9_7f4a_7c15;
            (product as u64) ^ ((product >> 64) as u64)
        }
        Clmul | Clmulh => {
            let product = (0..64).fold(0, |p, n| {
                p ^ (u128::from((b >> n) & 1) * (u128::from(a) << n))
            });
            (product >> if op == Clmulh { 64 } else { 0 }) as u64
        }
        Pext | Pdep => {
            let mut dest = 0;
            let mut dense_index = 0;
            for n in 0..64 {
                if (b >> n) & 1 == 1 {
                    let (from, to) = if op == Pext {
                        (n, dense_index)
                    } else {
                        (dense_index, n)
                    };
                    dest |= ((a >> from) & 1) << to;
                    dense_index += 1;
                }
            }
            dest
        }
        Crc32c => crc(a as u32, b).into(),
        VarintLen | VarintD => {
            let value = u128::from(a) | (u128::from(b) << 64);
            let end = (0..10).find(|&i| value & (0x80 << (i * 8)) == 0);
            match end {
                Some(last) if last != 9 || (value >> 72) & 255 <= 1 => {
                    if op == VarintLen {
                        last + 1
                    } else {
                        (0..=last)
                            .rev()
                            .fold(0, |acc, i| (acc << 7) | ((value >> (8 * i)) & 127) as u64)
                    }
                }
                _ if op == VarintLen => 0,
                _ => return Err(Fault::new(Cause::Varint, "invalid unsigned LEB128").into()),
            }
        }
        VarintE | VarintElen => {
            if a >> 56 != 0 {
                if op == VarintElen {
                    return Ok(0);
                }
                return Err(Fault::new(
                    Cause::Varint,
                    "unsigned LEB128 needs more than eight bytes",
                )
                .into());
            }
            let mut rest = a;
            let mut result = 0;
            for n in 0..8 {
                let data = rest & 127;
                rest >>= 7;
                if rest == 0 {
                    return Ok(if op == VarintElen {
                        n + 1
                    } else {
                        result | (data << (8 * n))
                    });
                }
                result |= (data | 128) << (8 * n);
            }
            unreachable!("eight-byte input bound")
        }
        _ => return Err(IssueError::Unsupported(op.spec().name)),
    })
}

fn crc(mut crc: u32, input: u64) -> u32 {
    const fn nibble(mut value: u32) -> u32 {
        let mut i = 0;
        while i < 4 {
            value = (value >> 1) ^ (0x82f6_3b78 & 0u32.wrapping_sub(value & 1));
            i += 1;
        }
        value
    }
    const TABLE: [u32; 16] = {
        let mut table = [0; 16];
        let mut i = 0;
        while i < table.len() {
            table[i] = nibble(i as u32);
            i += 1;
        }
        table
    };
    for n in 0..16 {
        let selector = (crc ^ (input >> (n * 4)) as u32) as usize & 15;
        crc = (crc >> 4) ^ TABLE[selector];
    }
    crc
}

pub(super) struct Reduction {
    mode: u8,
    bits: u8,
    poisoned: bool,
    facts: [Vec<Condition>; 2],
}

pub(super) fn compare(
    i: &Instruction,
    issue: &Issue<'_>,
    out: &mut IssuePacket,
    active: bool,
) -> IssueResult<()> {
    use Opcode::*;
    let Descriptor::Compare(mode) = i.descriptor else {
        unreachable!()
    };
    let (value, poison) = if !active {
        (false, true)
    } else {
        let a = issue.scalar(i.ra)?;
        if i.opcode == Tbit {
            (a.bits & (1 << i.rb) != 0, a.poison)
        } else {
            let b = issue.scalar(i.rb)?;
            let signed_a = a.bits as i64;
            let signed_b = b.bits as i64;
            let condition = match i.opcode {
                CmpEq => a.bits == b.bits,
                CmpNe => a.bits != b.bits,
                CmpLt => signed_a < signed_b,
                CmpLe => signed_a <= signed_b,
                CmpGt => signed_a > signed_b,
                CmpGe => signed_a >= signed_b,
                CmpLtu => a.bits < b.bits,
                CmpLeu => a.bits <= b.bits,
                CmpGtu => a.bits > b.bits,
                CmpGeu => a.bits >= b.bits,
                _ => unreachable!("compare opcode"),
            };
            (condition, a.poison || b.poison)
        }
    };
    let bits = if poison {
        0
    } else if value {
        1
    } else {
        2
    };
    let c = issue.context;
    let comparison = |positive| Condition {
        opcode: i.opcode,
        left: c.mapped(Bank::Scalar, i.ra).index,
        right: c.mapped(Bank::Scalar, i.rb).index,
        positive,
        pc: issue.bundle.pc,
    };
    if mode < 2 {
        if active && i.opcode != Tbit {
            for n in 0..2 {
                out.comparisons.push((
                    c.mapped(Bank::Predicate, i.rd + n).index,
                    comparison(n == 0),
                ));
            }
        }
        return write_pair(issue, out, i.rd, bits);
    }
    for n in i.rd..=i.rd + 1 {
        let dest = issue.context.mapped(Bank::Predicate, n);
        if !dest.constant() {
            let deps = provenance::inputs(issue, i, dest, active);
            out.sources
                .entry(dest)
                .or_insert_with(|| provenance::deps(issue, Bank::Predicate, n))
                .extend(deps);
        }
    }
    let previous = u8::from(issue.predicate(i.rd)?) | (u8::from(issue.predicate(i.rd + 1)?) << 1);
    let reduction = out.reductions.entry(i.rd).or_insert(Reduction {
        mode,
        bits: previous,
        poisoned: false,
        facts: std::array::from_fn(|n| {
            provenance::predicate_facts(c, c.mapped(Bank::Predicate, i.rd + n as u8).index as usize)
        }),
    });
    if reduction.mode != mode {
        return Err(Fault::new(Cause::Resource, "mixed predicate reductions").into());
    }
    reduction.poisoned |= poison;
    if active && !poison && i.opcode != Tbit {
        for facts in &mut reduction.facts {
            let observed = comparison(value);
            if facts.len() < 16 && !facts.contains(&observed) {
                facts.push(observed);
            }
        }
    }
    reduction.bits = if mode == 2 {
        reduction.bits & bits
    } else {
        reduction.bits | bits
    };
    Ok(())
}

fn write_pair(issue: &Issue<'_>, out: &mut IssuePacket, rd: u8, bits: u8) -> IssueResult<()> {
    for n in 0..2 {
        let p = issue.context.mapped(Bank::Predicate, rd + n);
        out.narrow(issue, p, u64::from((bits >> n) & 1))?;
    }
    Ok(())
}

pub(super) fn finish_reductions(issue: &Issue<'_>, out: &mut IssuePacket) -> IssueResult<()> {
    for (p, reduction) in std::mem::take(&mut out.reductions) {
        let bits = if reduction.poisoned {
            0
        } else {
            reduction.bits
        };
        for (n, facts) in reduction.facts.into_iter().enumerate() {
            let dest = issue.context.mapped(Bank::Predicate, p + n as u8);
            if !dest.constant() {
                let mut facts_by_truth = [Vec::new(), Vec::new()];
                facts_by_truth[((bits >> n) & 1) as usize] = facts;
                out.requirements.insert(dest.index, facts_by_truth);
            }
        }
        write_pair(issue, out, p, bits)?;
    }
    Ok(())
}
