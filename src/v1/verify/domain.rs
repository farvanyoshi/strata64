//! Small bit-vector domain. Congruences are anchored at `min`, never at zero.
//! Loss of precision is allowed; excluding a concrete wrapping result is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WordRange {
    min: u64,
    max: u64,
    stride: u64,
}
pub(crate) fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
impl WordRange {
    pub const TOP: Self = Self {
        min: 0,
        max: u64::MAX,
        stride: 1,
    };
    pub const fn constant(n: u64) -> Self {
        Self {
            min: n,
            max: n,
            stride: 1,
        }
    }
    pub fn new(min: u64, max: u64, stride: u64) -> Option<Self> {
        if min > max || stride == 0 {
            return None;
        }
        let max = max - (max - min) % stride;
        Some(Self {
            min,
            max,
            stride: if min == max { 1 } else { stride },
        })
    }
    pub fn min(self) -> u64 {
        self.min
    }
    pub fn max(self) -> u64 {
        self.max
    }
    pub fn stride(self) -> u64 {
        self.stride
    }
    pub fn singleton(self) -> Option<u64> {
        (self.min == self.max).then_some(self.min)
    }
    pub fn contains(self, n: u64) -> bool {
        n >= self.min && n <= self.max && (n - self.min).is_multiple_of(self.stride)
    }
    pub fn entails(self, other: Self) -> bool {
        self.min >= other.min
            && self.max <= other.max
            && (self.min - other.min).is_multiple_of(other.stride)
            && (self.min == self.max || self.stride.is_multiple_of(other.stride))
    }
    pub fn join(self, other: Self) -> Self {
        if self == other {
            return self;
        }
        let a = if self.min == self.max { 0 } else { self.stride };
        let b = if other.min == other.max {
            0
        } else {
            other.stride
        };
        Self::new(
            self.min.min(other.min),
            self.max.max(other.max),
            gcd(gcd(a, b), self.min.abs_diff(other.min)).max(1),
        )
        .unwrap()
    }
    pub fn widen(self, other: Self) -> Self {
        let joined = self.join(other);
        // Use the joined congruence and keep its residue if the lower bound moves.
        Self::new(
            if other.min < self.min {
                joined.min % joined.stride
            } else {
                joined.min
            },
            if other.max > self.max {
                u64::MAX
            } else {
                joined.max
            },
            joined.stride,
        )
        .unwrap()
    }
    pub fn intersect(self, min: u64, max: u64) -> Option<Self> {
        let lo = self.min.max(min);
        let hi = self.max.min(max);
        if lo > hi {
            return None;
        }
        let remainder = (lo - self.min) % self.stride;
        let lo = if remainder == 0 {
            lo
        } else {
            lo.checked_add(self.stride - remainder)?
        };
        Self::new(lo, hi, self.stride)
    }
    pub fn wrapping_add(self, b: Self) -> Self {
        if let (Some(a), Some(b)) = (self.singleton(), b.singleton()) {
            return Self::constant(a.wrapping_add(b));
        }
        if let (Some(lo), Some(hi)) = (self.min.checked_add(b.min), self.max.checked_add(b.max)) {
            let s = gcd(
                if self.min == self.max { 0 } else { self.stride },
                if b.min == b.max { 0 } else { b.stride },
            )
            .max(1);
            return Self::new(lo, hi, s).unwrap();
        }
        Self::TOP
    }
    pub fn wrapping_sub(self, b: Self) -> Self {
        if let (Some(a), Some(b)) = (self.singleton(), b.singleton()) {
            return Self::constant(a.wrapping_sub(b));
        }
        if self.min >= b.max {
            let s = gcd(
                if self.min == self.max { 0 } else { self.stride },
                if b.min == b.max { 0 } else { b.stride },
            )
            .max(1);
            return Self::new(self.min - b.max, self.max - b.min, s).unwrap();
        }
        Self::TOP
    }
    pub fn wrapping_mul(self, b: Self) -> Self {
        if let (Some(a), Some(b)) = (self.singleton(), b.singleton()) {
            return Self::constant(a.wrapping_mul(b));
        }
        if let (Some(lo), Some(hi)) = (self.min.checked_mul(b.min), self.max.checked_mul(b.max)) {
            let sa = if self.singleton().is_some() {
                0
            } else {
                self.stride
            };
            let sb = if b.singleton().is_some() { 0 } else { b.stride };
            let stride = sa
                .checked_mul(b.min)
                .zip(sb.checked_mul(self.min))
                .zip(sa.checked_mul(sb))
                .map(|((a, b), c)| gcd(gcd(a, b), c).max(1))
                .unwrap_or(1);
            return Self::new(lo, hi, stride).unwrap();
        }
        Self::TOP
    }
    pub fn bit_and(self, b: Self) -> Self {
        if let (Some(a), Some(b)) = (self.singleton(), b.singleton()) {
            return Self::constant(a & b);
        }
        // A congruence fixes its low trailing-zero(stride) bits even when the
        // upper bits (for example an external generation) are unknown.
        for (range, mask) in [(self, b), (b, self)] {
            if let Some(mask) = mask.singleton() {
                let fixed = (1u64 << range.stride.trailing_zeros()) - 1;
                if mask & !fixed == 0 {
                    return Self::constant(range.min & mask);
                }
                // Masking can add fixed zero bits below its first set bit.
                let stride = 1_u64 << (range.stride.trailing_zeros().max(mask.trailing_zeros()));
                return Self::new((range.min & mask) % stride, mask.min(range.max), stride)
                    .unwrap();
            }
        }
        Self::new(0, self.max.min(b.max), 1).unwrap()
    }
    pub fn wrapping_shl(self, count: u64) -> Self {
        let scale = 1_u64 << (count & 63);
        let scaled = self.wrapping_mul(Self::constant(scale));
        if scaled == Self::TOP {
            // Wrapping can widen the bounds but cannot set the vacated bits.
            Self::new(0, u64::MAX, scale).unwrap()
        } else {
            scaled
        }
    }
    pub fn bit_or(self, other: Self) -> Self {
        if let (Some(a), Some(b)) = (self.singleton(), other.singleton()) {
            return Self::constant(a | b);
        }
        for (range, mask) in [(self, other), (other, self)] {
            if let Some(mask) = mask.singleton() {
                let fixed = (1_u64 << range.stride.trailing_zeros()) - 1;
                if mask & !fixed == 0 {
                    return range.wrapping_add(Self::constant(mask & !range.min));
                }
            }
        }
        // Setting bits cannot decrease either operand or exceed their sum.
        Self::new(
            self.min.max(other.min),
            self.max.saturating_add(other.max),
            1,
        )
        .unwrap()
    }
    /// Exact signed interpretation only when the unsigned interval stays on one side of 2^63.
    pub fn signed(self) -> Option<(i64, i64)> {
        ((self.min >> 63) == (self.max >> 63)).then_some((self.min as i64, self.max as i64))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shifted_and_or_ranges_cover_every_reduced_value_and_wrap() {
        for min in [0, 1, 7, 13, u64::MAX - 100] {
            for stride in 1..=8 {
                let input = WordRange::new(min, min + 10 * stride, stride).unwrap();
                for operand in [0, 1, 7, 56, 63, 64, 65, u64::MAX] {
                    let mask = WordRange::constant(operand);
                    for value in (input.min..=input.max).step_by(stride as usize) {
                        assert!(input.bit_or(mask).contains(value | operand));
                        assert!(input.bit_and(mask).contains(value & operand));
                        assert!(
                            input
                                .wrapping_shl(operand)
                                .contains(value.wrapping_shl(operand as u32))
                        );
                    }
                }
            }
        }
        let aligned = WordRange::TOP.bit_and(WordRange::constant(56));
        assert_eq!(aligned, WordRange::new(0, 56, 8).unwrap());
        let a = WordRange::new(13, 45, 8).unwrap();
        let b = WordRange::new(5, 61, 8).unwrap();
        let wider = a.widen(b);
        assert!(a.entails(wider) && b.entails(wider));
        assert_eq!((wider.min(), wider.stride()), (5, 8));
    }
    #[test]
    fn congruence_masks_preserve_known_low_bits_without_guessing_upper_bits() {
        for power in 0..=8 {
            let stride = 1 << power;
            for anchor in 0..64 {
                let range = WordRange::new(anchor, anchor + 8 * stride, stride).unwrap();
                for mask in 0..128 {
                    let result = range.bit_and(WordRange::constant(mask));
                    assert_eq!(result, WordRange::constant(mask).bit_and(range));
                    for n in 0..=8 {
                        assert!(result.contains((anchor + n * stride) & mask));
                    }
                    if mask < stride {
                        assert_eq!(result.singleton(), Some(anchor & mask));
                    }
                }
            }
        }
        let generations = WordRange::new(5, u64::MAX - 58, 64).unwrap();
        assert_eq!(
            generations.bit_and(WordRange::constant(63)),
            WordRange::constant(5)
        );
        assert!(generations.bit_and(WordRange::constant(64)).contains(0));
        assert!(generations.bit_and(WordRange::constant(64)).contains(64));
        println!("V1_MASK_ORACLE ranges=576 masks_per_range=128 concrete_results=663552");
    }
    #[test]
    fn exhaustive_small_domain_and_wrapping_boundaries() {
        let values = [
            0,
            1,
            2,
            3,
            7,
            15,
            31,
            63,
            127,
            255,
            u64::MAX - 2,
            u64::MAX - 1,
            u64::MAX,
        ];
        for &a in &values {
            for &b in &values {
                let x = WordRange::constant(a);
                let y = WordRange::constant(b);
                assert!(x.wrapping_add(y).contains(a.wrapping_add(b)));
                assert!(x.wrapping_sub(y).contains(a.wrapping_sub(b)));
                assert!(x.wrapping_mul(y).contains(a.wrapping_mul(b)));
                assert!(x.join(y).contains(a) && x.join(y).contains(b));
            }
        }
        for lo in 0..12 {
            for hi in lo..16 {
                for stride in 1..5 {
                    let x = WordRange::new(lo, hi, stride).unwrap();
                    for lo2 in 0..8 {
                        for hi2 in lo2..10 {
                            let y = WordRange::new(lo2, hi2, 1).unwrap();
                            for a in lo..=hi {
                                if !x.contains(a) {
                                    continue;
                                }
                                for b in lo2..=hi2 {
                                    assert!(x.wrapping_add(y).contains(a.wrapping_add(b)));
                                    assert!(x.wrapping_sub(y).contains(a.wrapping_sub(b)));
                                    assert!(x.wrapping_mul(y).contains(a.wrapping_mul(b)));
                                    assert!(x.bit_and(y).contains(a & b));
                                    assert!(x.join(y).contains(a));
                                    assert!(x.widen(y).contains(b));
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(
            WordRange::new(u64::MAX - 3, u64::MAX, 1)
                .unwrap()
                .wrapping_add(WordRange::new(0, 2, 1).unwrap()),
            WordRange::TOP
        );
        assert_eq!(
            WordRange::new(2, 8, 3).unwrap().intersect(3, 7),
            Some(WordRange::constant(5))
        );
        assert!(
            !WordRange::new(0, 10, 2)
                .unwrap()
                .entails(WordRange::new(1, 11, 2).unwrap())
        );
    }
}
