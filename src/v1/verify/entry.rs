//! Common entry-fact derivation. These are analysis proposals, never execution approval.
//! Handler instruction analysis and runtime repaired-state validation remain separate.
use super::{
    VerificationResult as Result,
    model::{State, Value, error},
};
use crate::v1::{
    deployment::{ContextId, Deployment, RangeKind},
    diagnostic::Cause,
    profile::MachineProfile,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Bootstrap,
    ControlFlow,
    HandlerAfterDrain,
    Retry,
    AlternateQuiet,
}
/// Opaque derived entry facts. No public constructor accepts asserted register facts.
#[derive(Clone, Debug)]
pub struct EntryFacts {
    kind: EntryKind,
    context: ContextId,
    pc: usize,
    bank: State,
    deployment: [u8; 32],
    profile: [u8; 32],
    suspended: Option<Box<Suspended>>,
    wait: Option<super::wait::SuspendedWait>,
}
#[derive(Clone, Debug)]
struct Suspended {
    pc: usize,
    bank: State,
    cause: Cause,
    drain: u8,
    wait: Option<super::wait::SuspendedWait>,
}
impl EntryFacts {
    pub fn bootstrap(context: ContextId, d: &Deployment, p: &MachineProfile) -> Result<Self> {
        let entry = d
            .entries()
            .iter()
            .find(|e| e.context == context)
            .ok_or_else(|| {
                error(
                    "entry context",
                    "context is not enabled",
                    "use a declared deployment bootstrap",
                )
            })?;
        Ok(Self {
            kind: EntryKind::Bootstrap,
            context,
            pc: entry.pc,
            bank: State::reset(true),
            deployment: d.hash(),
            profile: p.hash(),
            suspended: None,
            wait: None,
        })
    }
    pub fn successors(
        &self,
        program: &crate::v1::structure::ProgramStructure,
        proofs: &crate::v1::deployment::ProofInputs,
        d: &Deployment,
        p: &MachineProfile,
    ) -> Result<Vec<Self>> {
        self.bindings(d, p)?;
        if self.wait.is_some() {
            return Err(error(
                "wait entry",
                "suspended wait cannot be replaced by a fresh instruction issue",
                "complete or recover the original wait through its checked contract",
            ));
        }
        proofs
            .validate_locations(program)
            .map_err(|e| error("entry proofs", &e, "use proofs for this decoded program"))?;
        let bundle = program.bundles().get(&self.pc).ok_or_else(|| {
            error(
                "entry target",
                "entry PC is not a bundle start",
                "validate the control target against final bytes",
            )
        })?;
        let env = super::memory::Environment {
            context: self.context,
            deployment: d,
            profile: p,
            proofs,
        };
        let (edges, _) = super::transfer::step(bundle, &self.bank, program, &env)?;
        Ok(edges
            .into_iter()
            .map(|e| self.successor(e.pc, e.state))
            .collect())
    }
    pub fn begin_wait(
        &self,
        program: &crate::v1::structure::ProgramStructure,
        cycle: u128,
        d: &Deployment,
        p: &MachineProfile,
    ) -> Result<Self> {
        self.bindings(d, p)?;
        if !self.bank.stores.is_empty() || self.bank.commit_remaining != 0 {
            return Err(error(
                "wait epoch",
                "memory wait occurs during an open epoch or commit",
                "close the epoch and finish publication before waiting",
            ));
        }
        if self.bank.handler || self.wait.is_some() {
            return Err(error(
                "wait entry",
                "handler/nested wait entry is forbidden",
                "use the suspended original wait",
            ));
        }
        let b = program.bundles().get(&self.pc).ok_or_else(|| {
            error(
                "wait entry",
                "wait PC is not a bundle start",
                "use a decoded wait",
            )
        })?;
        use super::wait::WaitClass;
        use crate::v1::{Access, Opcode};
        let i = &b.instructions[0];
        let class = match i.opcode {
            Opcode::LdgWait if self.bank.tags[i.ra as usize].is_some() => WaitClass::Async,
            Opcode::DmaWait if self.bank.dma[i.rd as usize].is_some() => WaitClass::Dma,
            Opcode::Fence => WaitClass::Fence,
            Opcode::MboxRecv => WaitClass::Mailbox,
            _ => {
                return Err(error(
                    "wait entry",
                    "PC is not a wait with its required live tag",
                    "reserve the request before beginning its wait",
                ));
            }
        };
        if b.instructions.len() != 1 || i.guard != 0 {
            return Err(error(
                "wait entry",
                "wait must be standalone and unguarded",
                "use the architectural wait form",
            ));
        }
        for a in i.accesses() {
            let r = match a {
                Access::Read(r) => r,
                Access::Write(w) => w.register,
            }
            .physical(self.bank.rrb);
            if self.bank.ready.contains_key(&r) {
                return Err(error(
                    "wait readiness",
                    "wait operand/destination is pending",
                    "complete the earlier write before beginning the wait",
                ));
            }
        }
        let mut next = self.clone();
        next.kind = EntryKind::ControlFlow;
        next.wait = Some(super::wait::SuspendedWait::start(class, cycle, d)?);
        Ok(next)
    }
    pub fn wait(&self) -> Option<&super::wait::SuspendedWait> {
        self.wait
            .as_ref()
            .or_else(|| self.suspended.as_ref().and_then(|s| s.wait.as_ref()))
    }
    pub fn observe_wait(
        &mut self,
        boundary: u128,
        response: Option<(u128, super::wait::WaitOutcome)>,
    ) -> Result<()> {
        let wait = if let Some(w) = self.wait.as_mut() {
            w
        } else {
            self.suspended
                .as_mut()
                .and_then(|s| s.wait.as_mut())
                .ok_or_else(|| {
                    error(
                        "wait entry",
                        "there is no original wait",
                        "begin a decoded wait before observing completion",
                    )
                })?
        };
        wait.observe(boundary, response)
    }
    pub fn kind(&self) -> EntryKind {
        self.kind
    }
    pub fn context(&self) -> ContextId {
        self.context
    }
    pub fn pc(&self) -> usize {
        self.pc
    }
    pub fn is_handler(&self) -> bool {
        self.bank.handler
    }
    pub fn suspended_cause(&self) -> Option<Cause> {
        self.suspended.as_ref().map(|s| s.cause)
    }
    pub fn drain_cycles(&self) -> Option<u8> {
        self.suspended.as_ref().map(|s| s.drain)
    }
    pub(crate) fn bank(&self) -> &State {
        &self.bank
    }
    fn bindings(&self, d: &Deployment, p: &MachineProfile) -> Result<()> {
        if self.deployment != d.hash() || self.profile != p.hash() {
            return Err(error(
                "entry identity",
                "entry belongs to a different profile/deployment",
                "derive entry facts for the exact inputs",
            ));
        }
        Ok(())
    }
    /// Called only after the normal transfer checker has established this successor.
    pub(crate) fn successor(&self, pc: usize, bank: State) -> Self {
        Self {
            kind: if bank.handler {
                EntryKind::HandlerAfterDrain
            } else {
                EntryKind::ControlFlow
            },
            pc,
            bank,
            ..self.clone()
        }
    }
    /// Derive handler registers from the pre-issue state of a cancelled bundle.
    /// The failed bundle's tentative writes must never be passed as `self`.
    pub fn handler_after_drain(
        &self,
        handler_pc: usize,
        cause: Cause,
        d: &Deployment,
        p: &MachineProfile,
    ) -> Result<Self> {
        self.bindings(d, p)?;
        if self.bank.handler || self.suspended.is_some() {
            return Err(error(
                "double fault",
                "a handler cannot enter a second handler bank",
                "stop this context as DoubleFault",
            ));
        }
        if cause == Cause::DoubleFault {
            return Err(error(
                "double fault",
                "DoubleFault is terminal",
                "stop rather than creating a handler entry",
            ));
        }
        let mut saved = self.bank.clone();
        let drain = saved
            .ready
            .values()
            .copied()
            .max()
            .unwrap_or(0)
            .max(saved.commit_remaining);
        if drain > p.drain_bound {
            return Err(error(
                "drain bound",
                "pending fixed effects exceed the profile drain bound",
                "correct the pending-result facts",
            ));
        }
        saved.age(drain as u64);
        // A boundary write in ports[0] is already visible, not a future reservation.
        for port in &mut saved.ports {
            port[0] = 0;
        }
        let trap = d
            .ranges()
            .iter()
            .find(|r| r.context == self.context && r.kind == RangeKind::Trap)
            .ok_or_else(|| {
                error(
                    "trap ownership",
                    "context has no trap stack",
                    "declare its profile-sized trap range",
                )
            })?;
        let mut bank = State::reset(true);
        bank.handler = true;
        bank.scalar[4] = Value::constant(trap.base);
        bank.scalar[7] = Value::constant(trap.base + trap.bytes);
        Ok(Self {
            kind: EntryKind::HandlerAfterDrain,
            pc: handler_pc,
            bank,
            suspended: Some(Box::new(Suspended {
                pc: self.pc,
                bank: saved,
                cause,
                drain,
                wait: self.wait.clone(),
            })),
            wait: None,
            ..self.clone()
        })
    }
    /// Common unchanged-bank retry derivation; this grants no `eret` permission.
    pub fn unchanged_retry(&self, d: &Deployment, p: &MachineProfile) -> Result<Self> {
        self.bindings(d, p)?;
        let saved = self.suspended.as_ref().ok_or_else(|| {
            error(
                "retry entry",
                "there is no suspended bank",
                "retry only a derived suspension",
            )
        })?;
        if !self.bank.handler || !self.bank.quiet() {
            return Err(error(
                "retry entry",
                "handler bank is not quiet",
                "complete handler writes before returning",
            ));
        }
        if matches!(saved.cause, Cause::Deadline | Cause::External)
            || saved.wait.as_ref().is_some_and(|w| {
                matches!(
                    w.latched(),
                    Some(
                        super::wait::WaitOutcome::Deadline
                            | super::wait::WaitOutcome::ExternalError
                    )
                )
            })
        {
            return Err(error(
                "retry entry",
                "deadline/external failure needs explicit recovery authorization",
                "use the checked recovery contract; do not replay external effects",
            ));
        }
        Ok(Self {
            kind: EntryKind::Retry,
            pc: saved.pc,
            bank: saved.bank.clone(),
            suspended: None,
            wait: saved.wait.clone(),
            ..self.clone()
        })
    }
    /// A separate quiet target must already have independently checked entry facts.
    /// `target` is a proposal: callers still need the certificate checker and authorization.
    pub fn alternate_quiet(
        &self,
        target: &Self,
        d: &Deployment,
        p: &MachineProfile,
    ) -> Result<Self> {
        self.bindings(d, p)?;
        target.bindings(d, p)?;
        let saved = self.suspended.as_ref().ok_or_else(|| {
            error(
                "alternate entry",
                "no suspended bank",
                "derive an actual suspension first",
            )
        })?;
        if saved.wait.is_some()
            || self.context != target.context
            || !self.bank.handler
            || !self.bank.quiet()
            || target.bank.handler
            || target.suspended.is_some()
            || !target.bank.quiet()
            || !saved.bank.quiet()
        {
            return Err(error(
                "alternate entry",
                "alternate restart requires the same context and closed resources",
                "resolve suspended resources and use a checked quiet target",
            ));
        }
        if !saved.bank.entails(&target.bank) {
            return Err(error(
                "alternate entry",
                "saved state does not satisfy target entry facts",
                "verify repairs against the target contract",
            ));
        }
        Ok(Self {
            kind: EntryKind::AlternateQuiet,
            pc: target.pc,
            bank: saved.bank.clone(),
            suspended: None,
            wait: saved.wait.clone(),
            ..self.clone()
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::v1::{
        Bank, Register,
        verify::domain::WordRange,
        verify::model::{Footprint, Request, Space, TagAction},
    };
    fn setup() -> (Deployment, MachineProfile) {
        let p = MachineProfile::reference();
        let d=Deployment::parse(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#,&p).unwrap();
        (d, p)
    }
    #[test]
    fn cancellation_drain_and_separate_handler_bank_preserve_resources() {
        let (d, p) = setup();
        let mut e = EntryFacts::bootstrap(ContextId { core: 0, thread: 0 }, &d, &p).unwrap();
        e.bank.scalar[8] = Value::constant(123);
        e.bank.ready.insert(Register::new(Bank::Scalar, 8), 3);
        e.bank.ports[0][3] = 1;
        let f = Footprint {
            space: Space::Local(0),
            starts: WordRange::constant(32768),
            bytes: 8,
            write: true,
            affine: None,
        };
        e.bank.stores.push(f.clone());
        e.bank.dma[0] = Some(Request {
            leases: vec![f],
            bytes: 8,
            completed: false,
            action: TagAction::Ordinary,
            sequence: 1,
        });
        let h = e.handler_after_drain(7, Cause::Data, &d, &p).unwrap();
        assert_eq!(h.drain_cycles(), Some(3));
        assert!(h.bank.quiet());
        assert_eq!(h.bank.scalar[8].range.singleton(), Some(0));
        assert_eq!(h.bank.scalar[4].range.singleton(), Some(520192));
        assert_eq!(h.bank.scalar[7].range.singleton(), Some(524288));
        let retry = h.unchanged_retry(&d, &p).unwrap();
        assert_eq!(retry.kind(), EntryKind::Retry);
        assert_eq!(retry.pc(), 0);
        assert_eq!(retry.bank.scalar[8].range.singleton(), Some(123));
        assert!(retry.bank.ready.is_empty());
        assert_eq!(retry.bank.stores.len(), 1);
        assert!(retry.bank.dma[0].is_some());
        assert!(h.handler_after_drain(7, Cause::Data, &d, &p).is_err());
    }
    #[test]
    fn commit_finishes_before_handler_and_external_errors_do_not_retry() {
        let (d, p) = setup();
        let mut e = EntryFacts::bootstrap(ContextId { core: 0, thread: 0 }, &d, &p).unwrap();
        e.bank.commit_remaining = 16;
        let h = e.handler_after_drain(1, Cause::Poison, &d, &p).unwrap();
        assert_eq!(h.drain_cycles(), Some(16));
        assert_eq!(h.suspended.as_ref().unwrap().bank.commit_remaining, 0);
        for cause in [Cause::Deadline, Cause::External] {
            assert!(
                e.handler_after_drain(1, cause, &d, &p)
                    .unwrap()
                    .unchanged_retry(&d, &p)
                    .is_err()
            );
        }
        assert!(
            e.handler_after_drain(1, Cause::DoubleFault, &d, &p)
                .is_err()
        );
    }
    #[test]
    fn ordinary_successors_and_quiet_alternates_are_distinct() {
        let (d, p) = setup();
        let e = EntryFacts::bootstrap(ContextId { core: 0, thread: 0 }, &d, &p).unwrap();
        let t = e.successor(3, e.bank.clone());
        assert_eq!(t.kind(), EntryKind::ControlFlow);
        let h = e.handler_after_drain(7, Cause::Data, &d, &p).unwrap();
        assert_eq!(
            h.alternate_quiet(&t, &d, &p).unwrap().kind(),
            EntryKind::AlternateQuiet
        );
        let mut bad = t.clone();
        bad.bank.scalar[8] = Value::constant(7);
        assert!(h.alternate_quiet(&bad, &d, &p).is_err());
        bad = t;
        bad.bank.commit_remaining = 1;
        assert!(h.alternate_quiet(&bad, &d, &p).is_err());
    }
    #[test]
    fn interrupted_wait_preserves_original_start_tag_and_latched_success() {
        use crate::v1::{assembly, deployment::ProofInputs, structure::ProgramStructure};
        let (d, p) = setup();
        let code = assembly::assemble(
            "{ldg.async 0,0,0}\n{ldg.wait 8,0,0}\n{halt 0,0,0}",
            Default::default(),
        )
        .unwrap();
        let program = ProgramStructure::analyze(&[(0, code)], &[0], &p).unwrap();
        let proofs = ProofInputs::parse(b"[]", &p).unwrap();
        let e = EntryFacts::bootstrap(ContextId { core: 0, thread: 0 }, &d, &p)
            .unwrap()
            .successors(&program, &proofs, &d, &p)
            .unwrap()
            .remove(0);
        let wait = e.begin_wait(&program, 10, &d, &p).unwrap();
        assert!(wait.bank.tags[0].is_some());
        assert!(wait.successors(&program, &proofs, &d, &p).is_err());
        let mut h = wait.handler_after_drain(2, Cause::Irq0, &d, &p).unwrap();
        h.observe_wait(11, Some((11, super::super::wait::WaitOutcome::Success)))
            .unwrap();
        let retry = h.unchanged_retry(&d, &p).unwrap();
        assert_eq!(retry.wait().unwrap().start_cycle(), 10);
        assert_eq!(
            retry.wait().unwrap().latched(),
            Some(super::super::wait::WaitOutcome::Success)
        );
        assert!(retry.bank.tags[0].is_some());
        assert!(h.alternate_quiet(&e, &d, &p).is_err());
    }
}
