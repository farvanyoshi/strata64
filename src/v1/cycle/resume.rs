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
        model::{
            Act, BankFacts, Footprint, Preparation, Request, Space, Speculation, TagAction, Value,
        },
        request::{Progress, RequestId, RequestStatus},
        resume::{
            ResumeAnchor, ResumeBankId, ResumeCapture, ResumeKind, ResumeStateView,
            ValidatedResume, WireIdentity, validate_resume,
        },
        state::{
            AnalysisState, ContextFacts, DiscardedRequest, Execution, FailedRequest, Message,
            Outcome, Ownership, SpecialFacts, Stage, Suspended, WaitFacts, WaitKind,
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
    let proposals = approval.control_proposals();
    if images[0].core().is_none() {
        let input = AnalysisInputs::new(images[0].image(), profile)
            .and_then(|input| input.with_control_proposals(proposals))
            .map_err(|e| e.to_string())?;
        return body(&input);
    }
    let joint = InspectedDeployment::from_images(
        images
            .iter()
            .map(|i| (i.core().unwrap(), i.image().clone()))
            .collect(),
        profile,
    )?;
    let input = AnalysisInputs::deployment_inputs(&joint, profile)
        .and_then(|input| input.with_control_proposals(proposals))
        .map_err(|e| e.to_string())?;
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
                    let r = point.request(m, &saved.user, request, 0, &BTreeMap::new())?;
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
                    let r = point.request(m, &saved.user, request, 0, &BTreeMap::new())?;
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
                let alternate = actual
                    .resume_to
                    .is_some_and(|(_, _, kind)| kind == ResumeKind::QuietAlternate);
                let wait = if alternate {
                    None
                } else {
                    point.wait(id, &saved.user, m.cycle)?
                };
                let execution = if alternate {
                    Execution::Running
                } else if wait.is_some() {
                    Execution::Waiting
                } else if saved.delay == 0 {
                    Execution::Running
                } else {
                    Execution::Delay(Countdown::exact(saved.delay))
                };
                Some(Box::new(Suspended {
                    pc: actual.resume_to.map_or(saved.user.pc, |(_, pc, _)| pc),
                    origin_pc: saved.fault.pc,
                    handler_entry: saved.handler,
                    bank: point.bank(m, id, &saved.user, true)?,
                    execution,
                    wait,
                    cause: saved.fault.cause,
                    failure,
                    discarded,
                    retryable: saved.fault.retryable,
                    resume_entry: if alternate {
                        EntryKind::AlternateQuiet
                    } else {
                        EntryKind::Retry
                    },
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
            } else if actual.resume_to.is_some() {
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
            facts.dma_available = Some(core_state.dma_available as u32);
            facts.dma_cursor = core_state.dma_cursor;
            facts.commit_used = core_state.commit_used;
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
        for (index, object) in m.objects.iter().enumerate() {
            use ownership::HandoffPhase::*;
            point.joint.ownership[index].state = if let Some(h) = object.handoff {
                let request = point.request_id(h.key);
                let from = h.key.context;
                let to = h.receiver;
                if matches!(h.phase, Consumed | Released) {
                    point.joint.ownership_receipts.insert(request);
                }
                match h.phase {
                    PendingWait | Consumed => Ownership::Transferring { from, to, request },
                    Released => Ownership::Released { from, to, request },
                    Acquired => Ownership::Acquired { from, to, request },
                }
            } else {
                object.holder.map_or(Ownership::Unknown, Ownership::Owned)
            };
        }
        point.joint.control_applied = m.ownership_sites.clone();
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
        let ledger = &c.memory.ledger;
        if ledger.loads.len() > 64 {
            return Err("cycle resume has more than 64 live speculative identities".into());
        }
        let names: BTreeMap<_, _> = ledger
            .loads
            .keys()
            .enumerate()
            .map(|(i, &id)| (id, i + 1))
            .collect();
        let deps = |bank, index| {
            let register = Register::new(bank, index);
            ledger
                .values
                .get(&register)
                .into_iter()
                .flatten()
                .map(|id| names[id])
                .collect()
        };
        let mut projected = c.clone();
        let mut bank = BankFacts::reset(c.supervisor);
        let core = &m.cores[id.core as usize];
        let in_handler = c.saved.is_some() && !suspended;
        for (&when, events) in &core.calendar {
            for event in events
                .iter()
                .filter(|e| e.context == id && e.handler == in_handler)
            {
                if let Some(register) = event.effect.destination() {
                    let at = usize::try_from(when.saturating_sub(m.cycle))
                        .map_err(|_| "writeback exceeds capture horizon")?;
                    let port = crate::v1::verify::model::port(register.bank)
                        .ok_or("unmapped fixed writeback")?;
                    let slot = bank.registers.ports[port]
                        .get_mut(at)
                        .ok_or("writeback exceeds capture horizon")?;
                    *slot += 1;
                    bank.registers.ready.insert(register, at as u8);
                    if let Fixed::Register(write) = &event.effect {
                        projected.writeback(write);
                    }
                }
            }
        }
        let r = &projected.regs;
        bank.handler = c.saved.is_some();
        for (n, value) in bank.registers.scalar.iter_mut().enumerate() {
            *value = concrete(r.scalar[n], r.scalar_poison[n]);
            value.dependencies = deps(Bank::Scalar, n as u8);
        }
        for (n, value) in bank.registers.vector.iter_mut().enumerate() {
            value.range = Value::vector_words(r.vector[n]);
            value.poison = r.vector_poison[n];
            value.affine = None;
            value.dependencies = deps(Bank::Vector, n as u8);
        }
        for (n, predicate) in bank.registers.predicates.iter_mut().enumerate() {
            predicate.truth = if r.predicate[n] { 2 } else { 1 };
            predicate.condition = c.conditions[n];
            predicate.requirements = c.requirements[n].clone();
            predicate.dependencies = deps(Bank::Predicate, n as u8);
            for p in n + 1..r.predicate.len() {
                if !r.predicate[n] || !r.predicate[p] {
                    bank.registers.exclusive.insert((n as u8, p as u8));
                }
                if r.predicate[n] || r.predicate[p] {
                    bank.registers.exhaustive.insert((n as u8, p as u8));
                }
            }
        }
        for n in 0..r.branch.len() {
            bank.registers.branch[n] = concrete(r.branch[n], false);
            bank.registers.branch[n].dependencies = deps(Bank::Branch, n as u8);
            bank.registers.preparations[n] = c.preparations[n].as_ref().map(|token| Preparation {
                targets: std::collections::BTreeSet::from([token.pc]),
                age: 4 - token.ready.saturating_sub(m.cycle).min(4) as u8,
            });
        }
        bank.registers.lc = concrete(r.lc, false);
        bank.registers.ec = concrete(r.ec, false);
        bank.registers.lc.dependencies = deps(Bank::Lc, 0);
        bank.registers.ec.dependencies = deps(Bank::Ec, 0);
        bank.registers.rrb = r.rrb;
        let span = |base, bytes, write| Footprint {
            space: Space::Local(id.core),
            starts: WordRange::constant(base),
            bytes,
            write,
            affine: None,
        };
        for (&generation, load) in &ledger.loads {
            let name = names[&generation];
            let (base, bytes) = load
                .range
                .as_ref()
                .map_or((0, 0), |r| (r.start as u64, r.len() as u64));
            bank.resources.speculation.insert(
                name,
                Speculation {
                    slot: load.slot,
                    order: name as u8,
                    alias: load.alias,
                    load: load.pc,
                    destination: load.destination,
                    footprint: span(base, bytes, false),
                    checked: load.checked,
                    bounded: !load.bounds.is_empty(),
                    recovered: false,
                    checks: load.checks.clone(),
                    bounds: load.bounds.clone(),
                },
            );
        }
        for entry in &c.memory.act {
            bank.resources.act.push(Act {
                origin: ledger.act.get(&entry.scalar).map(|id| names[id]),
                destination: entry.scalar,
                valid: entry.valid,
                footprint: span(entry.base, entry.width.into(), false),
            });
            if entry.valid {
                bank.resources.act_possible.insert(entry.scalar);
            }
        }
        let stores = |list: &[memory::LocalStore]| -> (Vec<Footprint>, Vec<Value>) {
            list.iter()
                .map(|store| {
                    let data = u64::from_le_bytes(store.bytes.as_slice().try_into().unwrap());
                    (
                        span(store.address as u64, 8, true),
                        Value {
                            dependencies: store.sources.iter().map(|id| names[id]).collect(),
                            ..Value::constant(data)
                        },
                    )
                })
                .unzip()
        };
        if let Some(list) = &c.memory.buffered {
            (bank.resources.stores, bank.resources.store_values) = stores(list);
        }
        if let Some((at, list)) = &c.memory.commit {
            bank.resources.commit_remaining = (at - m.cycle) as u8;
            (bank.resources.commit, bank.resources.commit_values) = stores(list);
        }
        bank.resources.cache = c.cache.as_ref().map(|cache| cache.resume_facts(&c.port, m));
        let mut requests: Vec<_> = c.port.requests.values().collect();
        requests.sort_by_key(|r| r.state.key.sequence);
        for (ordinal, r) in requests.into_iter().enumerate() {
            let key = r.state.key;
            let facts = self.request(m, c, r, ordinal as u16 + 1, &names)?;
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

    fn request(
        &mut self,
        m: &Machine,
        context: &Context,
        actual: &fabric::Request,
        order: u16,
        names: &BTreeMap<u128, usize>,
    ) -> Result<Request> {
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
        let (bytes, extent, work, action) = match (r.opcode, &actual.target) {
            (Opcode::ScFill, target) => {
                let cache = context
                    .cache
                    .as_ref()
                    .ok_or("fill lost its cache configuration")?;
                let (_, line, _) = cache.geometry();
                let backing = r.captured[0] / line;
                let work = if let fabric::Target::Cache(t) = target {
                    t.total()
                } else {
                    0
                };
                let bytes = if work == 0 { 0 } else { line };
                (
                    bytes,
                    bytes,
                    work,
                    TagAction::Fill {
                        line: Some(backing),
                        sets: [cache.set(r.captured[0]) as u16].into_iter().collect(),
                    },
                )
            }
            (Opcode::ScFlush, fabric::Target::Cache(t)) => {
                let cache = context
                    .cache
                    .as_ref()
                    .ok_or("flush lost its cache configuration")?;
                (cache.size(), 0, t.total(), TagAction::Flush)
            }
            (Opcode::ScFlush, fabric::Target::Empty) => (0, 0, 0, TagAction::Flush),
            (_, fabric::Target::Empty) => (0, 0, 0, TagAction::Ordinary),
            (_, fabric::Target::Word(_) | fabric::Target::Message(_)) => {
                (8, 8, 8, TagAction::Ordinary)
            }
            (_, fabric::Target::Transfer(t)) => {
                (t.total(), t.total(), t.total(), TagAction::Ordinary)
            }
            (_, fabric::Target::Denied(total)) => (*total, *total, *total, TagAction::Ordinary),
            (_, fabric::Target::Cache(_)) => {
                return Err("cache transaction has a non-cache producer".into());
            }
        };
        let fields = &r.captured;
        let values = crate::v1::verify::memory::capture_registers(i)
            .into_iter()
            .map(|n| {
                let value = if n == 0 {
                    0
                } else if i.opcode == Opcode::ScFill {
                    fields[0]
                } else if i.opcode == Opcode::ScFlush {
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
                Ok(Value {
                    dependencies: actual
                        .sources
                        .get(&n)
                        .into_iter()
                        .flatten()
                        .filter(|_| order != 0)
                        .map(|id| names[id])
                        .collect(),
                    ..Value::constant(value)
                })
            })
            .collect::<Result<_>>()?;
        let mut leases = r.leases.clone();
        match r.opcode {
            Opcode::Ifetch if leases.is_empty() => leases.push(Lease {
                space: AddressSpace::InstructionStaging(key.context.core),
                base: fields[0],
                bytes: 0,
                write: true,
            }),
            Opcode::DmaCopy => merge_leases(&mut leases, 0),
            Opcode::DmaGather | Opcode::DmaScatter if leases.len() >= 2 => {
                leases.rotate_right(2);
                merge_leases(&mut leases, 2);
            }
            _ => (),
        }
        let leases = leases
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
            bytes,
            extent: WordRange::constant(extent),
            work: WordRange::constant(work),
            status: match r.outcome {
                None => RequestStatus::PENDING,
                Some(RequestOutcome::Success(_)) => RequestStatus::SUCCESS,
                Some(RequestOutcome::Error { .. }) => RequestStatus::ERROR,
            },
            eligible: m.cycle >= r.ready,
            operands: values,
            identity: Some(self.request_id(key)),
            release: match &actual.target {
                fabric::Target::Message(entry) => {
                    entry.ownership_release.map(|key| self.request_id(key))
                }
                _ => None,
            },
            site: r.issue_pc,
            operation: r.opcode,
            order,
            progress: Progress {
                confirmed: WordRange::constant(r.progress.completed),
                blocks: r.progress.unit == ProgressUnit::Blocks,
                irreversible: r.progress.irreversible,
            },
            action,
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
        Ok(Message {
            identity: self.id(WireIdentity::Message {
                sender: payload.sender,
                sequence: payload.sequence,
            }),
            sender: Some(payload.sender),
            release: payload.ownership_release.map(|key| self.request_id(key)),
            value: Value::constant(payload.value),
        })
    }
}

fn merge_leases(leases: &mut Vec<Lease>, fixed: usize) {
    let mut spaces: BTreeMap<AddressSpace, Lease> = BTreeMap::new();
    for lease in leases.drain(fixed..) {
        if let Some(prior) = spaces.get_mut(&lease.space) {
            let end = (prior.base + prior.bytes).max(lease.base + lease.bytes);
            prior.base = prior.base.min(lease.base);
            prior.bytes = end - prior.base;
            prior.write |= lease.write;
        } else {
            spaces.insert(lease.space, lease);
        }
    }
    leases.extend(spaces.into_values());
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
        let p = Point::capture(m, input, id.core, None)?;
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
