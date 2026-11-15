//! Slow exp2 interval refinement. A dyadic fraction selects repeated roots of
//! two. Integer square roots and products round outward at every step.
#[derive(Clone)]
struct Endpoint(Vec<u32>);

impl Endpoint {
    fn zero(precision: usize) -> Self {
        Self(vec![0; precision / 32 + 1])
    }

    fn one(precision: usize) -> Self {
        let mut value = Self::zero(precision);
        value.0[precision / 32] = 1;
        value
    }

    fn bit(&self, n: usize) -> u32 {
        self.0.get(n / 32).map_or(0, |word| (word >> (n % 32)) & 1)
    }

    fn shift_in(&mut self, shift: u32, bits: u32) {
        let mut carry = bits;
        for word in &mut self.0 {
            let next = *word >> (32 - shift);
            *word = (*word << shift) | carry;
            carry = next;
        }
        debug_assert_eq!(carry, 0);
    }

    fn round_up(&mut self) {
        for word in &mut self.0 {
            let (sum, carry) = word.overflowing_add(1);
            *word = sum;
            if !carry {
                return;
            }
        }
        unreachable!("fixed-point integer part overflow");
    }

    fn subtract(&mut self, rhs: &Self) {
        let mut borrow = false;
        for (a, &b) in self.0.iter_mut().zip(&rhs.0) {
            (*a, borrow) = a.borrowing_sub(b, borrow);
        }
        debug_assert!(!borrow);
    }

    fn sqrt(&self, precision: usize, up: bool) -> Self {
        // Restoring square root of the integer (endpoint << precision).
        // Each pair of radicand bits produces one root bit. Neither rounding
        // direction uses a floating-point approximation.
        let mut root = Self::zero(precision);
        let mut remainder = Self::zero(precision);
        for pair in (0..=precision + 1).rev() {
            let bit = |n: usize| n.checked_sub(precision).map_or(0, |n| self.bit(n));
            remainder.shift_in(2, bit(2 * pair) | (bit(2 * pair + 1) << 1));
            let mut trial = root.clone();
            trial.shift_in(2, 1);
            if remainder.0.iter().rev().ge(trial.0.iter().rev()) {
                remainder.subtract(&trial);
                root.shift_in(1, 1);
            } else {
                root.shift_in(1, 0);
            }
        }
        if up && remainder.0.iter().any(|&w| w != 0) {
            root.round_up();
        }
        root
    }

    fn times(&self, rhs: &Self, precision: usize, up: bool) -> Self {
        let words = self.0.len();
        let mut full = vec![0; 2 * words];
        for (i, &a) in self.0.iter().enumerate() {
            let mut carry = 0;
            for (j, &b) in rhs.0.iter().enumerate() {
                let sum = u64::from(a) * u64::from(b) + u64::from(full[i + j]) + carry;
                full[i + j] = sum as u32;
                carry = sum >> 32;
            }
            full[i + words] = carry as u32;
        }
        let start = precision / 32;
        let mut result = Self(full[start..start + words].to_vec());
        debug_assert_eq!(full[full.len() - 1], 0);
        if up && full[..start].iter().any(|&w| w != 0) {
            result.round_up();
        }
        result
    }

    fn pack(&self, precision: usize, exponent: i32) -> u64 {
        let retained = if exponent < -126 { exponent + 149 } else { 23 };
        let shift = (precision as i32 - retained) as usize;
        let significand = (0..25)
            .rev()
            .fold(0u64, |n, bit| (n << 1) | u64::from(self.bit(shift + bit)));
        let tie_bit = self.bit(shift - 1) != 0;
        let sticky = (0..shift - 1).any(|bit| self.bit(bit) != 0);
        let rounded = significand + u64::from(tie_bit && (sticky || significand & 1 != 0));
        if exponent < -126 {
            rounded
        } else {
            (((exponent + 126) as u64) << 23) + rounded
        }
    }
}

pub(super) fn refine(negative: bool, mantissa: u128, power: i32, floor: i32) -> u64 {
    let fractional_bits = (-power).max(0) as u32;
    let denominator_mask = (1u128.checked_shl(fractional_bits).unwrap_or(0)).wrapping_sub(1);
    let remainder = mantissa & denominator_mask;
    debug_assert_ne!(remainder, 0);
    let fraction = |n| {
        if negative {
            (remainder - 1).checked_shr(n).unwrap_or(0) & 1 == 0
        } else {
            remainder.checked_shr(n).unwrap_or(0) & 1 != 0
        }
    };
    let mut precision = 96;
    loop {
        let endpoint = |up| {
            let mut value = Endpoint::one(precision);
            let mut factor = value.clone();
            factor.0[precision / 32] = 2;
            for bit in (0..fractional_bits).rev() {
                factor = factor.sqrt(precision, up);
                if fraction(bit) {
                    value = value.times(&factor, precision, up);
                }
            }
            value.pack(precision, floor)
        };
        let lo = endpoint(false);
        if lo == endpoint(true) {
            return lo;
        }
        // A noninteger dyadic exponent gives an irrational result. No
        // binary32 midpoint is irrational, so the narrowing interval will
        // eventually lie on one side. The fast path handles integer ties.
        precision *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp2_refinement_has_independent_exact_rounding_witnesses() {
        let precision = 96;
        let scale = Endpoint::one(precision);
        let mut square = scale.clone();
        square.0[precision / 32] = 4;
        assert_eq!(
            square.sqrt(precision, false).0,
            square.sqrt(precision, true).0
        );
        assert_eq!(
            square.sqrt(precision, true).pack(precision, 0),
            2.0f32.to_bits().into()
        );
        // Each half-integer exponent reduces to an exact dyadic multiple of
        // sqrt(2). Rounding the entire subnormal range this way also tests
        // the -150 first-ulp transition and the carry into the normal range.
        for floor in -150..128 {
            let expected = ((2.0f64).sqrt() * 2.0f64.powi(floor)) as f32;
            let negative = floor < 0;
            let twice_input = if negative {
                -(2 * floor + 1)
            } else {
                2 * floor + 1
            };
            assert_eq!(
                refine(negative, twice_input as u128, -1, floor),
                u64::from(expected.to_bits()),
                "half integer with floor {floor}"
            );
        }
        // Nonrepresentable changes caused by the smallest positive and
        // negative binary32 subnormals round to one.
        assert_eq!(refine(false, 1, -149, 0), 0x3f80_0000);
        assert_eq!(refine(true, 1, -149, -1), 0x3f80_0000);
    }
}
