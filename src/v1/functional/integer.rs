use super::*;
use crate::v1::{Descriptor, Format};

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

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>, out: &mut Changes) -> Issued<()> {
    use Opcode::*;
    let c = e.context;
    let at = e.visible(i);
    let word = match i.opcode.spec().format {
        Format::Cmp | Format::Tbit => return compare(i, e, true, out),
        Format::Plogic => {
            let a = c.pred(i.ra)?;
            let p = match i.opcode {
                Pand => a & c.pred(i.rb)?,
                Por => a | c.pred(i.rb)?,
                Pnot => !a,
                _ => unreachable!(),
            };
            return out.narrow(c, c.physical(Bank::Predicate, i.rd), u64::from(p), at);
        }
        Format::Select => {
            let Descriptor::Predicate(select) = i.descriptor else {
                unreachable!()
            };
            c.word(if c.pred(select)? { i.ra } else { i.rb })?
        }
        Format::Ri => Word {
            bits: i.immediate().unwrap() as u64,
            poison: false,
        },
        Format::Bitfield => {
            let Descriptor::BitField { start, width } = i.descriptor else {
                unreachable!()
            };
            let mask = u64::MAX >> (64 - width);
            let a = c.word(if i.opcode == Dep { i.rd } else { i.ra })?;
            let b = if i.opcode == Dep {
                c.word(i.rb)?
            } else {
                Word::default()
            };
            result(a.poison || b.poison, || {
                if i.opcode == Dep {
                    (a.bits & !(mask << start)) | ((b.bits & mask) << start)
                } else {
                    (a.bits >> start) & mask
                }
            })
        }
        Format::Rr if i.opcode == Mov => c.word(i.ra)?,
        Format::Rr | Format::Rri | Format::Rrr => {
            let a = c.word(i.ra)?;
            let b = if i.opcode.spec().format == Format::Rrr {
                c.word(i.rb)?
            } else {
                Word {
                    bits: i.immediate().unwrap_or(0) as u64,
                    poison: false,
                }
            };
            if a.poison || b.poison {
                Word {
                    bits: 0,
                    poison: true,
                }
            } else {
                Word {
                    bits: arithmetic(i.opcode, a.bits, b.bits)?,
                    poison: false,
                }
            }
        }
        _ => unreachable!(),
    };
    out.scalar(c, i.rd, word, at)
}

pub(super) fn result(poison: bool, value: impl FnOnce() -> u64) -> Word {
    Word {
        bits: if poison { 0 } else { value() },
        poison,
    }
}

fn arithmetic(op: Opcode, a: u64, b: u64) -> Issued<u64> {
    use Opcode::*;
    let shift = (b & 63) as u32;
    Ok(match op {
        Add | Addi => a.wrapping_add(b),
        Sub => a.wrapping_sub(b),
        And => a & b,
        Andn => a & !b,
        Or => a | b,
        Xor => a ^ b,
        Shl | Shli => a << shift,
        Shr | Shri => a >> shift,
        Sra | Srai => ((a as i64) >> shift) as u64,
        Rot | Roti => a.rotate_right(shift),
        Mul => a.wrapping_mul(b),
        Mulhu => ((u128::from(a) * u128::from(b)) >> 64) as u64,
        Mulhs => ((i128::from(a as i64) * i128::from(b as i64)) >> 64) as u64,
        Min => (a as i64).min(b as i64) as u64,
        Max => (a as i64).max(b as i64) as u64,
        Minu => a.min(b),
        Maxu => a.max(b),
        Popc => u64::from(a.count_ones()),
        Clz => u64::from(a.leading_zeros()),
        Ctz => u64::from(a.trailing_zeros()),
        Bswap => a.swap_bytes(),
        Hmix => {
            let t = u128::from(a ^ b) * 0x9e3779b97f4a7c15;
            t as u64 ^ (t >> 64) as u64
        }
        Crc32c => {
            let mut crc = a as u32;
            for byte in b.to_le_bytes() {
                crc ^= u32::from(byte);
                for _ in 0..8 {
                    crc = (crc >> 1) ^ if crc & 1 != 0 { 0x82f63b78 } else { 0 };
                }
            }
            u64::from(crc)
        }
        Clmul | Clmulh => {
            let mut product = 0u128;
            let mut bits = b;
            while bits != 0 {
                product ^= u128::from(a) << bits.trailing_zeros();
                bits &= bits - 1;
            }
            if op == Clmul {
                product as u64
            } else {
                (product >> 64) as u64
            }
        }
        Pext | Pdep => {
            let mut mask = b;
            let mut out = 0;
            for j in 0..b.count_ones() {
                let i = mask.trailing_zeros();
                let (src, dst) = if op == Pext { (i, j) } else { (j, i) };
                out |= ((a >> src) & 1) << dst;
                mask &= mask - 1;
            }
            out
        }
        VarintD | VarintLen => match decode_varint(a, b) {
            Some((value, length)) => {
                if op == VarintD {
                    value
                } else {
                    length
                }
            }
            None if op == VarintLen => 0,
            None => return Err(Problem::new(Cause::Varint, "invalid unsigned LEB128")),
        },
        VarintE | VarintElen if a >= 1 << 56 => {
            if op == VarintElen {
                0
            } else {
                return Err(Problem::new(
                    Cause::Varint,
                    "unsigned LEB128 exceeds eight output bytes",
                ));
            }
        }
        VarintE | VarintElen => {
            let length = u64::from((64 - a.leading_zeros()).div_ceil(7).max(1));
            if op == VarintElen {
                length
            } else {
                (0..length).fold(0, |word, n| {
                    let more = if n + 1 < length { 128 } else { 0 };
                    word | ((((a >> (7 * n)) & 127) | more) << (8 * n))
                })
            }
        }
        _ => unreachable!("unsupported integer operation {op:?}"),
    })
}

