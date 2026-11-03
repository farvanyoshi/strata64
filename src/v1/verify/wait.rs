//! Wait timing facts shared by entry analysis. No external command is reissued
//! and no result/tag is consumed by this state machine.
use super::{VerificationResult as Result, model::error};
use crate::v1::deployment::Deployment;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitClass {
    Async,
    Dma,
    Mailbox,
    Fence,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    Success,
    ExternalError,
    Deadline,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuspendedWait {
    class: WaitClass,
    start: u128,
    deadline: Option<u128>,
    observed: u128,
    response: Option<(u128, WaitOutcome)>,
    latched: Option<WaitOutcome>,
}
impl SuspendedWait {
    pub fn start(class: WaitClass, cycle: u128, d: &Deployment) -> Result<Self> {
        let deadline = if d.mode() & 1 != 0 {
            Some(
                cycle
                    .checked_add(d.waits()[class as usize] as u128)
                    .ok_or_else(|| {
                        error(
                            "wait time",
                            "conceptual deadline overflow",
                            "reject the analysis state",
                        )
                    })?,
            )
        } else {
            None
        };
        Ok(Self {
            class,
            start: cycle,
            deadline,
            observed: cycle,
            response: None,
            latched: None,
        })
    }
    pub fn class(&self) -> WaitClass {
        self.class
    }
    pub fn start_cycle(&self) -> u128 {
        self.start
    }
    pub fn deadline(&self) -> Option<u128> {
        self.deadline
    }
    pub fn latched(&self) -> Option<WaitOutcome> {
        self.latched
    }
    /// The caller supplies all eligible external events before sampling this boundary.
    /// Publication-service completion, not merely response arrival, is the event time.
    pub fn observe(&mut self, boundary: u128, response: Option<(u128, WaitOutcome)>) -> Result<()> {
        if boundary < self.observed {
            return Err(error(
                "wait time",
                "boundary moves backward",
                "preserve conceptual cycle order",
            ));
        }
        if let Some((at, outcome)) = response {
            if at <= self.start
                || at > boundary
                || outcome == WaitOutcome::Deadline
                || self.response.is_some()
                || self.latched.is_some()
            {
                return Err(error(
                    "wait response",
                    "stale,duplicate,future or fabricated deadline response",
                    "supply the one eligible completion before boundary sampling",
                ));
            }
            // Events for an earlier already-observed boundary cannot be inserted retroactively.
            if at <= self.observed {
                return Err(error(
                    "wait response",
                    "completion arrived after its boundary was checked",
                    "replay external events in architectural boundary order",
                ));
            }
            self.response = Some((at, outcome));
        }
        self.observed = boundary;
        if self.latched.is_none() {
            if let Some(deadline) = self.deadline {
                if boundary >= deadline {
                    self.latched = Some(match self.response {
                        Some((at, outcome)) if at <= deadline => outcome,
                        _ => WaitOutcome::Deadline,
                    });
                }
            } else if let Some((at, outcome)) = self.response
                && boundary >= at
            {
                self.latched = Some(outcome);
            }
        }
        Ok(())
    }
    /// Re-entry preserves the original deadline. Even an already-latched success
    /// requires the explicitly defined one-cycle retry/publication overhead.
    pub fn remaining_retry_cycles(&self) -> Option<u128> {
        match self.latched {
            Some(WaitOutcome::Success) => Some(
                self.deadline
                    .unwrap_or(self.observed)
                    .saturating_sub(self.observed)
                    .max(1),
            ),
            Some(_) => None,
            None => self
                .deadline
                .map(|d| d.saturating_sub(self.observed).max(1)),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::v1::{
        metadata::{Json, parse_json},
        profile::MachineProfile,
    };
    fn deployment(timed: bool) -> Deployment {
        let p = MachineProfile::reference();
        let mut j=parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[5,7,9,11]}"#).unwrap();
        if timed && let Json::Object(m) = &mut j {
            m.insert("mode".into(), Json::Number(1));
        }
        Deployment::parse(&j.canonical(), &p).unwrap()
    }
    #[test]
    fn timed_early_exact_and_late_completions() {
        for at in [11, 14, 15] {
            let mut w = SuspendedWait::start(WaitClass::Async, 10, &deployment(true)).unwrap();
            w.observe(at, Some((at, WaitOutcome::Success))).unwrap();
            if at < 15 {
                assert_eq!(w.latched(), None);
            }
            w.observe(15, None).unwrap();
            assert_eq!(w.latched(), Some(WaitOutcome::Success));
            w.observe(30, None).unwrap();
            assert_eq!(w.deadline(), Some(15));
            assert_eq!(w.remaining_retry_cycles(), Some(1));
        }
        let mut w = SuspendedWait::start(WaitClass::Async, 10, &deployment(true)).unwrap();
        w.observe(15, None).unwrap();
        assert_eq!(w.latched(), Some(WaitOutcome::Deadline));
        assert_eq!(w.remaining_retry_cycles(), None);
        assert!(w.observe(16, Some((14, WaitOutcome::Success))).is_err());
    }
    #[test]
    fn functional_errors_and_clock_forgery() {
        let mut w = SuspendedWait::start(WaitClass::Dma, 10, &deployment(false)).unwrap();
        assert_eq!(w.deadline(), None);
        w.observe(11, None).unwrap();
        assert!(w.observe(10, None).is_err());
        assert!(w.observe(12, Some((13, WaitOutcome::Success))).is_err());
        w.observe(12, Some((12, WaitOutcome::ExternalError)))
            .unwrap();
        assert_eq!(w.remaining_retry_cycles(), None);
        assert!(w.observe(13, Some((13, WaitOutcome::Success))).is_err());
    }
}
