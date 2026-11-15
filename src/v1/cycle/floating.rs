//! Integer-significand numerical units. A fixed binary-point accumulator keeps
//! all bits through fused operations; only the destination packer rounds.
use crate::v1::{LaneType, Opcode};
use std::cmp::Ordering;

#[derive(Clone, Copy)]
struct Layout {
    fraction: u32,
    exponent: u32,
    bias: i32,
}

impl Layout {
    fn new(ty: LaneType) -> Self {
        let (fraction, exponent, bias) = match ty {
            LaneType::F16 => (10, 5, 15),
            LaneType::Bf16 => (7, 8, 127),
            LaneType::F32 => (23, 8, 127),
            LaneType::F64 => (52, 11, 1023),
            _ => unreachable!("FP type"),
        };
        Self {
            fraction,
            exponent,
            bias,
        }
    }

    fn sign(self) -> u64 {
        1 << (self.fraction + self.exponent)
    }
    fn inf(self) -> u64 {
        ((1 << self.exponent) - 1) << self.fraction
    }
    fn nan(self) -> u64 {
        self.inf() | (1 << (self.fraction - 1))
    }
    fn mask(self) -> u64 {
        self.sign() | self.inf() | ((1 << self.fraction) - 1)
    }

    fn unpack(self, bits: u64) -> Number {
        let negative = bits & self.sign() != 0;
        let exponent = (bits & self.inf()) >> self.fraction;
        let fraction = bits & ((1 << self.fraction) - 1);
        if exponent == (1 << self.exponent) - 1 {
            if fraction != 0 {
                Number::Nan
            } else {
                Number::Inf(negative)
            }
        } else {
            let significand = if exponent == 0 {
                fraction
            } else {
                fraction | (1 << self.fraction)
            };
            let power = (exponent as i32).max(1) - self.bias - self.fraction as i32;
            Number::Finite(negative, significand.into(), power)
        }
    }
}

#[derive(Clone, Copy)]
enum Number {
    Nan,
    Inf(bool),
    Finite(bool, u128, i32),
}

impl Number {
    fn negate(self) -> Self {
        match self {
            Self::Nan => Self::Nan,
            Self::Inf(s) => Self::Inf(!s),
            Self::Finite(s, m, e) => Self::Finite(!s, m, e),
        }
    }

    fn multiply(self, other: Self) -> Self {
        match (self, other) {
            (Self::Nan, _)
            | (_, Self::Nan)
            | (Self::Inf(_), Self::Finite(_, 0, _))
            | (Self::Finite(_, 0, _), Self::Inf(_)) => Self::Nan,
            (Self::Inf(a), Self::Inf(b) | Self::Finite(b, _, _))
            | (Self::Finite(a, _, _), Self::Inf(b)) => Self::Inf(a ^ b),
            (Self::Finite(a, m, x), Self::Finite(b, n, y)) => Self::Finite(a ^ b, m * n, x + y),
        }
    }
}

// The least f64 product quantum is 2^-2148. The largest finite f64
// product is below 2^2048, so there is room for carries even in a fused sum.
const BINARY_POINT: i32 = 2148;
const WORDS: usize = 68;

struct Magnitude([u64; WORDS]);

impl Magnitude {
    fn zero() -> Self {
        Self([0; WORDS])
    }

    fn add_word(&mut self, index: usize, mut value: u64) {
        for word in &mut self.0[index..] {
            if value == 0 {
                break;
            }
            let (next, carry) = word.overflowing_add(value);
            *word = next;
            value = u64::from(carry);
        }
        debug_assert_eq!(value, 0);
    }

    fn deposit(&mut self, bits: u128, exponent: i32) {
        if bits == 0 {
            return;
        }
        let shift = (exponent + BINARY_POINT) as usize;
        let index = shift / 64;
        let offset = shift % 64;
        let lo = bits as u64;
        let hi = (bits >> 64) as u64;
        self.add_word(index, lo << offset);
        if offset == 0 {
            self.add_word(index + 1, hi);
        } else {
            self.add_word(index + 1, (lo >> (64 - offset)) | (hi << offset));
            self.add_word(index + 2, hi >> (64 - offset));
        }
    }

