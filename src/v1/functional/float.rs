//! Exact dyadic arithmetic for V1. The widest intermediate is an exact
//! binary64 product aligned with the least possible binary64 product bit.
use crate::v1::{LaneType, Opcode};
use std::cmp::Ordering;

const MIN_EXP: i32 = -2148;
const LIMBS: usize = 66;

#[derive(Clone, Copy)]
struct Layout {
    bits: u32,
    fraction: u32,
    exponent: u32,
    bias: i32,
}

impl Layout {
    fn for_type(ty: LaneType) -> Self {
        let (bits, fraction, exponent, bias) = match ty {
            LaneType::F64 => (64, 52, 11, 1023),
            LaneType::F32 => (32, 23, 8, 127),
            LaneType::F16 => (16, 10, 5, 15),
            LaneType::Bf16 => (16, 7, 8, 127),
            _ => unreachable!(),
        };
        Self {
            bits,
            fraction,
            exponent,
            bias,
        }
    }

    fn sign(self) -> u64 {
        1 << (self.bits - 1)
    }
    fn infinity(self) -> u64 {
        ((1 << self.exponent) - 1) << self.fraction
    }
    fn nan(self) -> u64 {
        self.infinity() | (1 << (self.fraction - 1))
    }

    fn parse(self, bits: u64) -> Number {
        let negative = bits & self.sign() != 0;
        let field = (bits >> self.fraction) & ((1 << self.exponent) - 1);
        let fraction = bits & ((1 << self.fraction) - 1);
        if field == (1 << self.exponent) - 1 {
            return if fraction != 0 {
                Number::Nan
            } else {
                Number::Infinite(negative)
            };
        }
        Number::Finite {
            negative,
            significand: u128::from(if field == 0 {
                fraction
            } else {
                fraction | (1 << self.fraction)
            }),
            exp: field.max(1) as i32 - self.bias - self.fraction as i32,
        }
    }

    fn pack(self, negative: bool, magnitude: &Magnitude) -> u64 {
        let sign = if negative { self.sign() } else { 0 };
        let Some(top) = magnitude.top() else {
            return sign;
        };
        let exponent = top as i32 + MIN_EXP;
        let minimum = 1 - self.bias;
        let maximum = self.bias;
        if exponent > maximum {
            return sign | self.infinity();
        }
        let mut exponent = exponent.max(minimum);
        let shift = (exponent - self.fraction as i32 - MIN_EXP) as usize;
        let mut significand = magnitude.word_at(shift);
        if shift > 0
            && magnitude.bit(shift - 1)
            && (significand & 1 != 0 || magnitude.any_below(shift - 1))
        {
            significand += 1;
        }
        if significand >= 2 << self.fraction {
            significand >>= 1;
            exponent += 1;
        }
        if exponent > maximum {
            return sign | self.infinity();
        }
        let hidden = 1 << self.fraction;
        if significand < hidden {
            sign | significand
        } else {
            sign | (((exponent + self.bias) as u64) << self.fraction) | (significand - hidden)
        }
    }
}

#[derive(Clone, Copy)]
enum Number {
    Nan,
    Infinite(bool),
    Finite {
        negative: bool,
        significand: u128,
        exp: i32,
    },
}
impl Number {
    fn negated(self) -> Self {
        match self {
            Self::Nan => Self::Nan,
            Self::Infinite(negative) => Self::Infinite(!negative),
            Self::Finite {
                negative,
                significand,
                exp,
            } => Self::Finite {
                negative: !negative,
                significand,
                exp,
            },
        }
    }
    fn product(self, other: Self) -> Self {
        use Number::*;
        match (self, other) {
            (Nan, _)
            | (_, Nan)
            | (Infinite(_), Finite { significand: 0, .. })
            | (Finite { significand: 0, .. }, Infinite(_)) => Nan,
            (Infinite(a), Infinite(b))
            | (Infinite(a), Finite { negative: b, .. })
            | (Finite { negative: a, .. }, Infinite(b)) => Infinite(a ^ b),
            (
                Finite {
                    negative: a,
                    significand: x,
                    exp: p,
                },
                Finite {
                    negative: b,
                    significand: y,
                    exp: q,
                },
            ) => Finite {
                negative: a ^ b,
                significand: x * y,
                exp: p + q,
            },
        }
    }
}

