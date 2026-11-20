//! Correctly rounded binary32 exp2 using outward-rounded integer intervals.
//! No host transcendental result participates in rounding.
use std::sync::OnceLock;

/// Unsigned fixed point, with the last word holding the integer part.
#[derive(Clone)]
struct Fixed(Vec<u64>);

impl Fixed {
    fn one(precision: usize) -> Self {
        let mut words = vec![0; precision + 1];
        words[precision] = 1;
        Self(words)
    }

    fn add(&mut self, rhs: &Self) {
        let mut carry = false;
        for (word, &rhs) in self.0.iter_mut().zip(&rhs.0) {
            (*word, carry) = word.carrying_add(rhs, carry);
        }
        debug_assert!(!carry);
    }

    fn add_ulp(&mut self, ulps: u64) {
        let mut carry = ulps;
        for word in &mut self.0 {
            let (sum, overflow) = word.overflowing_add(carry);
            *word = sum;
            if !overflow {
                break;
            }
            carry = 1;
        }
    }

    fn subtract(&mut self, rhs: &Self) {
        let mut borrow = false;
        for (word, &rhs) in self.0.iter_mut().zip(&rhs.0) {
            (*word, borrow) = word.borrowing_sub(rhs, borrow);
        }
        debug_assert!(!borrow);
    }

    fn divide(&self, divisor: u64, up: bool) -> Self {
        let mut quotient = self.clone();
        let mut carry = 0;
        for word in quotient.0.iter_mut().rev() {
            let numerator = (carry << 64) | u128::from(*word);
            let divisor = u128::from(divisor);
            *word = (numerator / divisor) as u64;
            carry = numerator % divisor;
        }
        if up && carry != 0 {
            quotient.add_ulp(1);
        }
        quotient
    }

    fn multiply(&self, rhs: &Self, up: bool) -> Self {
        let n = self.0.len();
        let mut product = vec![0u64; 2 * n];
        for (i, &a) in self.0.iter().enumerate() {
            let mut carry = 0;
            for (j, &b) in rhs.0.iter().enumerate() {
                let sum = u128::from(a) * u128::from(b) + u128::from(product[i + j]) + carry;
                product[i + j] = sum as u64;
                carry = sum >> 64;
            }
            product[i + n] = carry as u64;
        }
        let mut result = Self(product[n - 1..2 * n - 1].to_vec());
        debug_assert_eq!(product[2 * n - 1], 0);
        if up && product[..n - 1].iter().any(|&w| w != 0) {
            result.add_ulp(1);
        }
        result
    }

    fn one_ulp_or_less(&self) -> bool {
        self.0[0] <= 1 && self.0[1..].iter().all(|&w| w == 0)
    }

    fn round_shift(&self, shift: usize) -> u64 {
        let at = shift / 64;
        let offset = shift % 64;
        let mut truncated = self.0[at] >> offset;
        if offset != 0 {
            truncated |= self.0.get(at + 1).copied().unwrap_or(0) << (64 - offset);
        }
        let round_word = (shift - 1) / 64;
        let round_mask = 1u64 << ((shift - 1) % 64);
        let round = self.0[round_word] & round_mask != 0;
        let sticky = self.0[round_word] & (round_mask - 1) != 0
            || self.0[..round_word].iter().any(|&word| word != 0);
        truncated + u64::from(round && (sticky || truncated & 1 != 0))
    }
}

/// ln(2) = 2 * atanh(1/3). After one additional division by nine the
/// omitted positive tail is bounded by 2 * (1 ULP) * 9/8.
fn ln2(precision: usize, up: bool) -> Fixed {
    let mut power = Fixed::one(precision).divide(3, up);
    let mut sum = Fixed(vec![0; precision + 1]);
    let mut odd = 1;
    loop {
        let term = power.divide(odd, up);
        sum.add(&term);
        sum.add(&term);
        power = power.divide(9, up);
        if power.one_ulp_or_less() {
            if up {
                sum.add_ulp(3);
            }
            return sum;
        }
        odd += 2;
    }
}

fn exp(x: &Fixed, up: bool) -> Fixed {
    let mut term = Fixed::one(x.0.len() - 1);
    let mut sum = term.clone();
    let mut n = 1;
    loop {
        term = term.multiply(x, up).divide(n, up);
        sum.add(&term);
        if term.one_ulp_or_less() {
            // For x < 1 the remaining positive terms sum to at most one
            // ULP, even at n=1, by the ratio bound 1/(n+1).
            if up {
                sum.add_ulp(1);
            }
            return sum;
        }
        n += 1;
    }
}

fn fractional_part(bits: u32, precision: usize) -> Fixed {
    let exponent = ((bits >> 23) & 255) as i32;
    let fraction = bits & 0x7f_ffff;
    let (significand, scale) = if exponent == 0 {
        (fraction, 149)
    } else {
        (fraction | (1 << 23), 150 - exponent)
    };
    let mut value = Fixed(vec![0; precision + 1]);
    if scale <= 0 {
        return value;
    }
    let numerator = significand & (u32::MAX >> (32 - scale.min(32)));
    if numerator == 0 {
        return value;
    }
    let shift = precision * 64 - scale as usize;
    let word = shift / 64;
    let part = (numerator as u128) << (shift % 64);
    value.0[word] = part as u64;
    value.0[word + 1] = (part >> 64) as u64;
    if bits >> 31 != 0 {
        let mut one = Fixed::one(precision);
        one.subtract(&value);
        one
    } else {
        value
    }
}