    fn subtract(&mut self, other: &Self) {
        let mut borrow = false;
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            let (x, first) = a.overflowing_sub(*b);
            let (x, second) = x.overflowing_sub(u64::from(borrow));
            *a = x;
            borrow = first || second;
        }
        debug_assert!(!borrow);
    }

    fn compare(&self, rhs: &Self) -> Ordering {
        self.0.iter().rev().cmp(rhs.0.iter().rev())
    }

    fn pack(&self, format: Layout, negative: bool) -> u64 {
        let sign = if negative { format.sign() } else { 0 };
        let Some(index) = self.0.iter().rposition(|&n| n != 0) else {
            return sign;
        };
        let top = (index * 64 + 63 - self.0[index].leading_zeros() as usize) as i32 - BINARY_POINT;
        let min_exponent = 1 - format.bias;
        let mut exponent = top.max(min_exponent);
        let shift = (exponent - format.fraction as i32 + BINARY_POINT) as usize;
        let index = shift / 64;
        let offset = shift % 64;
        let mut significand = self.0[index] >> offset;
        if offset != 0 {
            significand |= self.0.get(index + 1).copied().unwrap_or(0) << (64 - offset);
        }
        if shift != 0 {
            let rounding_word = (shift - 1) / 64;
            let guard = 1 << ((shift - 1) % 64);
            if self.0[rounding_word] & guard != 0
                && (significand & 1 != 0
                    || self.0[rounding_word] & (guard - 1) != 0
                    || self.0[..rounding_word].iter().any(|n| *n != 0))
            {
                significand += 1;
            }
        }
        let hidden = 1 << format.fraction;
        if significand < hidden {
            return sign | significand;
        }
        if significand >= hidden * 2 {
            exponent += 1;
            significand >>= 1;
        }
        let encoded = (exponent + format.bias) as u64;
        if encoded >= (1 << format.exponent) - 1 {
            sign | format.inf()
        } else {
            sign | (encoded << format.fraction) | (significand & (hidden - 1))
        }
    }
}

fn pack_sum(format: Layout, terms: &[Number]) -> u64 {
    let mut infinity = None;
    let mut positive = Magnitude::zero();
    let mut negative = Magnitude::zero();
    let mut all_negative_zeros = true;
    for term in terms {
        match *term {
            Number::Nan => return format.nan(),
            Number::Inf(sign) => {
                if infinity.is_some_and(|first| first != sign) {
                    return format.nan();
                }
                infinity = Some(sign);
            }
            Number::Finite(sign, value, power) => {
                all_negative_zeros &= sign && value == 0;
                let accumulator = if sign { &mut negative } else { &mut positive };
                accumulator.deposit(value, power);
            }
        }
    }
    if let Some(sign) = infinity {
        return format.inf() | if sign { format.sign() } else { 0 };
    }
    match positive.compare(&negative) {
        Ordering::Less => {
            negative.subtract(&positive);
            negative.pack(format, true)
        }
        Ordering::Equal => {
            if all_negative_zeros {
                format.sign()
            } else {
                0
            }
        }
        Ordering::Greater => {
            positive.subtract(&negative);
            positive.pack(format, false)
        }
    }
}

pub(super) fn alu(op: Opcode, ty: LaneType, a: u64, b: u64, accum: u64) -> u64 {
    use Opcode::*;
    let f = Layout::new(ty);
    let x = f.unpack(a);
    let y = f.unpack(b);
    match op {
        Fadd | Vadd | VredAdd => pack_sum(f, &[x, y]),
        Fsub | Vsub => pack_sum(f, &[x, y.negate()]),
        Fmul | Vmul => pack_sum(f, &[x.multiply(y)]),
        Fma | Vfma => pack_sum(f, &[x.multiply(y), f.unpack(accum)]),
        _ => unreachable!("FP arithmetic operation"),
    }
}

pub(super) fn dot(a: [u64; 2], b: [u64; 2], acc: u64) -> u64 {
    let source = Layout::new(LaneType::Bf16);
    let target = Layout::new(LaneType::F32);
    pack_sum(
        target,
        &[
            source.unpack(a[0]).multiply(source.unpack(b[0])),
            source.unpack(a[1]).multiply(source.unpack(b[1])),
            target.unpack(acc),
        ],
    )
}

pub(super) fn order(ty: LaneType, a: u64, b: u64) -> Option<Ordering> {
    let f = Layout::new(ty);
    let a = a & f.mask();
    let b = b & f.mask();
    if [a, b].iter().any(|v| v & !f.sign() > f.inf()) {
        return None;
    }
    if (a | b) & !f.sign() == 0 {
        return Some(Ordering::Equal);
    }
    let monotone = |v: u64| {
        if v & f.sign() == 0 {
            v | f.sign()
        } else {
            !v & f.mask()
        }
    };
    Some(monotone(a).cmp(&monotone(b)))
}

