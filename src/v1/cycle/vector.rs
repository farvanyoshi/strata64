use super::*;
use crate::v1::LaneType;

const FLOAT_CLASS: u8 = 2;
use std::cmp::Ordering;

pub(super) fn supports(i: &Instruction) -> bool {
    i.opcode.spec().class == FLOAT_CLASS
        || matches!(
            i.opcode,
            Opcode::Vmatchlen
                | Opcode::Aesenc
                | Opcode::Aesenclast
                | Opcode::Aesdec
                | Opcode::Aesdeclast
                | Opcode::Sha256r
                | Opcode::Sha256msg
        )
}

#[derive(Clone, Copy)]
struct Lanes {
    words: [u64; 4],
    width: u32,
}

impl Lanes {
    fn new(words: [u64; 4], width: u8) -> Self {
        Self {
            words,
            width: u32::from(width),
        }
    }

    fn count(self) -> usize {
        256 / self.width as usize
    }

    fn mask(self) -> u64 {
        u64::MAX >> (64 - self.width)
    }

    fn at(self, n: usize) -> u64 {
        let offset = n * self.width as usize;
        (self.words[offset / 64] >> (offset % 64)) & self.mask()
    }

    fn put(&mut self, n: usize, bits: u64) {
        let offset = n * self.width as usize;
        self.words[offset / 64] |= (bits & self.mask()) << (offset % 64);
    }

    fn build(width: u8, mut lane: impl FnMut(usize) -> u64) -> [u64; 4] {
        let mut result = Self::new([0; 4], width);
        for n in 0..result.count() {
            result.put(n, lane(n));
        }
        result.words
    }
}

pub(super) fn lane_integer(ty: LaneType, bits: u64) -> i64 {
    if ty.signed() {
        let pad = 64 - ty.bits();
        ((bits << pad) as i64) >> pad
    } else {
        bits as i64
    }
}