struct Magnitude([u64; LIMBS]);

impl Magnitude {
    fn zero() -> Self {
        Self([0; LIMBS])
    }

    fn add_term(&mut self, significand: u128, exp: i32) {
        let shift = (exp - MIN_EXP) as usize;
        let first = shift / 64;
        let offset = shift % 64;
        let low = significand as u64;
        let high = (significand >> 64) as u64;
        let words = if offset == 0 {
            [low, high, 0]
        } else {
            [
                low << offset,
                (high << offset) | (low >> (64 - offset)),
                high >> (64 - offset),
            ]
        };
        let mut carry = false;
        for (index, dst) in self.0[first..].iter_mut().enumerate() {
            if index >= words.len() && !carry {
                break;
            }
            let (value, overflow) = dst.carrying_add(words.get(index).copied().unwrap_or(0), carry);
            *dst = value;
            carry = overflow;
        }
        debug_assert!(!carry);
    }

    fn cmp(&self, other: &Self) -> Ordering {
        self.0.iter().rev().cmp(other.0.iter().rev())
    }

    fn subtract(&mut self, other: &Self) {
        let mut borrow = false;
        for (word, &rhs) in self.0.iter_mut().zip(&other.0) {
            let (value, underflow) = word.borrowing_sub(rhs, borrow);
            *word = value;
            borrow = underflow;
        }
        debug_assert!(!borrow);
    }

    fn top(&self) -> Option<usize> {
        let index = self.0.iter().rposition(|&word| word != 0)?;
        Some(64 * index + 63 - self.0[index].leading_zeros() as usize)
    }

    fn word_at(&self, bit: usize) -> u64 {
        let n = bit / 64;
        let shift = bit % 64;
        let a = self.0.get(n).copied().unwrap_or(0);
        if shift == 0 {
            a
        } else {
            (a >> shift) | (self.0.get(n + 1).copied().unwrap_or(0) << (64 - shift))
        }
    }
    fn bit(&self, bit: usize) -> bool {
        self.word_at(bit) & 1 != 0
    }
    fn any_below(&self, bit: usize) -> bool {
        self.0[..bit / 64].iter().any(|&w| w != 0)
            || self.0[bit / 64] & ((1 << (bit % 64)) - 1) != 0
    }
}

fn rounded_sum(ty: LaneType, terms: &[Number]) -> u64 {
    let layout = Layout::for_type(ty);
    let mut infinity = None;
    let mut pos = Magnitude::zero();
    let mut neg = Magnitude::zero();
    let mut negative_zero_only = true;
    for &term in terms {
        match term {
            Number::Nan => return layout.nan(),
            Number::Infinite(sign) => {
                if infinity.is_some_and(|old| old != sign) {
                    return layout.nan();
                }
                infinity = Some(sign);
            }
            Number::Finite {
                negative,
                significand,
                exp,
            } => {
                negative_zero_only &= negative && significand == 0;
                if significand != 0 {
                    if negative {
                        neg.add_term(significand, exp);
                    } else {
                        pos.add_term(significand, exp);
                    }
                }
            }
        }
    }
    if let Some(negative) = infinity {
        return layout.infinity() | if negative { layout.sign() } else { 0 };
    }
    match pos.cmp(&neg) {
        Ordering::Less => {
            neg.subtract(&pos);
            layout.pack(true, &neg)
        }
        Ordering::Greater => {
            pos.subtract(&neg);
            layout.pack(false, &pos)
        }
        Ordering::Equal => {
            if negative_zero_only {
                layout.sign()
            } else {
                0
            }
        }
    }
}

