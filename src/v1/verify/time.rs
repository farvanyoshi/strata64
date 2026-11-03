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
    pub fn entails(self, b: Self) -> bool {
        self.lo >= b.lo && self.hi <= b.hi && self.residues & !b.residues == 0
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