pub(super) fn evaluate(
    i: &Instruction,
    e: &Issue<'_>,
    packet: &mut IssuePacket,
) -> IssueResult<()> {
    use Opcode::*;
    if i.opcode.spec().class != FLOAT_CLASS && i.opcode != Vmatchlen {
        return crypto::evaluate(i, e, packet);
    }
    let latency = i.latency().unwrap();
    let scalar = |out: &mut IssuePacket, bits, poison| {
        out.word(
            e,
            i.rd,
            Word {
                bits: if poison { 0 } else { bits },
                poison,
            },
            latency,
        )
    };
    let vector = |out: &mut IssuePacket, values, poison| {
        out.write(
            e,
            e.context.mapped(Bank::Vector, i.rd),
            if poison { [0; 4] } else { values },
            poison,
            latency,
        )
    };
    if let Descriptor::Convert {
        source,
        destination,
    } = i.descriptor
    {
        let (a, poison) = memory::read_vector(e, i.ra)?;
        let input = Lanes::new(a, source.bits());
        return vector(
            packet,
            Lanes::build(destination.bits(), |n| {
                if n < input.count() {
                    floating::convert(source, destination, input.at(n))
                } else {
                    0
                }
            }),
            poison,
        );
    }
    if let Descriptor::Typed {
        ty,
        aux,
        acc,
        mode,
        explicit,
    } = i.descriptor
    {
        let accumulate = if explicit { acc } else { i.rd };
        if matches!(i.opcode, Fadd | Fsub | Fmul | Fma) {
            let x = e.scalar(i.ra)?;
            let y = e.scalar(i.rb)?;
            let z = if i.opcode == Fma {
                e.scalar(accumulate)?
            } else {
                Word::default()
            };
            return scalar(
                packet,
                floating::alu(i.opcode, ty, x.bits, y.bits, z.bits),
                x.poison || y.poison || z.poison,
            );
        }
        if i.opcode == Vbcast {
            let x = e.scalar(i.ra)?;
            return vector(packet, Lanes::build(ty.bits(), |_| x.bits), x.poison);
        }
        let (source, poison) = memory::read_vector(e, i.ra)?;
        let x = Lanes::new(source, ty.bits());
        match i.opcode {
            Vext => return scalar(packet, x.at(aux.into()), poison),
            Vabs => {
                return vector(
                    packet,
                    Lanes::build(ty.bits(), |n| {
                        let lane = x.at(n);
                        if ty.floating() {
                            floating::abs(ty, lane)
                        } else {
                            lane_integer(ty, lane).unsigned_abs()
                        }
                    }),
                    poison,
                );
            }
            VredAdd | VredMax => {
                let add = i.opcode == VredAdd;
                let mut values: Vec<_> = (0..x.count()).map(|n| x.at(n)).collect();
                let mut size = values.len();
                while size > 1 {
                    for n in 0..size / 2 {
                        let a = values[n * 2];
                        let b = values[n * 2 + 1];
                        values[n] = if add && ty.floating() {
                            floating::alu(VredAdd, ty, a, b, 0)
                        } else if add {
                            a.wrapping_add(b) & x.mask()
                        } else {
                            select_ordered(ty, a, b, false)
                        };
                    }
                    size /= 2;
                }
                return scalar(packet, values[0], poison);
            }
            Vrcp | Vrsq | Vexp2 => {
                let mut result = Lanes::new([0; 4], ty.bits());
                if !poison {
                    for n in 0..x.count() {
                        let value = floating::approximation(i.opcode, x.at(n))
                            .ok_or(IssueError::NumericPrecision)?;
                        result.put(n, value);
                    }
                }
                return vector(packet, result.words, poison);
            }
            _ => {}
        }
        let (rhs, rhs_poison) = memory::read_vector(e, i.rb)?;
        let y = Lanes::new(rhs, ty.bits());
        let poison = poison || rhs_poison;
        if i.opcode == Vsel {
            let select = e.scalar(acc)?;
            return vector(
                packet,
                Lanes::build(ty.bits(), |n| {
                    if select.bits >> n & 1 != 0 {
                        x.at(n)
                    } else {
                        y.at(n)
                    }
                }),
                poison || select.poison,
            );
        }
        if i.opcode == Vcmp {
            let mask = (0..x.count()).fold(0, |bits, n| {
                let a = x.at(n);
                let b = y.at(n);
                let relation = if ty.floating() {
                    floating::order(ty, a, b)
                } else if mode < 6 {
                    Some(lane_integer(ty, a).cmp(&lane_integer(ty, b)))
                } else {
                    Some(a.cmp(&b))
                };
                let set = match mode {
                    0 => relation == Some(Ordering::Equal),
                    1 => relation != Some(Ordering::Equal),
                    2 | 6 => relation == Some(Ordering::Less),
                    3 | 7 => matches!(relation, Some(Ordering::Less | Ordering::Equal)),
                    4 | 8 => relation == Some(Ordering::Greater),
                    5 | 9 => matches!(relation, Some(Ordering::Greater | Ordering::Equal)),
                    _ => unreachable!("decoded compare mode"),
                };
                bits | u64::from(set) << n
            });
            return scalar(packet, mask, poison);
        }
        let (accumulator, acc_poison) = if matches!(i.opcode, Vfma | Vdot8I32 | VdotbF32) {
            memory::read_vector(e, accumulate)?
        } else {
            ([0; 4], false)
        };
        let z = Lanes::new(accumulator, ty.bits());
        let result = if i.opcode == VdotbF32 {
            let left = Lanes::new(source, 16);
            let right = Lanes::new(rhs, 16);
            Lanes::build(32, |n| {
                let n2 = n * 2;
                floating::dot(
                    [left.at(n2), left.at(n2 + 1)],
                    [right.at(n2), right.at(n2 + 1)],
                    z.at(n),
                )
            })
        } else if i.opcode == Vdot8I32 {
            let left = Lanes::new(source, 8);
            let right = Lanes::new(rhs, 8);
            Lanes::build(32, |n| {
                let product: i64 = (n * 4..n * 4 + 4)
                    .map(|j| {
                        let a = if mode == 1 {
                            left.at(j) as i64
                        } else {
                            left.at(j) as i8 as i64
                        };
                        a * (right.at(j) as i8 as i64)
                    })
                    .sum();
                z.at(n).wrapping_add_signed(product)
            })
        } else {
            Lanes::build(ty.bits(), |n| {
                lane_op(i.opcode, ty, x.at(n), y.at(n), z.at(n))
            })
        };
        return vector(packet, result, poison || acc_poison);
    }
    let (first, first_poison) = memory::read_vector(e, i.ra)?;
    let a = Lanes::new(first, 8);
    if i.opcode == Vfindb {
        let needle = e.scalar(i.rb)?;
        let offset = (0..32)
            .find(|&n| a.at(n) == (needle.bits & 255))
            .unwrap_or(32);
        return scalar(packet, offset as u64, first_poison || needle.poison);
    }
    let (second, second_poison) = memory::read_vector(e, i.rb)?;
    let b = Lanes::new(second, 8);
    let poison = first_poison || second_poison;
    match i.opcode {
        Vperm => vector(
            packet,
            Lanes::build(8, |n| {
                let index = b.at(n) as usize;
                if index < 32 { a.at(index) } else { 0 }
            }),
            poison,
        ),
        Vcmpeqb => scalar(
            packet,
            (0..32).map(|n| u64::from(a.at(n) == b.at(n)) << n).sum(),
            poison,
        ),
        Vmatchlen => scalar(
            packet,
            (0..32).find(|&n| a.at(n) != b.at(n)).unwrap_or(32) as u64,
            poison,
        ),
        _ => unreachable!("decoded byte operation"),
    }
}

fn select_ordered(ty: LaneType, a: u64, b: u64, min: bool) -> u64 {
    if ty.floating() {
        return floating::minmax(ty, a, b, min);
    }
    let order = lane_integer(ty, a).cmp(&lane_integer(ty, b));
    if order
        == if min {
            Ordering::Greater
        } else {
            Ordering::Less
        }
    {
        b
    } else {
        a
    }
}

fn lane_op(op: Opcode, ty: LaneType, x: u64, y: u64, z: u64) -> u64 {
    use Opcode::*;
    let distance = y & u64::from(ty.bits() - 1);
    match op {
        Vmin | Vmax => select_ordered(ty, x, y, op == Vmin),
        Vadd | Vsub | Vmul | Vfma if ty.floating() => floating::alu(op, ty, x, y, z),
        Vadd => x.wrapping_add(y),
        Vsub => x.wrapping_sub(y),
        Vmul => x.wrapping_mul(y),
        Vfma => x.wrapping_mul(y).wrapping_add(z),
        Vand => x & y,
        Vor => x | y,
        Vxor => x ^ y,
        Vshl => x << distance,
        Vshr => x >> distance,
        Vsra => (lane_integer(ty, x) >> distance) as u64,
        _ => unreachable!("decoded typed vector operation"),
    }
}