pub(super) fn arithmetic(op: Opcode, ty: LaneType, a: u64, b: u64, c: u64) -> u64 {
    use Opcode::*;
    let layout = Layout::for_type(ty);
    let a = layout.parse(a);
    let b = layout.parse(b);
    match op {
        Fadd | Vadd | VredAdd => rounded_sum(ty, &[a, b]),
        Fsub | Vsub => rounded_sum(ty, &[a, b.negated()]),
        Fmul | Vmul => rounded_sum(ty, &[a.product(b)]),
        Fma | Vfma => rounded_sum(ty, &[a.product(b), layout.parse(c)]),
        _ => unreachable!(),
    }
}

pub(super) fn dot(a: [u64; 2], b: [u64; 2], c: u64) -> u64 {
    let layout = Layout::for_type(LaneType::Bf16);
    rounded_sum(
        LaneType::F32,
        &[
            layout.parse(a[0]).product(layout.parse(b[0])),
            layout.parse(a[1]).product(layout.parse(b[1])),
            Layout::for_type(LaneType::F32).parse(c),
        ],
    )
}

pub(super) fn compare(mode: u8, ty: LaneType, a: u64, b: u64) -> bool {
    let layout = Layout::for_type(ty);
    let Some(order) = ordering(layout, a, b) else {
        return mode == 1;
    };
    match mode {
        0 => order.is_eq(),
        1 => !order.is_eq(),
        2 => order.is_lt(),
        3 => !order.is_gt(),
        4 => order.is_gt(),
        5 => !order.is_lt(),
        _ => unreachable!(),
    }
}

fn ordering(layout: Layout, a: u64, b: u64) -> Option<Ordering> {
    if matches!(layout.parse(a), Number::Nan) || matches!(layout.parse(b), Number::Nan) {
        return None;
    }
    let mask = u64::MAX >> (64 - layout.bits);
    let sign = layout.sign();
    let (a, b) = (a & mask, b & mask);
    if a & !sign == 0 && b & !sign == 0 {
        return Some(Ordering::Equal);
    }
    let ordered = |v: u64| if v & sign != 0 { !v & mask } else { v | sign };
    Some(ordered(a).cmp(&ordered(b)))
}

pub(super) fn minmax(ty: LaneType, a: u64, b: u64, min: bool) -> u64 {
    let layout = Layout::for_type(ty);
    match ordering(layout, a, b) {
        None if matches!(layout.parse(a), Number::Nan)
            && matches!(layout.parse(b), Number::Nan) =>
        {
            layout.nan()
        }
        None if matches!(layout.parse(a), Number::Nan) => b,
        None => a,
        Some(Ordering::Equal) if (a | b) & !layout.sign() == 0 => {
            if min {
                a | b
            } else {
                a & b
            }
        }
        Some(Ordering::Equal) => a,
        Some(Ordering::Less) => {
            if min {
                a
            } else {
                b
            }
        }
        Some(Ordering::Greater) => {
            if min {
                b
            } else {
                a
            }
        }
    }
}

pub(super) fn abs(ty: LaneType, a: u64) -> u64 {
    let layout = Layout::for_type(ty);
    if matches!(layout.parse(a), Number::Nan) {
        layout.nan()
    } else {
        a & !layout.sign()
    }
}

pub(super) fn convert(src: LaneType, dst: LaneType, bits: u64) -> u64 {
    let number = if src.floating() {
        Layout::for_type(src).parse(bits)
    } else {
        let signed = if src.signed() {
            let shift = 64 - src.bits();
            ((bits << shift) as i64) >> shift
        } else {
            bits as i64
        };
        Number::Finite {
            negative: signed < 0,
            significand: u128::from(signed.unsigned_abs()),
            exp: 0,
        }
    };
    if dst.floating() {
        return rounded_sum(dst, &[number]);
    }
    let max = if dst.signed() {
        (1 << (dst.bits() - 1)) - 1
    } else {
        (1 << dst.bits()) - 1
    };
    let min_magnitude = if dst.signed() {
        1 << (dst.bits() - 1)
    } else {
        0
    };
    let (negative, magnitude) = match number {
        Number::Nan => return 0,
        Number::Infinite(negative) => (negative, u128::MAX),
        Number::Finite {
            negative,
            significand,
            exp,
        } => {
            let integer = if significand == 0 {
                0
            } else if exp < 0 {
                significand.checked_shr(exp.unsigned_abs()).unwrap_or(0)
            } else if exp >= 128 || significand > u128::MAX >> exp {
                u128::MAX
            } else {
                significand << exp
            };
            (negative, integer)
        }
    };
    if !src.floating() {
        return if negative {
            (magnitude as u64).wrapping_neg()
        } else {
            magnitude as u64
        };
    }
    if negative {
        (magnitude.min(min_magnitude) as u64).wrapping_neg()
    } else {
        magnitude.min(max) as u64
    }
}

