//! Concrete recovery capture. All projected state comes from the live
//! pipeline, registers and fabric. Unsupported provenance fails closed.
use super::*;
use crate::v1::{
    deployment_image::InspectedDeployment,
    diagnostic::{ProgressUnit, TagKind},
    execution::{MailboxEntry, RequestKey, RequestOutcome},
    verify::{
        VerificationOptions,
        domain::WordRange,
        entry::EntryKind,
        inputs::AnalysisInputs,
        model::{BankFacts, Footprint, Preparation, Request, Space, TagAction, Value},
        request::{Progress, RequestId, RequestStatus},
        resume::{
            ResumeAnchor, ResumeBankId, ResumeCapture, ResumeKind, ResumeStateView,
            ValidatedResume, WireIdentity, validate_resume,
        },
        state::{
            AnalysisState, ContextFacts, DiscardedRequest, Execution, FailedRequest, Message,
            Outcome, SpecialFacts, Stage, Suspended, WaitFacts, WaitKind,
        },
        time::Countdown,
    },
};

fn inputs<T>(
    installed: &InstalledDeployment,
    body: impl FnOnce(&AnalysisInputs<'_>) -> Result<T>,
) -> Result<T> {
    let approval = installed.approval();
    let profile = approval.profile();
    let images = approval.images();
    if images[0].core().is_none() {
        let input = AnalysisInputs::new(images[0].image(), profile).map_err(|e| e.to_string())?;
        return body(&input);
    }
    let joint = InspectedDeployment::from_images(
        images
            .iter()
            .map(|i| (i.core().unwrap(), i.image().clone()))
            .collect(),
        profile,
    )?;
    let input = AnalysisInputs::deployment_inputs(&joint, profile).map_err(|e| e.to_string())?;
    body(&input)
}

struct Point {
    joint: AnalysisState,
    banks: BTreeMap<ResumeBankId, ResumeRegisters>,
    ids: BTreeMap<WireIdentity, RequestId>,
}

impl Point {
    fn capture(
        m: &Machine,
        input: &AnalysisInputs<'_>,
        core: u8,
        owner: Option<Option<u8>>,
    ) -> Result<Self> {
        if !m.ownership_sites.is_empty() || !m.installed.approval().control_proposals().is_empty() {
            return Err("cycle resume needs exact ownership-handoff provenance".into());
        }
        let mut point = Self {
            joint: AnalysisState::bootstrap(input).map_err(|e| e.to_string())?,
            banks: BTreeMap::new(),
            ids: BTreeMap::new(),
        };
        point.joint.stage = Stage::Issue(core);
        point.joint.phase = (m.cycle % u128::from(m.profile().interleave_period)) as u8;
        for (&id, actual) in &m.contexts {
            let bank = point.bank(m, id, actual, false)?;
            let active_wait = point.wait(id, actual, m.cycle)?;
            let suspended = if let Some(saved) = &actual.saved {
                let failure = if let Some(wait) = &saved.user.port.wait
                    && let Some(key) = failed_key(wait)?
                {
                    let request = saved
                        .user
                        .port
                        .requests
                        .get(&fabric::slot(key))
                        .filter(|r| r.state.key == key)
                        .or_else(|| {
                            saved
                                .discarded
                                .iter()
                                .find_map(|(_, r)| (r.state.key == key).then_some(r))
                        })
                        .ok_or("saved wait lost its original terminal failure")?;
                    let r = point.request(m, request, 0)?;
                    Some(FailedRequest {
                        identity: point.request_id(key),
                        dma: key.tag.bank == TagKind::Dma,
                        tag: key.tag.index,
                        site: r.site,
                        wait_pc: wait.state.pc,
                        operation: r.operation,
                        bytes: r.bytes,
                        max_progress: r.progress_bound(),
                        progress: r.progress,
                    })
                } else {
                    None
                };
                let mut discarded = Vec::new();
                for (discard_pc, request) in &saved.discarded {
                    let r = point.request(m, request, 0)?;
                    let key = request.state.key;
                    discarded.push(DiscardedRequest {
                        identity: point.request_id(key),
                        dma: key.tag.bank == TagKind::Dma,
                        tag: key.tag.index,
                        site: r.site,
                        discard_pc: *discard_pc,
                        operation: r.operation,
                        bytes: r.bytes,
                        max_progress: r.progress_bound(),
                        status: r.status,
                        progress: r.progress,
                    });
                }
                let wait = point.wait(id, &saved.user, m.cycle)?;
                let execution = if wait.is_some() {
                    Execution::Waiting
                } else if saved.delay == 0 {
                    Execution::Running
                } else {
                    Execution::Delay(Countdown::exact(saved.delay))
                };
                Some(Box::new(Suspended {
                    pc: saved.user.pc,
                    origin_pc: saved.fault.pc,
                    handler_entry: saved.handler,
                    bank: point.bank(m, id, &saved.user, true)?,
                    execution,
                    wait,
                    cause: saved.fault.cause,
                    failure,
                    discarded,
                    retryable: saved.fault.retryable,
                    resume_entry: EntryKind::Retry,
                    drain: (saved.fault.ready_cycle - saved.fault.detected_cycle) as u8,
                }))
            } else {
                None
            };
            let left = actual.fetch.ready.saturating_sub(m.cycle) as u64;
            let execution = if actual.halted {
                Execution::Halted
            } else if actual
                .fault
                .as_ref()
                .is_some_and(|fault| fault.cause == Cause::DoubleFault)
            {
                Execution::DoubleFault
            } else if actual.fault.is_some() {
                Execution::Faulted
            } else if let Some(u) = &actual.saved
                && actual.resume_to.is_some()
            {
                let (_, target, kind) = actual.resume_to.unwrap();
                let saved = suspended.as_ref().unwrap();
                if kind == ResumeKind::QuietAlternate || target != saved.pc || u.handler.is_none() {
                    return Err("cycle resume needs exact peer return-fetch provenance".into());
                }
                Execution::ResumeFetch(Countdown::exact(left))
            } else if let Some(saved) = &actual.saved
                && saved.fault.ready_cycle > m.cycle
            {
                Execution::Draining(Countdown::exact((saved.fault.ready_cycle - m.cycle) as u64))
            } else if actual
                .saved
                .as_ref()
                .is_some_and(|s| s.handler.is_some() && s.fault.ready_cycle == m.cycle)
                && left != 0
            {
                Execution::HandlerFetch(Countdown::exact(left))
            } else if active_wait.is_some() {
                Execution::Waiting
            } else if left != 0 {
                Execution::Delay(Countdown::exact(left))
            } else {
                Execution::Running
            };
            point.joint.contexts.insert(
                id,
                ContextFacts {
                    pc: actual.pc,
                    entry: actual.entry,
                    bank,
                    execution,
                    wait: active_wait,
                    suspended,
                    special: SpecialFacts {
                        tvec: actual.tvec,
                        epc: actual.trap.epc,
                        retry: actual.trap.retry,
                        alternate: actual.trap.skip,
                        irq_mask: actual.irq_mask,
                        irq_may: actual.irq_pending,
                        irq_must: actual.irq_pending,
                        budgets: actual.waits,
                        selector: actual.trap.selector,
                    },
                },
            );
        }
        for (n, core_state) in m.cores.iter().enumerate() {
            let facts = &mut point.joint.cores[n];
            facts.owner = if n == core as usize {
                owner.unwrap_or(core_state.owner)
            } else {
                core_state.owner
            };
            facts.cursor = core_state.cursor;
            facts.dma_available = core_state.dma_available as u32;
            facts.dma_cursor = core_state.dma_cursor;
            facts.words = core_state.known_words.clone();
            for (&when, events) in &core_state.calendar {
                for event in events {
                    if let Some(r) = event.effect.destination() {
                        let port = crate::v1::verify::model::port(r.bank)
                            .ok_or("unmapped fixed writeback port")?;
                        let at = usize::try_from(when.saturating_sub(m.cycle))
                            .map_err(|_| "writeback exceeds capture horizon")?;
                        let slot = facts.ports[port]
                            .get_mut(at)
                            .ok_or("writeback exceeds capture horizon")?;
                        *slot += 1;
                    }
                    if let Fixed::Store(store) = &event.effect
                        && when == m.cycle + 1
                        && store.bytes.len() == 8
                        && store.address.is_multiple_of(8)
                    {
                        facts.pending_words.insert(
                            store.address as u64,
                            u64::from_le_bytes(store.bytes.as_slice().try_into().unwrap()),
                        );
                    }
                }
            }
        }
        for (&id, queue) in &m.fabric.mailbox {
            let messages = queue
                .iter()
                .map(|m| point.message(m))
                .collect::<Result<_>>()?;
            point.joint.mailboxes.insert(id, messages);
        }
        Ok(point)
    }

    fn bank(
        &mut self,
        m: &Machine,
        id: ContextId,
        c: &Context,
        suspended: bool,
    ) -> Result<BankFacts> {
        if c.memory.speculation_seen
            || !c.memory.quiet()
            || !c.memory.act.is_empty()
            || c.cache.is_some()
        {
            return Err("cycle resume needs exact live speculation or cache provenance".into());
        }
        let mut projected = c.clone();
        let mut bank = BankFacts::reset(c.supervisor);
        let core = &m.cores[id.core as usize];
        let in_handler = c.saved.is_some() && !suspended;
        for (&when, events) in &core.calendar {
            for event in events
                .iter()
                .filter(|e| e.context == id && e.handler == in_handler)
            {
                if let Fixed::Register(write) = &event.effect {
                    let at = usize::try_from(when.saturating_sub(m.cycle))
                        .map_err(|_| "writeback exceeds capture horizon")?;
                    let port = crate::v1::verify::model::port(write.destination.bank)
                        .ok_or("unmapped fixed writeback")?;
                    let slot = bank.registers.ports[port]
                        .get_mut(at)
                        .ok_or("writeback exceeds capture horizon")?;
                    *slot += 1;
                    bank.registers.ready.insert(write.destination, at as u8);
                    projected.writeback(write);
                }
            }
        }
        let r = &projected.regs;
        bank.handler = c.saved.is_some();
        for (n, value) in bank.registers.scalar.iter_mut().enumerate() {
            *value = concrete(r.scalar[n], r.scalar_poison[n]);
        }
        for (n, value) in bank.registers.vector.iter_mut().enumerate() {
            value.range = Value::vector_words(r.vector[n]);
            value.poison = r.vector_poison[n];
            value.affine = None;
        }
        for (n, predicate) in bank.registers.predicates.iter_mut().enumerate() {
            predicate.truth = if r.predicate[n] { 2 } else { 1 };
            predicate.condition = c.conditions[n];
        }
        for n in 0..r.branch.len() {
            bank.registers.branch[n] = concrete(r.branch[n], false);
            bank.registers.preparations[n] = c.preparations[n].as_ref().map(|token| Preparation {
                targets: std::collections::BTreeSet::from([token.pc]),
                age: 4 - token.ready.saturating_sub(m.cycle).min(4) as u8,
            });
        }
        bank.registers.lc = concrete(r.lc, false);
        bank.registers.ec = concrete(r.ec, false);
        bank.registers.rrb = r.rrb;
        let mut requests: Vec<_> = c.port.requests.values().collect();
        requests.sort_by_key(|r| r.state.key.sequence);
        for (ordinal, r) in requests.into_iter().enumerate() {
            let key = r.state.key;
            let facts = self.request(m, r, ordinal as u16 + 1)?;
            match key.tag.bank {
                TagKind::Async => bank.resources.tags[key.tag.index as usize] = Some(facts),
                TagKind::Dma => bank.resources.dma[key.tag.index as usize] = Some(facts),
            }
        }
        self.banks.insert(
            ResumeBankId {
                context: id,
                suspended,
            },
            r.clone(),
        );
        Ok(bank)
    }
    fn id(&mut self, identity: WireIdentity) -> RequestId {
        let next = RequestId(self.ids.len() as u128 + 1);
        *self.ids.entry(identity).or_insert(next)
    }

    fn request_id(&mut self, key: RequestKey) -> RequestId {
        self.id(WireIdentity::Request {
            owner: key.context,
            dma: key.tag.bank == TagKind::Dma,
            tag: key.tag.index,
            generation: key.tag.generation,
        })
    }

    fn wire(&self) -> BTreeMap<RequestId, WireIdentity> {
        self.ids
            .iter()
            .map(|(&identity, &id)| (id, identity))
            .collect()
    }

    fn request(&mut self, m: &Machine, actual: &fabric::Request, order: u16) -> Result<Request> {
        let r = &actual.state;
        let key = r.key;
        let image = m.installed.image(key.context.core).unwrap();
        let i = image
            .structure()
            .bundles()
            .get(&r.issue_pc)
            .and_then(|b| {
                b.instructions.iter().find(|i| {
                    i.opcode == r.opcode
                        && match i.descriptor {
                            Descriptor::Dma { tag, .. } => tag == key.tag.index,
                            _ => i.rd == key.tag.index,
                        }
                })
            })
            .ok_or("cycle resume request is missing its original instruction")?;
        let extent = match &actual.target {
            fabric::Target::Empty => 0,
            fabric::Target::Word(_) | fabric::Target::Message(_) => 8,
            fabric::Target::Transfer(t) => t.total(),
            _ => return Err("cycle resume needs an exact cache or receiver error capture".into()),
        };
        let fields = &r.captured;
        let values = crate::v1::verify::memory::capture_registers(i)
            .into_iter()
            .map(|n| {
                let value = if n == 0 {
                    0
                } else if let Descriptor::Dma {
                    row_bytes, stride, ..
                } = i.descriptor
                {
                    if n == i.rd {
                        fields[0]
                    } else if n == i.ra {
                        fields[1]
                    } else if n == i.rb {
                        fields[2]
                    } else if row_bytes == Some(n) {
                        fields[3]
                    } else if stride == Some(n) {
                        fields[4]
                    } else {
                        return Err("frozen DMA operand missing".into());
                    }
                } else if n == i.ra {
                    fields[0]
                } else if n == i.rb {
                    fields[1]
                } else {
                    fields[2]
                };
                Ok(Value::constant(value))
            })
            .collect::<Result<_>>()?;
        let leases = r
            .leases
            .iter()
            .map(|l| Footprint {
                space: match l.space {
                    AddressSpace::Local(core) => Space::Local(core),
                    AddressSpace::InstructionStaging(core) => Space::Instruction(core),
                    AddressSpace::Dram => Space::Dram,
                    AddressSpace::Shared => Space::Shared,
                },
                starts: WordRange::constant(l.base),
                bytes: l.bytes,
                write: l.write,
                affine: None,
            })
            .collect();
        Ok(Request {
            leases,
            bytes: extent,
            extent: WordRange::constant(extent),
            work: WordRange::constant(extent),
            status: match r.outcome {
                None => RequestStatus::PENDING,
                Some(RequestOutcome::Success(_)) => RequestStatus::SUCCESS,
                Some(RequestOutcome::Error { .. }) => RequestStatus::ERROR,
            },
            eligible: m.cycle >= r.ready,
            operands: values,
            identity: Some(self.request_id(key)),
            release: None,
            site: r.issue_pc,
            operation: r.opcode,
            order,
            progress: Progress {
                confirmed: WordRange::constant(r.progress.completed),
                blocks: r.progress.unit == ProgressUnit::Blocks,
                irreversible: r.progress.irreversible,
            },
            action: TagAction::Ordinary,
        })
    }

    fn wait(&mut self, id: ContextId, c: &Context, now: u128) -> Result<Option<WaitFacts>> {
        use crate::v1::execution::WaitKind as ConcreteKind;
        let Some(wait) = &c.port.wait else {
            return Ok(None);
        };
        let failure = failed_key(wait)?.map(|key| self.request_id(key));
        let message = wait.message.as_ref().map(|m| self.message(m)).transpose()?;
        let state = &wait.state;
        let mut keys: Vec<_> = state
            .requests
            .iter()
            .map(|&key| self.request_id(key))
            .collect();
        let request = if state.kind == ConcreteKind::Fence {
            None
        } else {
            keys.pop()
        };
        Ok(Some(WaitFacts {
            identity: self.id(WireIdentity::Wait {
                owner: id,
                sequence: state.sequence,
            }),
            pc: state.pc,
            continuation: wait.next,
            kind: match state.kind {
                ConcreteKind::Async => WaitKind::Async,
                ConcreteKind::Dma => WaitKind::Dma,
                ConcreteKind::Mailbox => WaitKind::Mailbox,
                ConcreteKind::Fence => WaitKind::Fence,
            },
            destination: state.destination,
            request,
            fence: keys.into_iter().collect(),
            original_budget: state
                .deadline
                .map(|deadline| (deadline - state.start) as u64),
            deadline: state
                .deadline
                .map(|deadline| Countdown::exact(deadline.saturating_sub(now) as u64)),
            minimum: Countdown::exact((state.start + 1).saturating_sub(now) as u64),
            outcome: if wait.expired {
                Outcome::Deadline
            } else if failure.is_some() {
                Outcome::External
            } else if state.latched.is_some() {
                Outcome::Success
            } else {
                Outcome::Pending
            },
            failure,
            message,
            publication: Countdown::exact(wait.remaining_bytes),
        }))
    }
    fn message(&mut self, payload: &MailboxEntry) -> Result<Message> {
        if payload.ownership_release.is_some() {
            return Err("cycle resume needs the exact ownership receipt".into());
        }
        Ok(Message {
            identity: self.id(WireIdentity::Message {
                sender: payload.sender,
                sequence: payload.sequence,
            }),
            sender: Some(payload.sender),
            release: None,
            value: Value::constant(payload.value),
        })
    }
}

fn failed_key(wait: &fabric::Wait) -> Result<Option<RequestKey>> {
    wait.failure
        .map(|p| {
            wait.state
                .requests
                .iter()
                .find(|key| key.tag == p.tag)
                .copied()
                .ok_or_else(|| "wait error tag has no matching original allocation".into())
        })
        .transpose()
}

fn concrete(bits: u64, poison: bool) -> Value {
    Value {
        poison,
        ..Value::constant(bits)
    }
}

pub(super) fn anchor(m: &Machine, id: ContextId) -> Result<Arc<ResumeAnchor>> {
    inputs(&m.installed, |input| {
        let p = Point::capture(m, input, 0, None)?;
        let wire = p.wire();
        let anchor = ResumeAnchor::from_backend(
            input,
            p.joint,
            &p.banks,
            wire,
            m.cycle,
            m.installed.identity().epoch,
            &VerificationOptions::default(),
        )
        .map_err(|e| e.to_string())?;
        Ok(Arc::new(anchor.for_context(id)))
    })
}

pub(super) fn capture(m: &Machine, id: ContextId, core: u8) -> Result<ResumeCapture> {
    inputs(&m.installed, |input| capture_with(m, id, core, None, input))
}

fn capture_with(
    m: &Machine,
    id: ContextId,
    core: u8,
    owner: Option<Option<u8>>,
    input: &AnalysisInputs<'_>,
) -> Result<ResumeCapture> {
    let anchor = m.contexts[&id]
        .saved
        .as_ref()
        .and_then(|s| s.anchor.as_ref())
        .ok_or("cycle resume has no drained suspension anchor")?;
    let anchor = anchor
        .as_ref()
        .map_err(|e| format!("cycle resume capture unavailable: {e}"))?;
    let p = Point::capture(m, input, core, owner)?;
    let wire = p.wire();
    ResumeCapture::from_backend(
        input,
        p.joint,
        p.banks,
        wire,
        anchor,
        m.cycle,
        m.installed.identity().epoch,
        &VerificationOptions::default(),
    )
    .map_err(|e| e.to_string())
}

pub(super) fn authorize(
    m: &Machine,
    id: ContextId,
    core: u8,
    owner: Option<Option<u8>>,
    repair: Option<&ResumeRegisters>,
) -> Result<ValidatedResume> {
    inputs(&m.installed, |input| {
        let capture = capture_with(m, id, core, owner, input)?;
        let view = ResumeStateView::new(&capture, id, repair).map_err(|e| e.to_string())?;
        validate_resume(
            input,
            &m.installed.approval().evidence().resume_contracts,
            &view,
            &VerificationOptions::default(),
        )
        .map_err(|e| e.to_string())
    })
}

pub(super) fn start_fetch(m: &mut Machine, id: ContextId, checked: &ValidatedResume) {
    let c = m.contexts.get_mut(&id).unwrap();
    let ready = m.cycle + u128::from(m.installed.approval().profile().trap_fetch);
    c.resume_to = Some((ready, checked.pc(), checked.kind()));
    c.fetch.ready = ready;
    c.fault = None;
    m.cores[id.core as usize].count_fetch(0);
}

pub(super) fn advance(m: &mut Machine) {
    let now = m.cycle;
    let profile = m.installed.approval().profile();
    for (&id, active) in &mut m.contexts {
        let Some(saved) = &active.saved else {
            continue;
        };
        if let Some((ready, pc, kind)) = active.resume_to
            && ready == now
        {
            let saved = active.saved.take().unwrap();
            let mut user = saved.user;
            user.pc = pc;
            user.issues = active.issues;
            user.waits = active.waits;
            user.tvec = active.tvec;
            user.irq_mask = active.irq_mask;
            user.irq_pending = active.irq_pending;
            user.irq_levels = active.irq_levels;
            user.trap = active.trap.clone();
            let alternate = kind == ResumeKind::QuietAlternate;
            if alternate {
                user.port.wait = None;
            }
            user.entry = if alternate {
                EntryKind::AlternateQuiet
            } else {
                EntryKind::Retry
            };
            user.fetch = FetchLatch {
                ready: now
                    + if kind == ResumeKind::ExplicitDelay {
                        u128::from(saved.delay)
                    } else {
                        0
                    },
                bundle: m.cores[id.core as usize].code.bundle(
                    pc,
                    &m.installed.permissions()[id.core as usize],
                    profile.max_syllables,
                ),
            };
            *active = user;
        } else if saved.handler.is_some()
            && active.fetch.ready == now
            && saved.fault.ready_cycle + u128::from(profile.trap_fetch) == now
        {
            active.entry = EntryKind::HandlerAfterDrain;
        }
    }
}