pub(super) fn minmax(ty: LaneType, a: u64, b: u64, min: bool) -> u64 {
    let f = Layout::new(ty);
    let a = a & f.mask();
    let b = b & f.mask();
    match order(ty, a, b) {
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
        Some(Ordering::Equal) if (a | b) & !f.sign() == 0 => {
            if min {
                a | b
            } else {
                a & b
            }
        }
        Some(Ordering::Equal) => a,
        None if b & !f.sign() <= f.inf() => b,
        None if a & !f.sign() <= f.inf() => a,
        None => f.nan(),
    }
}

pub(super) fn abs(ty: LaneType, bits: u64) -> u64 {
    let f = Layout::new(ty);
    let value = bits & (f.mask() ^ f.sign());
    if value > f.inf() { f.nan() } else { value }
}

pub(super) fn convert(source: LaneType, dest: LaneType, bits: u64) -> u64 {
    let number = if source.floating() {
        Layout::new(source).unpack(bits)
    } else {
        let bits = super::vector::lane_integer(source, bits);
        Number::Finite(bits < 0, u128::from(bits.unsigned_abs()), 0)
    };
    if dest.floating() {
        return pack_sum(Layout::new(dest), &[number]);
    }
    let width = u32::from(dest.bits());
    let mask = (1 << width) - 1;
    if !source.floating() {
        return super::vector::lane_integer(source, bits) as u64 & mask;
    }
    let (low, high): (u64, u64) = if dest.signed() {
        (1 << (width - 1), (1 << (width - 1)) - 1)
    } else {
        (0, mask)
    };
    let (sign, magnitude) = match number {
        Number::Nan => return 0,
        Number::Inf(sign) => (sign, u128::MAX),
        Number::Finite(sign, value, exp) => {
            let magnitude = if exp < 0 {
                value.checked_shr(exp.unsigned_abs()).unwrap_or(0)
            } else if value == 0 {
                0
            } else if exp >= 128 || value > (u128::MAX >> exp) {
                u128::MAX
            } else {
                value << exp
            };
            (sign, magnitude)
        }
    };
    if sign {
        0u64.wrapping_sub(magnitude.min(low.into()) as u64) & mask
    } else {
        magnitude.min(high.into()) as u64
    }
}

fn round_approximation(op: Opcode, bits: u64) -> u64 {
    let format = Layout::new(LaneType::F32);
    match op {
        Opcode::Vexp2 => exp2(format, bits),
        Opcode::Vrcp | Opcode::Vrsq => reciprocal(format, bits, op == Opcode::Vrsq),
        _ => unreachable!("approximation opcode"),
    }
}

pub(super) fn approximation(op: Opcode, bits: u64) -> u64 {
    let rounded = round_approximation(op, bits);
    let format = Layout::new(LaneType::F32);
    let sign = rounded & format.sign();
    let abs = rounded ^ sign;
    if !(0x0080_0000..0x7f80_0000).contains(&abs) {
        return rounded;
    }
    let rounded13 = (abs + 0x3ff + ((abs >> 11) & 1)) & !0x7ff;
    sign | if rounded13 >= format.inf() {
        abs
    } else {
        rounded13
    }
}

