//! Exact return-boundary projection from concrete machine state. This adapter
//! does not take verifier invariants as input or use its transfer functions.
use super::*;
use crate::v1::{
    Descriptor,
    deployment_image::InspectedDeployment,
    diagnostic::{ProgressUnit, TagKind},
    execution::{MailboxEntry, RequestKey, RequestOutcome, WaitKind},
    verify::{
        VerificationOptions,
        domain::WordRange,
        entry::EntryKind,
        inputs::AnalysisInputs,
        model::{
            self, Act, BankFacts, Condition, Footprint, Preparation, Request, Space, Speculation,
            TagAction, Value,
        },
        request::{Progress, RequestId, RequestStatus},
        resume::{
            ResumeAnchor, ResumeBankId, ResumeCapture, ResumeStateView, ValidatedResume,
            WireIdentity, validate_resume,
        },
        state::{
            AnalysisState, ContextFacts, DiscardedRequest, Execution, FailedRequest, Message,
            Outcome, Ownership, SpecialFacts, Stage, Suspended, WaitFacts,
        },
        time::Countdown,
    },
};

pub(super) struct Anchor(ResumeAnchor);

pub(super) fn with_inputs<T>(
    installed: &InstalledDeployment,
    f: impl FnOnce(&AnalysisInputs<'_>) -> Result<T>,
) -> Result<T> {
    let approved = installed.approval();
    let profile = approved.profile();
    let images = approved.images();
    let proposals = approved.control_proposals();
    if images[0].core().is_none() {
        let inputs = AnalysisInputs::new(images[0].image(), profile)
            .and_then(|i| i.with_control_proposals(proposals))
            .map_err(|e| e.to_string())?;
        return f(&inputs);
    }
    let joint = InspectedDeployment::from_images(
        images
            .iter()
            .map(|image| (image.core().unwrap(), image.image().clone()))
            .collect(),
        profile,
    )?;
    let inputs = AnalysisInputs::deployment_inputs(&joint, profile)
        .and_then(|i| i.with_control_proposals(proposals))
        .map_err(|e| e.to_string())?;
    f(&inputs)
}

pub(super) fn anchor_ready(m: &mut Machine) {
    let ids: Vec<_> = m
        .contexts
        .iter()
        .filter_map(|(&id, c)| {
            c.suspended
                .as_ref()
                .filter(|s| s.fault.ready_cycle <= m.cycle && s.anchor.is_none())
                .map(|_| id)
        })
        .collect();
    for id in ids {
        let captured = with_inputs(&m.installed, |inputs| {
            let (point, facts) = Projection::build(m, inputs, id.core, None)?;
            ResumeAnchor::from_backend(
                inputs,
                point,
                &facts.banks,
                facts.wire(),
                m.cycle,
                m.installed.identity().epoch,
                &VerificationOptions::default(),
            )
            .map(|a| Arc::new(Anchor(a.for_context(id))))
            .map_err(|e| e.to_string())
        });
        m.contexts
            .get_mut(&id)
            .unwrap()
            .suspended
            .as_mut()
            .unwrap()
            .anchor = Some(captured);
    }
}

pub(super) fn capture(
    m: &Machine,
    inputs: &AnalysisInputs<'_>,
    id: ContextId,
    core: u8,
    owner: Option<Option<u8>>,
) -> Result<ResumeCapture> {
    let anchor = m
        .contexts
        .get(&id)
        .and_then(|c| c.suspended.as_ref())
        .and_then(|u| u.anchor.as_ref())
        .ok_or("return has no exact drained suspension anchor")?
        .as_ref()
        .map_err(|detail| format!("cannot capture original suspension: {detail}"))?;
    let (point, facts) = Projection::build(m, inputs, core, owner)?;
    let wire = facts.wire();
    ResumeCapture::from_backend(
        inputs,
        point,
        facts.banks,
        wire,
        &anchor.0,
        m.cycle,
        m.installed.identity().epoch,
        &VerificationOptions::default(),
    )
    .map_err(|e| e.to_string())
}

pub(super) fn return_from_handler(
    m: &Machine,
    id: ContextId,
    owner: Option<u8>,
) -> Result<ValidatedResume> {
    with_inputs(&m.installed, |inputs| {
        let capture = capture(m, inputs, id, id.core, Some(owner))?;
        validate(m, inputs, capture, id, None)
    })
}

pub(super) fn validate(
    m: &Machine,
    inputs: &AnalysisInputs<'_>,
    capture: ResumeCapture,
    id: ContextId,
    repair: Option<&ResumeRegisters>,
) -> Result<ValidatedResume> {
    let view = ResumeStateView::new(&capture, id, repair).map_err(|e| e.to_string())?;
    validate_resume(
        inputs,
        &m.installed.approval().evidence().resume_contracts,
        &view,
        &VerificationOptions::default(),
    )
    .map_err(|e| e.to_string())
}

pub(super) fn repair_registers(user: &mut Context, registers: &ResumeRegisters) {
    let old = user.registers.clone();
    for n in 1..64 {
        if old.scalar[n] != registers.scalar[n]
            || old.scalar_poison[n] != registers.scalar_poison[n]
        {
            user.forget_scalar(n as u8);
        }
    }
    if old.vector != registers.vector || old.vector_poison != registers.vector_poison {
        user.memory.act.clear();
        user.provenance.clear_act();
    }
    for n in 0..32 {
        if old.vector[n] != registers.vector[n]
            || old.vector_poison[n] != registers.vector_poison[n]
        {
            user.provenance.clear(Register::new(Bank::Vector, n as u8));
        }
    }
    for n in 1..16 {
        if old.predicate[n] != registers.predicate[n] {
            user.forget_predicate(n as u8);
            user.provenance
                .clear(Register::new(Bank::Predicate, n as u8));
        }
    }
    for n in 0..8 {
        if old.branch[n] != registers.branch[n] {
            user.preparations[n] = None;
            user.provenance.clear(Register::new(Bank::Branch, n as u8));
        }
    }
    for (bank, changed) in [
        (Bank::Lc, old.lc != registers.lc),
        (Bank::Ec, old.ec != registers.ec),
    ] {
        if changed {
            user.provenance.clear(Register::new(bank, 0));
        }
    }
    user.registers = registers.clone();
    user.provenance.retire(&user.memory, &user.asynchronous);
}

#[derive(Default)]
struct Projection {
    banks: BTreeMap<ResumeBankId, ResumeRegisters>,
    identities: BTreeMap<WireIdentity, RequestId>,
}

impl Projection {
    fn wire(&self) -> BTreeMap<RequestId, WireIdentity> {
        self.identities
            .iter()
            .map(|(&wire, &nominal)| (nominal, wire))
            .collect()
    }

    fn name(&mut self, wire: WireIdentity) -> RequestId {
        let next = RequestId(self.identities.len() as u128 + 1);
        *self.identities.entry(wire).or_insert(next)
    }

    fn request_id(&mut self, key: RequestKey) -> RequestId {
        self.name(WireIdentity::Request {
            owner: key.context,
            dma: key.tag.bank == TagKind::Dma,
            tag: key.tag.index,
            generation: key.tag.generation,
        })
    }

    fn build(
        m: &Machine,
        inputs: &AnalysisInputs<'_>,
        core: u8,
        owner: Option<Option<u8>>,
    ) -> Result<(AnalysisState, Self)> {
        let mut facts = Self::default();
        // Reset supplies only the deployment's immutable shape. Every mutable
        // field below comes from concrete engine state.
        let mut point = AnalysisState::bootstrap(inputs).map_err(|e| e.to_string())?;
        point.stage = Stage::Issue(core);
        point.phase = (m.cycle % 4) as u8;
        for (&id, c) in &m.contexts {
            let selected = inputs.for_core(id.core).map_err(|e| e.to_string())?;
            let active = facts.bank(c, id, false, m.cycle, &selected, m)?;
            let suspended = c
                .suspended
                .as_ref()
                .map(|u| {
                    let execution = facts.execution(&u.user, m.cycle, u.delay);
                    let alternate = u.resume.is_some_and(|(_, _, kind)| {
                        kind == crate::v1::verify::resume::ResumeKind::QuietAlternate
                    });
                    let execution = if alternate {
                        Execution::Running
                    } else if u.user.asynchronous.wait.is_some() {
                        Execution::Waiting
                    } else {
                        execution
                    };
                    let wait = if alternate {
                        None
                    } else {
                        facts.wait(&u.user, id, m.cycle)
                    };
                    let failure = u
                        .failure
                        .as_ref()
                        .map(|r| {
                            let q = facts.request(r, m.cycle, &selected, &u.user, 0)?;
                            Ok::<_, String>(FailedRequest {
                                identity: q.identity.unwrap(),
                                dma: r.state.key.tag.bank == TagKind::Dma,
                                tag: r.state.key.tag.index,
                                site: q.site,
                                wait_pc: u.user.pc,
                                operation: q.operation,
                                bytes: q.bytes,
                                max_progress: q.progress_bound(),
                                progress: q.progress,
                            })
                        })
                        .transpose()?;
                    let discarded = u
                        .discarded
                        .iter()
                        .map(|(pc, r)| {
                            let q = facts.request(r, m.cycle, &selected, &u.user, 0)?;
                            Ok(DiscardedRequest {
                                identity: q.identity.unwrap(),
                                dma: r.state.key.tag.bank == TagKind::Dma,
                                tag: r.state.key.tag.index,
                                site: q.site,
                                discard_pc: *pc,
                                operation: q.operation,
                                bytes: q.bytes,
                                max_progress: q.progress_bound(),
                                status: q.status,
                                progress: q.progress,
                            })
                        })
                        .collect::<Result<Vec<_>>>()?;
                    let bank = facts.bank(&u.user, id, true, m.cycle, &selected, m)?;
                    Ok::<_, String>(Box::new(Suspended {
                        pc: u.resume.map_or(u.user.pc, |(_, pc, _)| pc),
                        origin_pc: u.fault.pc,
                        handler_entry: u.handler,
                        bank,
                        execution,
                        wait,
                        cause: u.fault.cause,
                        failure,
                        discarded,
                        retryable: u.fault.retryable,
                        resume_entry: if alternate {
                            EntryKind::AlternateQuiet
                        } else {
                            EntryKind::Retry
                        },
                        drain: (u.fault.ready_cycle - u.fault.detected_cycle)
                            .try_into()
                            .map_err(|_| "suspended drain exceeds verifier horizon")?,
                    }))
                })
                .transpose()?;
            point.contexts.insert(
                id,
                ContextFacts {
                    pc: c.pc,
                    entry: c.entry,
                    bank: active,
                    execution: facts.execution(
                        c,
                        m.cycle,
                        c.issue_at.saturating_sub(m.cycle) as u64,
                    ),
                    wait: facts.wait(c, id, m.cycle),
                    suspended,
                    special: SpecialFacts {
                        tvec: c.trap.tvec,
                        epc: c.trap.epc,
                        retry: c.trap.retry,
                        alternate: c.trap.alternate,
                        irq_mask: c.trap.mask,
                        irq_may: c.trap.pending,
                        irq_must: c.trap.pending,
                        budgets: c.waits,
                        selector: c.trap.selector,
                    },
                },
            );
        }
        for (n, (dst, src)) in point.cores.iter_mut().zip(&m.cores).enumerate() {
            dst.owner = if n == core as usize {
                owner.unwrap_or(src.owner)
            } else {
                src.owner
            };
            dst.cursor = src.cursor;
            dst.dma_available = Some(src.dma_available as u32);
            dst.dma_cursor = src.dma_cursor;
            dst.commit_used = m.commit_used[n];
            dst.words = src.observed_words.clone();
            for (at, _, store) in &src.pending_stores {
                let range = store.range();
                if *at == m.cycle + 1 && range.len() == 8 && range.start.is_multiple_of(8) {
                    dst.pending_words.insert(
                        range.start as u64,
                        u64::from_le_bytes(store.bytes.as_slice().try_into().unwrap()),
                    );
                }
            }
            for (id, c) in &point.contexts {
                if id.core as usize == n {
                    for bank in std::iter::once(&c.bank).chain(c.suspended.iter().map(|u| &u.bank))
                    {
                        for (dst, &src) in dst
                            .ports
                            .iter_mut()
                            .flatten()
                            .zip(bank.registers.ports.iter().flatten())
                        {
                            *dst += u16::from(src);
                        }
                    }
                }
            }
        }
        for (dst, src) in point.ownership.iter_mut().zip(&m.objects) {
            dst.state = match src.owner {
                ownership::Owner::Held(id) => Ownership::Owned(id),
                ownership::Owner::Unknown => Ownership::Unknown,
                ownership::Owner::Transferring {
                    from,
                    to,
                    key,
                    consumed,
                } => {
                    let request = facts.request_id(key);
                    if consumed {
                        point.ownership_receipts.insert(request);
                    }
                    Ownership::Transferring { from, to, request }
                }
                ownership::Owner::Released { from, to, key } => {
                    let request = facts.request_id(key);
                    point.ownership_receipts.insert(request);
                    Ownership::Released { from, to, request }
                }
                ownership::Owner::Acquired { from, to, key } => Ownership::Acquired {
                    from,
                    to,
                    request: facts.request_id(key),
                },
            }
        }
        for (id, q) in &m.mailboxes {
            point
                .mailboxes
                .insert(*id, q.iter().map(|m| facts.message(m)).collect());
        }
        point.control_applied = m.applied_sites.clone();
        Ok((point, facts))
    }

    fn execution(&self, c: &Context, now: u128, delay: u64) -> Execution {
        if c.halted {
            Execution::Halted
        } else if let Some(fault) = &c.fault {
            if fault.cause == Cause::DoubleFault {
                Execution::DoubleFault
            } else {
                Execution::Faulted
            }
        } else if let Some(u) = &c.suspended
            && u.resume.is_some()
        {
            Execution::ResumeFetch(Countdown::exact(1))
        } else if let Some(u) = &c.suspended
            && now < u.fault.ready_cycle
        {
            Execution::Draining(Countdown::exact((u.fault.ready_cycle - now) as u64))
        } else if c.suspended.as_ref().is_some_and(|saved| {
            saved.handler.is_some() && c.issue_at == saved.fault.ready_cycle + 1
        }) && delay != 0
        {
            Execution::HandlerFetch(Countdown::exact(delay))
        } else if c.asynchronous.wait.is_some() {
            Execution::Waiting
        } else if delay != 0 {
            Execution::Delay(Countdown::exact(delay))
        } else {
            Execution::Running
        }
    }

    fn bank(
        &mut self,
        c: &Context,
        id: ContextId,
        suspended: bool,
        now: u128,
        inputs: &AnalysisInputs<'_>,
        m: &Machine,
    ) -> Result<BankFacts> {
        let names = origin_names(c);
        if names.len() > 64 {
            return Err("more than 64 live speculative identities at return".into());
        }
        let deps = |bank, index| mapped(&names, &c.provenance.get(Register::new(bank, index)));
        for value in c.provenance.registers.values() {
            if value.len() > 64 {
                return Err("too many speculative dependencies at return".into());
            }
        }
        let mut bank = BankFacts::reset(c.supervisor);
        bank.handler = c.suspended.is_some();
        let mut r = c.registers.clone();
        for w in &c.pending {
            let at = (w.ready_cycle - now) as usize;
            bank.registers.ready.insert(w.destination, at as u8);
            bank.registers.ports[model::port(w.destination.bank).unwrap()][at] += 1;
            let n = w.destination.index as usize;
            match w.destination.bank {
                Bank::Scalar => {
                    r.scalar[n] = w.value[0];
                    r.scalar_poison[n] = w.poisoned;
                }
                Bank::Vector => {
                    r.vector[n] = w.value;
                    r.vector_poison[n] = w.poisoned;
                }
                Bank::Predicate => r.predicate[n] = w.value[0] != 0,
                Bank::Branch => r.branch[n] = w.value[0],
                Bank::Lc => r.lc = w.value[0],
                Bank::Ec => r.ec = w.value[0],
                Bank::Rrb => r.rrb = w.value[0] as u8,
                Bank::Special => return Err("unmapped pending special write".into()),
            }
        }
        for &(r, at) in &c.cache_miss_results {
            let at = (at - now) as usize;
            bank.registers.ready.insert(r, at as u8);
            bank.registers.ports[0][at] += 1;
        }
        for n in 0..64 {
            bank.registers.scalar[n] = Value {
                poison: r.scalar_poison[n],
                dependencies: deps(Bank::Scalar, n as u8),
                ..Value::constant(r.scalar[n])
            };
        }
        for n in 0..32 {
            bank.registers.vector[n] = Value {
                range: Value::vector_words(r.vector[n]),
                poison: r.vector_poison[n],
                dependencies: deps(Bank::Vector, n as u8),
                ..Value::constant(0)
            };
        }
        for n in 0..16 {
            bank.registers.predicates[n].truth = if r.predicate[n] { 2 } else { 1 };
            let pred = &mut bank.registers.predicates[n];
            pred.condition = c.predicates[n].condition.map(comparison);
            pred.requirements = c.predicates[n]
                .requirements
                .clone()
                .map(|cs| cs.into_iter().map(comparison).collect());
            pred.dependencies = deps(Bank::Predicate, n as u8);
            for p in n + 1..16 {
                if !r.predicate[n] || !r.predicate[p] {
                    bank.registers.exclusive.insert((n as u8, p as u8));
                }
                if r.predicate[n] || r.predicate[p] {
                    bank.registers.exhaustive.insert((n as u8, p as u8));
                }
            }
        }
        for n in 0..8 {
            bank.registers.branch[n] = Value {
                dependencies: deps(Bank::Branch, n as u8),
                ..Value::constant(r.branch[n])
            };
            bank.registers.preparations[n] = c.preparations[n].as_ref().map(|p| Preparation {
                targets: BTreeSet::from([p.pc]),
                age: 4 - p.ready_cycle.saturating_sub(now).min(4) as u8,
            });
        }
        bank.registers.lc = Value {
            dependencies: deps(Bank::Lc, 0),
            ..Value::constant(r.lc)
        };
        bank.registers.ec = Value {
            dependencies: deps(Bank::Ec, 0),
            ..Value::constant(r.ec)
        };
        let local = |range: Option<&std::ops::Range<usize>>| {
            footprint(&Lease {
                space: AddressSpace::Local(id.core),
                base: range.map_or(0, |r| r.start as u64),
                bytes: range.map_or(0, |r| r.len() as u64),
                write: false,
            })
        };
        for (generation, origin) in &c.provenance.origins {
            let order = names[generation];
            bank.resources.speculation.insert(
                order,
                Speculation {
                    slot: origin.slot,
                    order: order as u8,
                    alias: origin.alias,
                    load: origin.pc,
                    destination: origin.destination,
                    footprint: local(origin.range.as_ref()),
                    checked: origin.checked,
                    bounded: !origin.bounds.is_empty(),
                    recovered: false,
                    checks: origin.checks.clone(),
                    bounds: origin.bounds.clone(),
                },
            );
        }
        bank.registers.rrb = r.rrb;
        self.banks.insert(
            ResumeBankId {
                context: id,
                suspended,
            },
            r,
        );
        for entry in &c.memory.act {
            bank.resources.act.push(Act {
                origin: c.provenance.act.get(&entry.scalar).map(|id| names[id]),
                destination: entry.scalar,
                valid: entry.valid,
                footprint: footprint(&Lease {
                    space: AddressSpace::Local(id.core),
                    base: entry.base,
                    bytes: entry.width.into(),
                    write: false,
                }),
            });
            if entry.valid {
                bank.resources.act_possible.insert(entry.scalar);
            }
        }
        let stores = |stores: &[memory::Store]| -> (Vec<Footprint>, Vec<Value>) {
            stores
                .iter()
                .map(|s| {
                    let data = u64::from_le_bytes(s.bytes.as_slice().try_into().unwrap());
                    (
                        footprint(&Lease {
                            space: AddressSpace::Local(id.core),
                            base: s.range().start as u64,
                            bytes: 8,
                            write: true,
                        }),
                        Value {
                            dependencies: mapped(&names, &s.dependencies),
                            ..Value::constant(data)
                        },
                    )
                })
                .unzip()
        };
        if let Some(s) = &c.memory.stores {
            (bank.resources.stores, bank.resources.store_values) = stores(s);
        }
        if let Some((at, s)) = &c.memory.commit {
            bank.resources.commit_remaining = (at - now) as u8;
            (bank.resources.commit, bank.resources.commit_values) = stores(s);
        }
        bank.resources.cache = c.cache.resume_facts(c, now, m);
        let mut requests: Vec<_> = c.asynchronous.requests.values().collect();
        requests.sort_by_key(|r| r.state.key.sequence);
        for (n, r) in requests.into_iter().enumerate() {
            let q = self.request(r, now, inputs, c, (n + 1) as u16)?;
            let tag = r.state.key.tag;
            if tag.bank == TagKind::Dma {
                bank.resources.dma[tag.index as usize] = Some(q);
            } else {
                bank.resources.tags[tag.index as usize] = Some(q);
            }
        }
        Ok(bank)
    }

    fn request(
        &mut self,
        request: &fabric::LiveRequest,
        now: u128,
        inputs: &AnalysisInputs<'_>,
        c: &Context,
        order: u16,
    ) -> Result<Request> {
        let r = &request.state;
        let tag = r.key.tag;
        let instruction = inputs
            .program()
            .bundles()
            .get(&r.issue_pc)
            .and_then(|b| {
                b.instructions.iter().find(|i| {
                    i.opcode == r.opcode
                        && match i.descriptor {
                            Descriptor::Dma { tag: t, .. } => t == tag.index,
                            _ => i.rd == tag.index,
                        }
                })
            })
            .ok_or("request allocation instruction missing")?;
        let (bytes, extent, work, action) = match &request.work {
            fabric::Work::Empty if r.opcode != Opcode::ScFill => (
                0,
                0,
                0,
                if r.opcode == Opcode::ScFlush {
                    TagAction::Flush
                } else {
                    TagAction::Ordinary
                },
            ),
            fabric::Work::Word(_) | fabric::Work::Send(_) => (8, 8, 8, TagAction::Ordinary),
            fabric::Work::Transfer(t) => (t.total(), t.total(), t.total(), TagAction::Ordinary),
            fabric::Work::Cache(w) if r.opcode == Opcode::ScFlush => {
                (c.cache.configured_bytes(), 0, w.total(), TagAction::Flush)
            }
            fabric::Work::Cache(_) | fabric::Work::Empty if r.opcode == Opcode::ScFill => {
                let line = c.cache.configured_line();
                let set = match request.cache_reservation {
                    Some(cache::Reservation::Set(n)) => n as u16,
                    _ => return Err("cache fill set missing".into()),
                };
                let (bytes, work) = match &request.work {
                    fabric::Work::Cache(w) => (line, w.total()),
                    _ => (0, 0),
                };
                (
                    bytes,
                    bytes,
                    work,
                    TagAction::Fill {
                        line: Some(r.captured[0] / line),
                        sets: BTreeSet::from([set]),
                    },
                )
            }
            _ => return Err("request did not establish an exact resume extent".into()),
        };
        let raw = |reg| -> Result<u64> {
            use Opcode::*;
            if reg == 0 {
                return Ok(0);
            }
            let i = instruction;
            match r.opcode {
                ScFill => Ok(r.captured[0]),
                ScFlush => Ok(0),
                _ if dma::supports(i) => Ok(if reg == i.ra {
                    r.captured[1]
                } else if reg == i.rb {
                    r.captured[2]
                } else if reg == i.rd {
                    r.captured[0]
                } else if matches!(i.descriptor, Descriptor::Dma { row_bytes: Some(n), .. } if reg == n)
                {
                    r.captured[3]
                } else {
                    r.captured[4]
                }),
                _ if i.ra == reg => Ok(r.captured[0]),
                _ if i.rb == reg => Ok(r.captured[1]),
                AmoCas => Ok(r.captured[2]),
                _ => Err("request operand has no concrete capture".into()),
            }
        };
        let operands = crate::v1::verify::memory::capture_registers(instruction)
            .into_iter()
            .map(|reg| {
                raw(reg).map(|bits| Value {
                    dependencies: request
                        .dependencies
                        .get(&reg)
                        .filter(|_| order != 0)
                        .map_or_else(BTreeSet::new, |deps| mapped(&origin_names(c), deps)),
                    ..Value::constant(bits)
                })
            })
            .collect::<Result<_>>()?;
        let mut leases = r.leases.clone();
        match r.opcode {
            Opcode::Ifetch if leases.is_empty() => leases.push(Lease {
                space: AddressSpace::InstructionStaging(r.key.context.core),
                base: r.captured[0],
                bytes: 0,
                write: true,
            }),
            Opcode::DmaCopy => merge_leases(&mut leases, 0),
            Opcode::DmaGather | Opcode::DmaScatter => {
                leases.rotate_right(2);
                merge_leases(&mut leases, 2);
            }
            _ => {}
        }
        Ok(Request {
            leases: leases.iter().map(footprint).collect(),
            bytes,
            extent: WordRange::constant(extent),
            work: WordRange::constant(work),
            status: match r.outcome {
                None => RequestStatus::PENDING,
                Some(RequestOutcome::Error { .. }) => RequestStatus::ERROR,
                Some(RequestOutcome::Success(_)) => RequestStatus::SUCCESS,
            },
            eligible: r.ready <= now,
            operands,
            identity: Some(self.request_id(r.key)),
            release: if let fabric::Work::Send(m) = &request.work {
                m.ownership_release.map(|key| self.request_id(key))
            } else {
                None
            },
            site: r.issue_pc,
            operation: r.opcode,
            progress: Progress {
                confirmed: WordRange::constant(r.progress.completed),
                blocks: r.progress.unit == ProgressUnit::Blocks,
                irreversible: r.progress.irreversible,
            },
            action,
            order,
        })
    }

    fn wait(&mut self, c: &Context, id: ContextId, now: u128) -> Option<WaitFacts> {
        let w = c.asynchronous.wait.as_ref()?;
        let state = &w.state;
        let mut requests = state.requests.iter().map(|&key| self.request_id(key));
        let request = if state.kind == WaitKind::Fence {
            None
        } else {
            requests.next()
        };
        let fence = requests.collect();
        Some(WaitFacts {
            identity: self.name(WireIdentity::Wait {
                owner: id,
                sequence: state.sequence,
            }),
            pc: state.pc,
            continuation: w.next,
            kind: match state.kind {
                WaitKind::Async => crate::v1::verify::state::WaitKind::Async,
                WaitKind::Dma => crate::v1::verify::state::WaitKind::Dma,
                WaitKind::Mailbox => crate::v1::verify::state::WaitKind::Mailbox,
                WaitKind::Fence => crate::v1::verify::state::WaitKind::Fence,
            },
            destination: state.destination,
            request,
            fence,
            original_budget: state.deadline.map(|t| (t - state.start) as u64),
            deadline: state
                .deadline
                .map(|t| Countdown::exact(t.saturating_sub(now) as u64)),
            minimum: Countdown::exact((state.start + 1).saturating_sub(now) as u64),
            outcome: if w.expired {
                Outcome::Deadline
            } else {
                match state.latched {
                    None => Outcome::Pending,
                    Some(RequestOutcome::Error { .. }) => Outcome::External,
                    Some(RequestOutcome::Success(_)) => Outcome::Success,
                }
            },
            failure: w.failure.map(|key| self.request_id(key)),
            message: w.message.as_ref().map(|m| self.message(m)),
            publication: Countdown::exact(w.service),
        })
    }

    fn message(&mut self, m: &MailboxEntry) -> Message {
        Message {
            identity: self.name(WireIdentity::Message {
                sender: m.sender,
                sequence: m.sequence,
            }),
            sender: Some(m.sender),
            release: m.ownership_release.map(|key| self.request_id(key)),
            value: Value::constant(m.value),
        }
    }
}

pub(super) fn footprint(l: &Lease) -> Footprint {
    Footprint {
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
    }
}

fn merge_leases(leases: &mut Vec<Lease>, skip: usize) {
    let mut joined = BTreeMap::<_, Lease>::new();
    for l in leases.drain(skip..) {
        joined
            .entry(l.space)
            .and_modify(|old| {
                let end = (old.base + old.bytes).max(l.base + l.bytes);
                old.base = old.base.min(l.base);
                old.bytes = end - old.base;
                old.write |= l.write;
            })
            .or_insert(l);
    }
    leases.extend(joined.into_values());
}

fn origin_names(c: &Context) -> BTreeMap<u128, usize> {
    c.provenance
        .origins
        .keys()
        .enumerate()
        .map(|(n, id)| (*id, n + 1))
        .collect()
}

fn mapped(names: &BTreeMap<u128, usize>, deps: &provenance::Dependencies) -> BTreeSet<usize> {
    deps.iter().map(|id| names[id]).collect()
}

fn comparison(c: provenance::Comparison) -> Condition {
    Condition {
        opcode: c.opcode,
        left: c.left,
        right: c.right,
        positive: c.positive,
        pc: c.pc,
    }
}
