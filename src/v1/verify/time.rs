//! Finite relative-time domain. Far intervals widen; scheduling phase stays explicit.
use super::{VerificationResult as Result, model::error};
pub(crate) const HORIZON: u64 = 17;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Countdown {
    pub lo: u64,
    pub hi: u64,
    pub residues: u64,
}
impl Countdown {
    pub fn exact(n: u64) -> Self {
        Self {
            lo: n,
            hi: n,
            residues: 1 << (n % 64),
        }
    }
    pub fn from_range(range: super::domain::WordRange) -> Self {
        let mut residues = 0;
        let count = (range.max() - range.min()) / range.stride();
        // Modulo 64 the sequence repeats within 64 terms, including large strides.
        for n in 0..=count.min(63) {
            let value = range.min() as u128 + n as u128 * range.stride() as u128;
            residues |= 1 << (value % 64);
        }
        Self {
            lo: range.min(),
            hi: range.max(),
            residues,
        }
    }
    pub fn contains(self, n: u64) -> bool {
        n >= self.lo && n <= self.hi && self.residues & (1 << (n % 64)) != 0
    }
    pub fn zero(self) -> bool {
        self.lo == 0 && self.hi == 0
    }
    pub fn tick(self) -> Self {
        if self.zero() {
            return self;
        }
        debug_assert!(self.lo > 0);
        Self {
            lo: self.lo - 1,
            hi: self.hi - 1,
            residues: self.residues.rotate_right(1),
        }
    }
    pub fn subtract(self, n: u64) -> Self {
        let mut residues = self.residues.rotate_right((n % 64) as u32);
        if self.lo <= n {
            residues |= 1;
        }
        Self {
            lo: self.lo.saturating_sub(n),
            hi: self.hi.saturating_sub(n),
            residues,
        }
    }
    pub fn split(self) -> Vec<Self> {
        let mut result: Vec<_> = (self.lo..=self.hi.min(HORIZON))
            .filter(|n| self.contains(*n))
            .map(Self::exact)
            .collect();
        if self.hi > HORIZON {
            let mut far = Self {
                lo: self.lo.max(HORIZON + 1),
                ..self
            };
            while !far.contains(far.lo) && far.lo < far.hi {
                far.lo += 1;
            }
            if far.contains(far.lo) {
                result.push(far);
            }
        }
        result
    }
    pub fn shape(self) -> u8 {
        if self.hi <= HORIZON {
            self.lo as u8
        } else {
            18
        }
    }
    /// Publication is measured in service bytes, not core cycles. Preserve its
    /// zero boundary without splitting every small byte count into a time state.
    pub fn split_publication(self) -> Vec<Self> {
        let mut parts = vec![];
        if self.contains(0) {
            parts.push(Self::exact(0));
        }
        if self.hi > 0 {
            let mut positive = Self {
                lo: self.lo.max(1),
                ..self
            };
            while positive.lo < positive.hi && !positive.contains(positive.lo) {
                positive.lo += 1;
            }
            if positive.contains(positive.lo) {
                parts.push(positive);
            }
        }
        parts
    }
    pub fn join_publication(&mut self, b: Self, widen: bool) -> Result<()> {
        if self.zero() != b.zero() {
            return Err(error(
                "publication join",
                "zero and positive service work differ",
                "partition the publication boundary",
            ));
        }
        let lo = self.lo.min(b.lo);
        self.lo = if widen && lo < self.lo { 1 } else { lo };
        self.hi = self.hi.max(b.hi);
        self.residues |= b.residues;
        while !self.contains(self.lo) && self.lo < self.hi {
            self.lo += 1;
        }
        Ok(())
    }
    pub fn join(&mut self, b: Self, widen: bool) -> Result<()> {
        if self.shape() != b.shape() {
            return Err(error(
                "time join",
                "near/far timing shapes differ",
                "partition timing states before joining",
            ));
        }
        let lo = self.lo.min(b.lo);
        let hi = self.hi.max(b.hi);
        self.lo = if widen && lo < self.lo {
            HORIZON + 1
        } else {
            lo
        };
        self.hi = if widen && hi > self.hi { u64::MAX } else { hi };
        self.residues |= b.residues;
        while !self.contains(self.lo) && self.lo < self.hi {
            self.lo += 1;
        }
        while !self.contains(self.hi) && self.hi > self.lo {
            self.hi -= 1;
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variable_durations_cover_every_concrete_size_and_residue() {
        use super::super::domain::WordRange;
        let mut cases = 0;
        for lo in [0, 1, 17, 63, 64, u64::MAX - 255] {
            for width in [0, 1, 7, 63, 127, 255] {
                for stride in [1, 2, 3, 8, 64, 65, 127] {
                    let Some(hi) = lo.checked_add(width) else {
                        continue;
                    };
                    let range = WordRange::new(lo, hi, stride).unwrap();
                    let timer = Countdown::from_range(range);
                    for offset in 0..=width {
                        let n = lo + offset;
                        if range.contains(n) {
                            assert!(timer.contains(n));
                            assert!(timer.split().iter().any(|part| part.contains(n)));
                            assert!(
                                timer
                                    .split_publication()
                                    .iter()
                                    .any(|part| part.contains(n))
                            );
                        }
                    }
                    cases += 1;
                }
            }
        }
        assert_eq!(cases, 252);
    }
    #[test]
    fn timing_widening_contains_every_concrete_delay() {
        for start in [1, 4, 17, 18, 19, 100, u64::MAX] {
            let d = Countdown::exact(start);
            assert!(d.tick().contains(start - 1));
            let split = d.split();
            assert!(split.iter().any(|d| d.contains(start)));
        }
        let mut d = Countdown::exact(100);
        d.join(Countdown::exact(96), true).unwrap();
        assert!(d.contains(96) && d.contains(100));
        assert!(!d.contains(17));
        for part in d.tick().split() {
            assert!(part.lo >= 17);
        }
    }
}