fn decode_varint(a: u64, b: u64) -> Option<(u64, u64)> {
    let mut value = 0;
    for (n, byte) in a
        .to_le_bytes()
        .into_iter()
        .chain(b.to_le_bytes())
        .take(10)
        .enumerate()
    {
        if n == 9 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 127) << (7 * n);
        if byte & 128 == 0 {
            return Some((value, n as u64 + 1));
        }
    }
    None
}

pub(super) fn condition(mode: u8, a: u64, b: u64, signed: bool) -> bool {
    let order = if signed && mode < 6 {
        (a as i64).cmp(&(b as i64))
    } else {
        a.cmp(&b)
    };
    match mode {
        0 => order.is_eq(),
        1 => !order.is_eq(),
        2 | 6 => order.is_lt(),
        3 | 7 => !order.is_gt(),
        4 | 8 => order.is_gt(),
        5 | 9 => !order.is_lt(),
        _ => unreachable!(),
    }
}

pub(super) struct Reduction {
    mode: u8,
    pair: [bool; 2],
    poison: bool,
}

pub(super) fn compare(
    i: &Instruction,
    e: &Issue<'_>,
    active: bool,
    out: &mut Changes,
) -> Issued<()> {
    use Opcode::*;
    let Descriptor::Compare(mode) = i.descriptor else {
        unreachable!()
    };
    let c = e.context;
    let (cond, poison) = if active {
        let a = c.word(i.ra)?;
        if i.opcode == Tbit {
            (a.bits >> i.rb & 1 != 0, a.poison)
        } else {
            let b = c.word(i.rb)?;
            let relation = match i.opcode {
                CmpEq => 0,
                CmpNe => 1,
                CmpLt => 2,
                CmpLe => 3,
                CmpGt => 4,
                CmpGe => 5,
                CmpLtu => 6,
                CmpLeu => 7,
                CmpGtu => 8,
                CmpGeu => 9,
                _ => unreachable!(),
            };
            (
                condition(relation, a.bits, b.bits, true),
                a.poison || b.poison,
            )
        }
    } else {
        (false, true)
    };
    let pair = [cond && !poison, !cond && !poison];
    if mode < 2 {
        for (n, p) in pair.into_iter().enumerate() {
            let dst = c.physical(Bank::Predicate, i.rd + n as u8);
            out.narrow(c, dst, u64::from(p), e.visible(i))?;
            if active && i.opcode != Opcode::Tbit {
                out.predicates.push((
                    dst.index,
                    provenance::Predicate {
                        condition: Some(provenance::Comparison {
                            opcode: i.opcode,
                            left: c.physical(Bank::Scalar, i.ra).index,
                            right: c.physical(Bank::Scalar, i.rb).index,
                            positive: n == 0,
                            pc: e.bundle.pc,
                        }),
                        complement: (!poison)
                            .then(|| c.physical(Bank::Predicate, i.rd + (1 - n) as u8).index),
                        ..Default::default()
                    },
                ));
            }
        }
        return Ok(());
    }
    let rd = i.rd;
    let previous = [c.pred(i.rd)?, c.pred(i.rd + 1)?];
    for n in 0..2 {
        let dest = c.physical(Bank::Predicate, rd + n as u8);
        let from = provenance::source(e, i, active, dest);
        let deps = out.dependencies.entry(dest).or_default();
        deps.extend(from);
        if !poison && i.opcode != Opcode::Tbit {
            let cmp = provenance::Comparison {
                opcode: i.opcode,
                left: c.physical(Bank::Scalar, i.ra).index,
                right: c.physical(Bank::Scalar, i.rb).index,
                positive: n == 0,
                pc: e.bundle.pc,
            };
            let newer = provenance::Predicate {
                condition: Some(cmp),
                complement: Some(0),
                ..Default::default()
            };
            let pred = provenance::Predicate::logic(
                &c.predicates[dest.index as usize],
                previous[n],
                &newer,
                pair[n],
                mode == 2,
            );
            out.predicates.push((dest.index, pred));
        }
    }
    let r = out.comparisons.entry(rd).or_insert(Reduction {
        mode,
        pair: previous,
        poison: false,
    });
    if r.mode != mode {
        return Err(Problem::new(
            Cause::Resource,
            "incompatible predicate reductions",
        ));
    }
    r.poison |= poison;
    for (value, contribution) in r.pair.iter_mut().zip(pair) {
        *value = if mode == 2 {
            *value & contribution
        } else {
            *value | contribution
        };
    }
    Ok(())
}

pub(super) fn finish_comparisons(e: &Issue<'_>, out: &mut Changes) -> Issued<()> {
    for (rd, reduction) in std::mem::take(&mut out.comparisons) {
        for n in 0..2 {
            let dest = e.context.physical(Bank::Predicate, rd + n).index;
            let count = out.predicates.iter().filter(|(p, _)| *p == dest).count();
            if count > 1 {
                out.predicates.retain(|(p, _)| *p != dest);
            }
        }
        for (n, value) in reduction.pair.into_iter().enumerate() {
            out.narrow(
                e.context,
                e.context.physical(Bank::Predicate, rd + n as u8),
                u64::from(value && !reduction.poison),
                e.machine.cycle + 1,
            )?;
        }
    }
    Ok(())
}