pub(super) fn round(bits: u64) -> u64 {
    let bits = bits as u32;
    let negative = bits >> 31 != 0;
    let magnitude = bits & 0x7fff_ffff;
    if magnitude > 0x7f80_0000 {
        return 0x7fc0_0000;
    }
    if !negative && magnitude >= 0x4300_0000 {
        return 0x7f80_0000; // x >= 128
    }
    if negative && magnitude >= 0x4316_0000 {
        return 0; // x <= -150
    }
    // For |x| <= 2^-26 the derivative of 2^x is less than one,
    // so the exact result is strictly inside both rounding midpoints at 1.
    if magnitude <= 0x3280_0000 {
        return 0x3f80_0000;
    }
    let shift = 150 - (magnitude >> 23);
    let significand = (magnitude & 0x7f_ffff) | if magnitude >= 0x80_0000 { 1 << 23 } else { 0 };
    let whole = significand.checked_shr(shift).unwrap_or(0) as i32;
    let fractional = significand != (whole as u32).checked_shl(shift).unwrap_or(0);
    let integer = if negative {
        -whole - i32::from(fractional)
    } else {
        whole
    };
    if !fractional {
        if integer < -126 {
            return 1 << (integer + 149);
        }
        return ((integer + 127) as u64) << 23;
    }

    const INITIAL: usize = 3;
    static LN2: OnceLock<[Fixed; 2]> = OnceLock::new();
    let first = LN2.get_or_init(|| [ln2(INITIAL, false), ln2(INITIAL, true)]);
    let mut precision = INITIAL;
    loop {
        let fraction = fractional_part(bits, precision);
        let round_at = |ln: &Fixed, up| {
            let mut significand = exp(&fraction.multiply(ln, up), up);
            // Since the exact value is < 2, this also tightens the upper
            // interval at the last possible carry.
            if significand.0[precision] >= 2 {
                significand = Fixed::one(precision);
                significand.0[precision] = 2;
            }
            let bits = precision * 64;
            if integer < -126 {
                return significand.round_shift((bits as i32 - (integer + 149)) as usize);
            }
            let value = significand.round_shift(bits - 23);
            (((integer + 127) as u64) << 23) + value - (1 << 23)
        };
        let (lo, hi) = if precision == INITIAL {
            (round_at(&first[0], false), round_at(&first[1], true))
        } else {
            (
                round_at(&ln2(precision, false), false),
                round_at(&ln2(precision, true), true),
            )
        };
        if lo == hi {
            return lo;
        }
        // Noninteger binary32 input is dyadic, so its power of two is
        // irrational and cannot equal a dyadic rounding midpoint.
        precision *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp2_rounds_normal_subnormal_and_overflow_edges() {
        for (input, expected) in [
            (0.0f32, 0x3f80_0000),
            (-0.0, 0x3f80_0000),
            (0.5, 0x3fb5_04f3),
            (-0.5, 0x3f35_04f3),
            (1.5, 0x4035_04f3),
            (-1.5, 0x3eb5_04f3),
            (-149.5, 1),
            (-150.0, 0),
            (-149.0, 1),
            (127.0, 0x7f00_0000),
            (128.0, 0x7f80_0000),
            (f32::INFINITY, 0x7f80_0000),
            (f32::NEG_INFINITY, 0),
            (f32::from_bits(1), 0x3f80_0000),
            (f32::from_bits(0x8000_0001), 0x3f80_0000),
        ] {
            assert_eq!(round(u64::from(input.to_bits())), expected, "{input}");
        }
    }

    #[test]
    fn fixed_interval_exponential_matches_seeded_wide_oracle() {
        // Exact binary32 input, sampled through the binary64 library as an
        // independent oracle. Exclude results close to binary32 midpoints.
        let mut state = 0x9e37_79b9u32;
        let mut checked = 0;
        for _ in 0..1500 {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let x = (state as i32 as f32) * (144.0 / 2147483648.0) - 10.0;
            let y = f64::from(x).exp2();
            let rounded = y as f32;
            if !rounded.is_finite() {
                continue;
            }
            let nearest = f64::from(rounded);
            let next = if y >= nearest {
                f32::from_bits(rounded.to_bits() + 1)
            } else {
                f32::from_bits(rounded.to_bits() - 1)
            };
            if (y - (nearest + f64::from(next)) * 0.5).abs() <= y * 1e-14 {
                continue;
            }
            assert_eq!(
                round(u64::from(x.to_bits())),
                u64::from(rounded.to_bits()),
                "{x}"
            );
            checked += 1;
        }
        assert!(checked >= 1200);
    }
}