fn reciprocal(f: Layout, bits: u64, root: bool) -> u64 {
    let (negative, m, e) = match f.unpack(bits) {
        Number::Nan => return f.nan(),
        Number::Inf(true) if root => return f.nan(),
        Number::Inf(sign) => return if sign { f.sign() } else { 0 },
        Number::Finite(sign, 0, _) => return f.inf() | if sign { f.sign() } else { 0 },
        Number::Finite(true, _, _) if root => return f.nan(),
        Number::Finite(sign, mantissa, exponent) => (sign, mantissa, exponent),
    };
    // Use the host only to propose a candidate. Integer midpoint tests
    // establish the final result and also provide an exact binary fallback.
    let x = f32::from_bits((bits & !f.sign()) as u32) as f64;
    let seed = if root { 1.0 / x.sqrt() } else { 1.0 / x };
    let guess = u64::from((seed as f32).to_bits());
    let below_boundary = |low: u64| {
        let Number::Finite(_, a, ae) = f.unpack(low) else {
            unreachable!()
        };
        let (b, be) = if low + 1 == f.inf() {
            (1, 128)
        } else {
            let Number::Finite(_, b, be) = f.unpack(low + 1) else {
                unreachable!()
            };
            (b, be)
        };
        let exp = ae.min(be);
        let midpoint = (a << (ae - exp)) + (b << (be - exp));
        let exp = exp - 1;
        let (product, power) = if root {
            (m * midpoint * midpoint, e + 2 * exp)
        } else {
            (m * midpoint, e + exp)
        };
        let relation = if power > 0 {
            Ordering::Greater
        } else if power <= -128 {
            Ordering::Less
        } else {
            product.cmp(&(1 << -power))
        };
        relation == Ordering::Greater || relation == Ordering::Equal && low & 1 == 0
    };
    let actual = if (guess == 0 || !below_boundary(guess - 1))
        && (guess == f.inf() || below_boundary(guess))
    {
        guess
    } else {
        let mut lo = 0;
        let mut hi = f.inf();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if below_boundary(mid) {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        lo
    };
    actual | if negative { f.sign() } else { 0 }
}

fn exp2(f: Layout, bits: u64) -> u64 {
    // Outward bounds in Q62. ln(2)*2^62 is between these integers,
    // obtained by summing 2*(1/3 + 1/(3^3*3) + ...) with a geometric tail.
    const LN2_LO: u128 = 3_196_577_161_300_663_914;
    const SCALE: u128 = 1 << 62;
    let Number::Finite(negative, m, exponent) = f.unpack(bits) else {
        return match f.unpack(bits) {
            Number::Inf(true) => 0,
            Number::Inf(false) => f.inf(),
            _ => f.nan(),
        };
    };
    // On [0,1], 2^a <= 1+a by convexity; 2^-a >= 1/(1+a) >= 1-a.
    // Both bounds for |x| <= 2^-26 are strictly within the rounding bin of 1.
    if bits & !f.sign() <= u64::from(0x3280_0000u32) {
        return 0x3f80_0000;
    }
    let x = f32::from_bits(bits as u32);
    if x >= 128.0 {
        return f.inf();
    }
    if x < -150.0 {
        return 0;
    }
    let shift = exponent + 62;
    let (floor, ceil) = if shift >= 0 {
        let scaled = m << shift;
        (scaled, scaled)
    } else {
        let lo = m.checked_shr(shift.unsigned_abs()).unwrap_or(0);
        let exact = lo.checked_shl(shift.unsigned_abs()) == Some(m);
        (lo, lo + u128::from(!exact))
    };
    let (lo, hi) = if negative {
        (-(ceil as i128), -(floor as i128))
    } else {
        (floor as i128, ceil as i128)
    };
    let n = lo.div_euclid(SCALE as i128);
    let base = n * SCALE as i128;
    let low_x = (lo - base) as u128 * LN2_LO / SCALE;
    let high_x = ((hi - base) as u128 * (LN2_LO + 1)).div_ceil(SCALE);
    // Evaluate exp with outward rounding after each term. At x <= ln2,
    // the omitted positive tail after n=24 is less than one Q62 unit.
    let mut lower = SCALE;
    let mut upper = SCALE;
    let mut a = SCALE;
    let mut b = SCALE;
    for k in 1..=24 {
        a = a * low_x / (SCALE * k);
        b = (b * high_x).div_ceil(SCALE * k);
        lower += a;
        upper += b;
    }
    // Integer exponentiation is exact, including the half-ulp at x=-150.
    if hi == lo && lo == base {
        upper = lower;
    } else {
        upper += 1;
    }
    let pack = |m| {
        let mut sum = Magnitude::zero();
        sum.deposit(m, n as i32 - 62);
        sum.pack(f, false)
    };
    let left = pack(lower);
    if left == pack(upper) {
        left
    } else {
        // Recompute the integer part from the exact input. The Q62 lower
        // endpoint may have moved down across an integer for tiny inputs.
        super::exp2::refine(negative, m, exponent, x.floor() as i32)
    }
}

#[cfg(test)]
#[path = "numerical_audit.rs"]
mod numerical_audit;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fused_accumulator_matches_independent_binary32_and_binary64_arithmetic() {
        let mut seed = 0x7532_98c6_f151_a529u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..3000 {
            let a = next();
            let b = next();
            let c = next();
            let (x, y, z) = (f64::from_bits(a), f64::from_bits(b), f64::from_bits(c));
            for (op, expected) in [
                (Opcode::Fadd, x + y),
                (Opcode::Fsub, x - y),
                (Opcode::Fmul, x * y),
                (Opcode::Fma, x.mul_add(y, z)),
            ] {
                let bits = if expected.is_nan() {
                    0x7ff8_0000_0000_0000
                } else {
                    expected.to_bits()
                };
                assert_eq!(
                    alu(op, LaneType::F64, a, b, c),
                    bits,
                    "{op:?} {a:#x} {b:#x} {c:#x}"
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
                let bits = if expected.is_nan() {
                    0x7fc0_0000
                } else {
                    expected.to_bits()
                };
                assert_eq!(
                    alu(op, LaneType::F32, a, b, c),
                    u64::from(bits),
                    "{op:?} {a:#x} {b:#x} {c:#x}"
                );
            }
        }
    }

    #[test]
    #[ignore = "run with scripts/v1_approximation_oracle.py and an MPFR shard"]
    fn v1_approximation_mpfr_shard() {
        use std::io::{BufReader, Read};
        let path = std::env::var_os("STRATA_V1_APPROX_ORACLE").unwrap();
        let file = std::fs::File::open(path).unwrap();
        let bytes = file.metadata().unwrap().len();
        assert!(bytes > 0 && bytes.is_multiple_of(16));
        let mut data = BufReader::new(file);
        let mut previous: Option<u32> = None;
        for _ in 0..bytes / 16 {
            let mut record = [0; 16];
            data.read_exact(&mut record).unwrap();
            let words = record.as_chunks::<4>().0.first_chunk::<4>().unwrap();
            let [bits, reciprocal, root, power] = words.map(u32::from_le_bytes);
            if let Some(previous) = previous {
                assert_eq!(previous.checked_add(1), Some(bits));
            }
            previous = Some(bits);
            for (op, oracle) in [
                (Opcode::Vrcp, reciprocal),
                (Opcode::Vrsq, root),
                (Opcode::Vexp2, power),
            ] {
                assert_eq!(
                    round_approximation(op, bits.into()),
                    oracle.into(),
                    "{op:?} binary32 input {bits:#010x}"
                );
                let magnitude = oracle & 0x7fff_ffff;
                let mantissa = magnitude % 2048;
                let bucket = magnitude / 2048;
                let rounded = 2048
                    * (bucket + u32::from(mantissa > 1024 || mantissa == 1024 && bucket % 2 == 1));
                let reduced =
                    if (0x80_0000..0x7f80_0000).contains(&magnitude) && rounded < 0x7f80_0000 {
                        (oracle & 0x8000_0000) | rounded
                    } else {
                        oracle
                    };
                assert_eq!(
                    approximation(op, bits.into()),
                    reduced.into(),
                    "{op:?} reduced input {bits:#010x}"
                );
            }
        }
        println!("V1_APPROXIMATION_MPFR cases={}", bytes / 16);
    }

    #[test]
    fn approximation_agrees_with_reduced_precision_oracle_at_edges() {
        for (input, reciprocal, root, exponential) in [
            (0x0000_0000, 0x7f80_0000, 0x7f80_0000, 0x3f80_0000),
            (0x8000_0000, 0xff80_0000, 0xff80_0000, 0x3f80_0000),
            (0x3f00_0000, 0x4000_0000, 0x3fb5_0800, 0x3fb5_0800),
            (0xbf80_0000, 0xbf80_0000, 0x7fc0_0000, 0x3f00_0000),
            (0x7f80_0000, 0x0, 0x0, 0x7f80_0000),
            (0xff80_0000, 0x8000_0000, 0x7fc0_0000, 0x0),
            (0x7f80_0001, 0x7fc0_0000, 0x7fc0_0000, 0x7fc0_0000),
        ] {
            assert_eq!(approximation(Opcode::Vrcp, input), reciprocal);
            assert_eq!(approximation(Opcode::Vrsq, input), root);
            assert_eq!(approximation(Opcode::Vexp2, input), exponential);
        }
        assert_eq!(
            approximation(Opcode::Vexp2, u64::from((-150.0f32).to_bits())),
            0
        );
        assert_eq!(
            approximation(Opcode::Vexp2, u64::from((-149.0f32).to_bits())),
            1
        );
    }
}