// Compare positive dyadic powers against one using an integer product. For a
// midpoint between adjacent binary32 values the squared product fits in u128.
fn compare_with_one(x: u128, exp: i32) -> Ordering {
    let top = 127 - x.leading_zeros() as i32 + exp;
    match top.cmp(&0) {
        Ordering::Equal if x.is_power_of_two() => Ordering::Equal,
        Ordering::Equal => Ordering::Greater,
        order => order,
    }
}

pub(super) fn reciprocal(op: Opcode, bits: u64) -> u64 {
    approximate(round_reciprocal(op, bits))
}

pub(super) fn round_reciprocal(op: Opcode, bits: u64) -> u64 {
    let layout = Layout::for_type(LaneType::F32);
    let sqrt = op == Opcode::Vrsq;
    let (negative, value, exponent) = match layout.parse(bits) {
        Number::Nan | Number::Infinite(true) if sqrt => return layout.nan(),
        Number::Nan => return layout.nan(),
        Number::Infinite(negative) => return if negative { layout.sign() } else { 0 },
        Number::Finite {
            negative,
            significand: 0,
            ..
        } => return layout.infinity() | if negative { layout.sign() } else { 0 },
        Number::Finite { negative: true, .. } if sqrt => return layout.nan(),
        Number::Finite {
            negative,
            significand,
            exp,
        } => (negative, significand, exp),
    };
    let compare = |y, p| {
        if sqrt {
            compare_with_one(value * y * y, exponent + 2 * p)
        } else {
            compare_with_one(value * y, exponent + p)
        }
    };
    let component = |bits| match layout.parse(bits) {
        Number::Finite {
            significand, exp, ..
        } => (significand, exp),
        // First overflow encoding corresponds to the next exact power of two
        // when calculating the last finite/infinity rounding midpoint.
        Number::Infinite(_) => (1u128 << 23, 105),
        Number::Nan => unreachable!(),
    };
    let mut lo = 0;
    let mut hi = layout.infinity();
    while hi - lo > 1 {
        let mid = (hi + lo) / 2;
        let (y, p) = component(mid);
        if compare(y, p).is_gt() {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let (a, p) = component(lo);
    let (b, q) = component(hi);
    let power = p.min(q);
    let midpoint = (a << (p - power)) + (b << (q - power));
    let rounded = match compare(midpoint, power - 1) {
        Ordering::Less => hi,
        Ordering::Greater => lo,
        Ordering::Equal => {
            if lo & 1 == 0 {
                lo
            } else {
                hi
            }
        }
    };
    rounded | if negative { layout.sign() } else { 0 }
}

pub(super) fn approximate(bits: u64) -> u64 {
    let sign = bits & 0x8000_0000;
    let magnitude = bits & 0x7fff_ffff;
    let exponent = magnitude & 0x7f80_0000;
    if exponent == 0 || exponent == 0x7f80_0000 {
        return bits;
    }
    let rounded = (magnitude + 1023 + ((magnitude >> 11) & 1)) & !2047;
    if rounded >= 0x7f80_0000 {
        bits
    } else {
        rounded | sign
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    #[test]
    fn exact_arithmetic_matches_ieee_binary64_and_binary32() {
        let mut seed = 0x5720_a58a_d39b_271fu64;
        for _ in 0..2048 {
            let a = next(&mut seed);
            let b = next(&mut seed);
            let c = next(&mut seed);
            let (x, y, z) = (f64::from_bits(a), f64::from_bits(b), f64::from_bits(c));
            for (op, expected) in [
                (Opcode::Fadd, x + y),
                (Opcode::Fsub, x - y),
                (Opcode::Fmul, x * y),
                (Opcode::Fma, x.mul_add(y, z)),
            ] {
                let expected = if expected.is_nan() {
                    0x7ff8_0000_0000_0000
                } else {
                    expected.to_bits()
                };
                assert_eq!(
                    arithmetic(op, LaneType::F64, a, b, c),
                    expected,
                    "{op:?} {a:x} {b:x} {c:x}"
                );
            }
            let (x, y, z) = (
                f32::from_bits(a as u32),
                f32::from_bits(b as u32),
                f32::from_bits(c as u32),
            );
            for (op, expected) in [
                (Opcode::Fadd, x + y),
                (Opcode::Fsub, x - y),
                (Opcode::Fmul, x * y),
                (Opcode::Fma, x.mul_add(y, z)),
            ] {
                let expected = if expected.is_nan() {
                    0x7fc0_0000
                } else {
                    expected.to_bits()
                };
                assert_eq!(
                    arithmetic(op, LaneType::F32, a, b, c),
                    u64::from(expected),
                    "{op:?} {a:x} {b:x} {c:x}"
                );
            }
        }
    }

    #[test]
    fn narrow_float_edges_and_fused_dot_have_literal_answers() {
        use LaneType::*;
        use Opcode::*;
        assert_eq!(arithmetic(Fadd, F16, 0x3c00, 0x1000, 0), 0x3c00);
        assert_eq!(arithmetic(Fadd, F16, 0x3c01, 0x1000, 0), 0x3c02);
        assert_eq!(arithmetic(Fmul, F16, 1, 0x3800, 0), 0);
        assert_eq!(arithmetic(Fmul, F16, 3, 0x3800, 0), 2);
        assert_eq!(arithmetic(Fma, F16, 0x8000, 0x3c00, 0x8000), 0x8000);
        assert_eq!(arithmetic(Fma, F16, 0x8000, 0x3c00, 0), 0);
        assert_eq!(arithmetic(Fadd, Bf16, 0x7f80, 0xff80, 0), 0x7fc0);
        assert_eq!(minmax(F16, 0x7c01, 0x8000, true), 0x8000);
        assert_eq!(minmax(F16, 0, 0x8000, true), 0x8000);
        assert_eq!(minmax(F16, 0x8000, 0, false), 0);
        assert_eq!(convert(F32, I8, 0x7f80_0000) & 255, 127);
        assert_eq!(convert(F32, I8, 0xff80_0000) & 255, 128);
        assert_eq!(convert(F32, U8, 0xbf80_0000), 0);
        assert_eq!(convert(F32, I32, 0x7f80_0001), 0);
        assert_eq!(convert(I8, F16, 255), 0xbc00);
        // Large opposite products cancel exactly, preserving the small acc.
        assert_eq!(
            dot([0x5f80, 0xdf80], [0x5f80, 0x5f80], 0x3f80_0000),
            0x3f80_0000
        );
    }

    #[test]
    fn reciprocal_and_rsqrt_cover_ties_overflow_and_signed_zero() {
        assert_eq!(reciprocal(Opcode::Vrcp, 0x8000_0000), 0xff80_0000);
        assert_eq!(reciprocal(Opcode::Vrcp, 1), 0x7f80_0000);
        assert_eq!(reciprocal(Opcode::Vrcp, 0x7f7f_ffff), 0x0020_0000);
        assert_eq!(reciprocal(Opcode::Vrsq, 0x8000_0000), 0xff80_0000);
        assert_eq!(reciprocal(Opcode::Vrsq, 0x4080_0000), 0x3f00_0000);
        assert_eq!(reciprocal(Opcode::Vrsq, 0xbf80_0000), 0x7fc0_0000);
        assert_eq!(reciprocal(Opcode::Vrcp, 0x4040_0000), 0x3eaa_a800);
        assert_eq!(approximate(0x3f80_0400), 0x3f80_0000);
        assert_eq!(approximate(0x3f80_0c00), 0x3f80_1000);
        assert_eq!(approximate(0x7f7f_ffff), 0x7f7f_ffff);
    }
}
