//! Validate representation invariants before any keying, indexing or execution.
use super::super::{domain::WordRange, request::RequestId, time::Countdown};
use super::*;
use crate::v1::{Bank, Opcode};
fn need(ok: bool, field: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(error(
            "certificate structure",
            &format!("invalid {field}"),
            "discard malformed facts and derive them from checked predecessor transitions",
        ))
    }
}
fn range(r: WordRange) -> Result<()> {
    need(
        r.stride() != 0 && r.min() <= r.max() && (r.max() - r.min()).is_multiple_of(r.stride()),
        "interval/congruence",
    )
}
fn timer(t: Countdown) -> Result<()> {
    need(t.lo <= t.hi && t.residues != 0, "relative-time interval")?;
    // Endpoints may be envelopes rather than represented values. There must be
    // at least one residue inside the interval, and near partitions are exact.
    need(
        (0..64).any(|n| {
            t.lo.checked_add(n)
                .is_some_and(|v| v <= t.hi && t.residues & (1 << (v % 64)) != 0)
        }),
        "empty timing residues",
    )?;
    need(
        if t.hi <= 17 {
            t.lo == t.hi && t.residues & (1 << (t.lo % 64)) != 0
        } else {
            t.lo >= 18
        },
        "unsplit near/far timing partition",
    )
}
fn affine(a: Option<Affine>) -> Result<()> {
    if let Some(a) = a {
        need(
            a.symbol != 0 && a.scale > 0 && a.offset.abs_diff(0) < (1u128 << 96),
            "affine identity/offset bound",
        )?;
    }
    Ok(())
}
fn value(v: &Value, _input: &AnalysisInputs<'_>, atoms: &mut usize) -> Result<()> {
    range(v.range)?;
    affine(v.affine)?;
    need(
        v.dependencies.len() <= 64 && !v.dependencies.contains(&0),
        "speculative dependency reference",
    )?;
    *atoms += v.dependencies.len();
    Ok(())
}
fn footprint(f: &Footprint, input: &AnalysisInputs<'_>) -> Result<()> {
    range(f.starts)?;
    affine(f.affine)?;
    let bytes = match f.space {
        Space::Local(core) => {
            need(core < input.profile().cores(), "local footprint core")?;
            input.profile().local_bytes
        }
        Space::Instruction(core) => {
            need(core < input.profile().cores(), "instruction footprint core")?;
            input.profile().code_bytes()
        }
        Space::Dram => input.profile().dram_bytes,
        Space::Shared => input.profile().shared_bytes,
    };
    // Widened start envelopes can include faulting addresses; retain those
    // possibilities. Nonwrapping endpoint/ownership proofs belong to Step 3A.
    need(f.bytes <= bytes, "footprint width")
}
fn definition(id: RequestId, definitions: &mut BTreeSet<RequestId>) -> Result<()> {
    need(
        id.0 != 0 && definitions.insert(id),
        "duplicate or zero allocation identity",
    )
}
fn bank(
    b: &BankFacts,
    input: &AnalysisInputs<'_>,
    defs: &mut BTreeSet<RequestId>,
    budget: &mut Budget,
) -> Result<()> {
    let r = &b.registers;
    let x = &b.resources;
    let p = input.profile();
    let mut atoms = 0;
    budget.charge(8 + (x.act.len() + x.speculation.len() + x.stores.len() + x.commit.len()) / 8)?;
    need(
        r.rrb < 64 && (!b.handler || b.supervisor),
        "bank mapping/privilege",
    )?;
    need(
        r.scalar[0] == Value::constant(0)
            && r.predicates[0].truth == 2
            && r.predicates[0].condition.is_none()
            && r.predicates[0].requirements.iter().all(Vec::is_empty)
            && r.predicates[0].dependencies.is_empty(),
        "constant r0/p0",
    )?;
    for v in r
        .scalar
        .iter()
        .chain(&r.vector)
        .chain(&r.branch)
        .chain([&r.lc, &r.ec])
    {
        value(v, input, &mut atoms)?;
        need(
            v.dependencies
                .iter()
                .all(|id| x.speculation.contains_key(id)),
            "dangling speculative value identity",
        )?;
    }
    need(
        r.vector.iter().all(|v| {
            v.affine.is_none() && (v.range == WordRange::TOP || v.range.max() <= u32::MAX as u64)
        }),
        "unsigned vector lane summary",
    )?;
    need(
        x.stores.len() == x.store_values.len() && x.commit.len() == x.commit_values.len(),
        "ordered store data shape",
    )?;
    for v in x.store_values.iter().chain(&x.commit_values) {
        value(v, input, &mut atoms)?;
        need(
            !v.poison
                && v.dependencies
                    .iter()
                    .all(|id| x.speculation.contains_key(id)),
            "store data poison/origin",
        )?;
    }
    for v in &r.predicates {
        need(
            (1..=3).contains(&v.truth) && v.dependencies.len() <= 64,
            "predicate truth/dependency capacity",
        )?;
        for pc in &v.dependencies {
            need(
                x.speculation.contains_key(pc),
                "predicate dependency origin",
            )?;
        }
        atoms += v.dependencies.len();
        need(
            v.requirements.iter().all(|cs| cs.len() <= 16),
            "predicate condition capacity",
        )?;
        for c in v
            .condition
            .iter()
            .chain(v.requirements.iter().flatten())
            .copied()
        {
            need(
                c.left < 64
                    && c.right < 64
                    && input.program().bundles().get(&c.pc).is_some_and(|b| {
                        b.instructions.iter().any(|i| {
                            i.opcode == c.opcode && i.opcode.spec().name.starts_with("cmp.")
                        })
                    }),
                "predicate condition reference",
            )?;
        }
    }
    for (a, b) in r.exclusive.iter().chain(&r.exhaustive) {
        need(*a < *b && *b < 16, "predicate relationship")?;
    }
    for (reg, t) in &r.ready {
        let width = match reg.bank {
            Bank::Scalar => 64,
            Bank::Vector => 32,
            Bank::Predicate => 16,
            Bank::Branch => 8,
            Bank::Lc | Bank::Ec | Bank::Rrb => 1,
            Bank::Special => 43,
        };
        need(
            reg.index < width && !reg.constant() && (1..=16).contains(t),
            "pending physical destination",
        )?;
        let k = match reg.bank {
            Bank::Scalar => 0,
            Bank::Vector => 1,
            Bank::Predicate => 2,
            Bank::Branch => 3,
            Bank::Lc => 4,
            Bank::Ec => 5,
            Bank::Rrb => 6,
            Bank::Special => 7,
        };
        need(
            k == 7 || r.ports[k][*t as usize] != 0,
            "pending destination writeback reservation",
        )?;
    }
    for prep in r.preparations.iter().flatten() {
        need(
            prep.age <= 4
                && !prep.targets.is_empty()
                && prep
                    .targets
                    .iter()
                    .all(|pc| input.program().control().preparations.contains(pc)),
            "preparation provenance/age",
        )?;
    }
    let mut orders = BTreeSet::new();
    for (n, request) in x.tags.iter().chain(&x.dma).enumerate() {
        if let Some(q) = request {
            definition(
                q.identity.ok_or_else(|| {
                    error(
                        "certificate structure",
                        "unbound request identity",
                        "bind each issue allocation",
                    )
                })?,
                defs,
            )?;
            need(
                q.order > 0 && orders.insert(q.order),
                "duplicate/zero request order",
            )?;
            need(
                q.status.bits() != 0 && q.status.bits() & !7 == 0,
                "request status bitset",
            )?;
            need(
                q.operands.len() >= 2 && q.operands.len() <= 8 && q.bytes <= p.max_dma_bytes,
                "request capture shape/size",
            )?;
            range(q.extent)?;
            need(
                q.extent.max() <= q.bytes,
                "request extent/reservation bound",
            )?;
            need(
                input.program().bundles().get(&q.site).is_some_and(|b| {
                    b.instructions.iter().any(|i| {
                        i.opcode == q.operation
                            && q.operands.len() == super::super::memory::capture_registers(i).len()
                            && i.resources().contains(
                                &crate::v1::effects::ResourceEffect::Allocate(
                                    if n >= 16 {
                                        crate::v1::effects::TagBank::Dma
                                    } else {
                                        crate::v1::effects::TagBank::Async
                                    },
                                    if n >= 16 { (n - 16) as u8 } else { n as u8 },
                                ),
                            )
                    })
                }),
                "request instruction origin",
            )?;
            let is_dma = matches!(
                q.operation,
                Opcode::DmaGet
                    | Opcode::DmaPut
                    | Opcode::DmaCopy
                    | Opcode::DmaGet2d
                    | Opcode::DmaGather
                    | Opcode::DmaScatter
                    | Opcode::ScFill
                    | Opcode::ScFlush
                    | Opcode::Ifetch
            );
            need((n >= 16) == is_dma, "request tag bank")?;
            for v in &q.operands {
                value(v, input, &mut atoms)?;
                need(
                    !v.poison
                        && v.dependencies
                            .iter()
                            .all(|id| x.speculation.contains_key(id)),
                    "captured operand poison/dependency",
                )?;
            }
            range(q.work)?;
            need(
                q.work.max()
                    <= q.bytes
                        .saturating_mul(if q.operation == Opcode::ScFill { 2 } else { 1 }),
                "external work bound",
            )?;
            range(q.progress.confirmed)?;
            need(
                q.progress.blocks == matches!(q.operation, Opcode::DmaGather | Opcode::DmaScatter)
                    && q.progress.confirmed.max() <= q.progress_bound(),
                "request progress units/bounds",
            )?;
            for f in &q.leases {
                footprint(f, input)?;
            }
            if let TagAction::Fill { sets, .. } = &q.action {
                need(
                    x.cache
                        .as_ref()
                        .is_some_and(|c| sets.iter().all(|s| *s < c.sets)),
                    "cache-fill reservation",
                )?;
            }
        }
    }
    need(
        atoms <= 4096 && x.speculation.len() <= 64,
        "dependency atom budget",
    )?;
    need(
        x.stores.len() <= p.ssb_entries as usize
            && x.commit.len() <= p.ssb_entries as usize
            && x.commit_remaining <= 16
            && (x.commit_remaining != 0 || x.commit.is_empty())
            && (x.commit_remaining == 0 || x.stores.is_empty()),
        "store epoch/commit structure",
    )?;
    for f in x.stores.iter().chain(&x.commit) {
        footprint(f, input)?;
    }
    if let Some(c) = &x.cache {
        budget.charge(
            1 + c.resident.len()
                + c.occupied.len()
                + c.absent.len()
                + c.fresh.len()
                + c.remote.len(),
        )?;
        need(
            c.line.is_power_of_two()
                && (64..=1024).contains(&c.line)
                && c.sets.is_power_of_two()
                && (1..=4).contains(&c.ways),
            "cache geometry",
        )?;
        need(c.remote.len() <= 4096, "remote cache proof capacity")?;
        need(
            c.resident
                .iter()
                .chain(&c.absent)
                .chain(&c.fresh)
                .chain(&c.pinned)
                .chain(c.remote.keys())
                .all(|l| *l <= u64::MAX / c.line),
            "cache global line identity",
        )?;
        for (line, f) in &c.remote {
            footprint(f, input)?;
            let global = *line * c.line;
            need(
                matches!(f.space,Space::Local(core) if (global>>60)==2&&((global>>48)&0xfff)==core as u64&&(global&0x3fff_0000_0000)==0)
                    && f.starts.singleton() == Some(global & 0xffff_ffff)
                    && f.affine.is_none()
                    && !f.write
                    && f.bytes == c.line,
                "remote cache backing shape",
            )?;
        }
        need(
            c.resident.is_disjoint(&c.absent) && c.absent.len() <= 4096 && c.fresh.len() <= 4096,
            "cache absence/freshness facts",
        )?;
        let bytes = c
            .line
            .checked_mul(c.sets as u64)
            .and_then(|n| n.checked_mul(c.ways as u64));
        need(
            bytes.is_some_and(|n| {
                c.base
                    .checked_add(n)
                    .is_some_and(|end| end <= p.local_bytes)
            }) && c.base.is_multiple_of(c.line)
                && c.sets as u32 * c.ways as u32 <= p.cache_entries as u32,
            "cache capacity/address",
        )?;
        need(
            c.resident.len() <= p.cache_entries as usize
                && c.pinned.len() <= p.cache_entries as usize
                && c.dirty.iter().all(|s| *s < c.sets)
                && c.busy
                    .iter()
                    .all(|(s, n)| *s < c.sets && ((1..=4).contains(n) || *n == 255)),
            "cache line/set reservations",
        )?;
        let mut counts = BTreeMap::new();
        for line in &c.resident {
            *counts.entry(c.set(*line)).or_insert(0usize) += 1;
        }
        need(
            c.occupied
                .iter()
                .all(|(set, n)| *set < c.sets && *n > 0 && *n <= c.ways)
                && counts
                    .iter()
                    .all(|(set, n)| *n <= c.occupied.get(set).copied().unwrap_or(0) as usize),
            "cache guaranteed residency/occupied-way upper bound",
        )?;
    }
    need(
        x.act.len() <= p.act_entries as usize && x.act_possible.iter().all(|r| *r > 0 && *r < 64),
        "ACT capacity/possible destinations",
    )?;
    let mut destinations = BTreeSet::new();
    for a in &x.act {
        need(
            a.destination < 64
                && destinations.insert(a.destination)
                && (!a.valid || x.act_possible.contains(&a.destination)),
            "ACT destination identity",
        )?;
        footprint(&a.footprint, input)?;
        need(
            a.origin.is_none_or(|id| {
                x.speculation
                    .get(&id)
                    .is_some_and(|s| s.alias && s.destination == a.destination)
            }),
            "ACT origin reference",
        )?;
    }
    let mut orders = BTreeSet::new();
    for (pc, s) in &x.speculation {
        need(
            *pc != 0
                && s.destination > 0
                && s.destination < 64
                && s.order > 0
                && orders.insert(s.order)
                && input
                    .program()
                    .bundles()
                    .get(&s.load)
                    .and_then(|b| b.instructions.get(s.slot as usize))
                    .is_some_and(|i| {
                        matches!(
                            i.opcode,
                            Opcode::LdS | Opcode::LdSa | Opcode::LdA | Opcode::LdC
                        ) && s.alias == (i.opcode != Opcode::LdS)
                    })
                && s.bounds
                    .iter()
                    .all(|pc| input.program().bundles().contains_key(pc))
                && s.checks.iter().all(|pc| {
                    input.program().bundles().get(pc).is_some_and(|b| {
                        b.instructions
                            .iter()
                            .any(|i| matches!(i.opcode, Opcode::ChkS | Opcode::ChkA | Opcode::LdC))
                    })
                }),
            "speculation identity",
        )?;
        footprint(&s.footprint, input)?;
    }
    Ok(())
}
fn execution(e: &Execution) -> Result<()> {
    if let Some(t) = e.timer() {
        timer(t)?;
        need(!t.zero(), "zero remaining execution delay")?;
    }
    Ok(())
}
fn wait(
    w: &WaitFacts,
    bank: &BankFacts,
    s: &AnalysisState,
    id: ContextId,
    input: &AnalysisInputs<'_>,
    defs: &mut BTreeSet<RequestId>,
    discarded: &[DiscardedRequest],
) -> Result<()> {
    definition(w.identity, defs)?;
    timer(w.minimum)?;
    let t = w.publication;
    need(
        t.lo <= t.hi
            && t.hi <= input.profile().max_dma_bytes
            && t.residues != 0
            && (0..64).any(|n| {
                t.lo.checked_add(n)
                    .is_some_and(|v| v <= t.hi && t.residues & (1 << (v % 64)) != 0)
            })
            && (t.lo > 0 || t.hi == 0 && t.contains(0)),
        "publication byte interval/zero boundary",
    )?;
    if let Some(q) = w.request.and_then(|r| s.request(id, r)) {
        need(t.hi <= q.extent.max(), "publication extent bound")?;
    }
    need(w.kind == WaitKind::Dma || t.zero(), "non-DMA publication")?;
    need(w.minimum.hi <= 1, "wait minimum delay")?;
    need(
        match (w.original_budget, w.deadline) {
            (None, None) => true,
            (Some(n), Some(t)) if n > 0 => {
                timer(t)?;
                t.lo <= n
            }
            _ => false,
        },
        "original wait budget/deadline",
    )?;
    let b = input.program().bundles().get(&w.pc).ok_or_else(|| {
        error(
            "certificate structure",
            "wait PC is not a bundle",
            "retain its decoded issue origin",
        )
    })?;
    need(
        w.continuation == b.end && b.instructions.len() == 1,
        "wait continuation",
    )?;
    let i = &b.instructions[0];
    let refs: Vec<_> = bank
        .resources
        .tags
        .iter()
        .chain(&bank.resources.dma)
        .flatten()
        .filter_map(|r| r.identity)
        .collect();
    need(
        w.request.is_none_or(|r| {
            refs.contains(&r)
                || discarded.iter().any(|d| {
                    d.identity == r
                        && match w.kind {
                            WaitKind::Async => !d.dma && d.tag == i.ra,
                            WaitKind::Dma => d.dma && d.tag == i.rd,
                            _ => false,
                        }
                })
        }) && w
            .fence
            .iter()
            .all(|r| refs.contains(r) || discarded.iter().any(|d| d.identity == *r)),
        "dangling wait allocation",
    )?;
    need(
        (w.outcome == Outcome::External) == w.failure.is_some()
            && w.failure
                .is_none_or(|r| Some(r) == w.request || w.fence.contains(&r)),
        "latched failure identity/outcome",
    )?;
    if let Some(failure) = w.failure
        && let Some(q) = s.request(id, failure)
    {
        need(
            q.status.bits() == 4,
            "latched failure has nonterminal request status",
        )?;
    }
    if let Some(q) = w
        .failure
        .and_then(|r| discarded.iter().find(|d| d.identity == r))
    {
        need(q.status.bits() == 4, "discarded latched error status")?;
    }
    need(
        match w.kind {
            WaitKind::Async => {
                i.opcode == Opcode::LdgWait && w.request.is_some() && w.fence.is_empty()
            }
            WaitKind::Dma => {
                i.opcode == Opcode::DmaWait
                    && w.request.is_some()
                    && w.destination.is_none()
                    && w.fence.is_empty()
            }
            WaitKind::Mailbox => {
                i.opcode == Opcode::MboxRecv && w.request.is_none() && w.fence.is_empty()
            }
            WaitKind::Fence => {
                i.opcode == Opcode::Fence && w.request.is_none() && w.destination.is_none()
            }
        },
        "wait kind/capture",
    )?;
    if let Some(r) = w.destination {
        need(
            r.bank == Bank::Scalar && r.index < 64,
            "wait physical destination",
        )?;
    }
    if let Some(m) = &w.message {
        need(
            w.kind == WaitKind::Mailbox
                && w.outcome == Outcome::Success
                && s.mailboxes[&id]
                    .front()
                    .is_some_and(|q| q.identity == m.identity && q.sender == m.sender),
            "latched mailbox identity",
        )?;
    }
    Ok(())
}
pub(super) fn state(
    s: &AnalysisState,
    input: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<()> {
    let p = input.profile();
    let enabled: BTreeSet<_> = input
        .deployment()
        .entries()
        .iter()
        .map(|e| e.context)
        .collect();
    need(s.identity == input.identity(), "exact input identity")?;
    need(
        s.contexts.keys().copied().collect::<BTreeSet<_>>() == enabled
            && s.cores.len() == p.cores() as usize,
        "deployment context/core membership",
    )?;
    let queues: BTreeSet<_> = (0..p.cores())
        .flat_map(|core| (0..p.contexts()).map(move |thread| ContextId { core, thread }))
        .collect();
    need(
        s.mailboxes.keys().copied().collect::<BTreeSet<_>>() == queues && s.phase < 4,
        "mailbox membership/scheduling phase",
    )?;
    need(
        match s.stage {
            Stage::Issue(core) => core < p.cores(),
            Stage::External(n) => n <= s.contexts.len(),
            Stage::Latch(n) | Stage::Interrupt(n) | Stage::Publish(n) => n < s.contexts.len(),
            _ => true,
        },
        "boundary stage index",
    )?;
    need(
        s.control_applied
            .iter()
            .all(|n| *n < input.proposals().len()),
        "control proposal reference",
    )?;
    let mut defs = BTreeSet::new();
    let mut allocations = BTreeSet::new();
    for (id, c) in &s.contexts {
        let selected = input.for_core(id.core)?;
        let input = &selected;

        budget.charge(1)?;
        need(input.program().bundles().contains_key(&c.pc), "active PC")?;
        need(
            c.special.budgets.iter().all(|n| *n > 0)
                && c.special.irq_must & !c.special.irq_may == 0,
            "special budget/interrupt facts",
        )?;
        need(
            c.special.tvec == 0
                || input
                    .image()
                    .handlers()
                    .iter()
                    .any(|h| h.pc == c.special.tvec),
            "TVEC handler declaration",
        )?;
        if let Some(v) = c.special.selector {
            let bank = (v >> 6) & 3;
            let idx = v & 63;
            need(
                v < 1024
                    && (bank == 1 || v >> 8 == 0)
                    && match bank {
                        0 => true,
                        1 => idx < 32,
                        2 => idx < 16,
                        _ => idx <= 10,
                    },
                "saved-state selector",
            )?;
        }
        execution(&c.execution)?;
        bank(&c.bank, input, &mut defs, budget).map_err(|e| e.at(*id, c.pc, None))?;
        if let Some(u) = &c.suspended {
            need(
                c.bank.handler
                    && !u.bank.handler
                    && u.drain <= p.drain_bound
                    && input.program().bundles().contains_key(&u.pc),
                "suspended bank/origin/drain",
            )?;
            need(
                input.program().bundles().contains_key(&u.origin_pc)
                    && (u.pc == u.origin_pc || u.resume_entry == EntryKind::AlternateQuiet),
                "suspended original PC/restart relationship",
            )?;
            need(
                u.handler_entry
                    .is_none_or(|pc| input.image().handlers().iter().any(|h| h.pc == pc))
                    && (u.handler_entry.is_some()
                        || matches!(c.execution, Execution::Faulted | Execution::DoubleFault)
                        || matches!(c.execution, Execution::ResumeFetch(_))
                            && u.retryable
                            && c.special.retry
                            && c.special.epc == u.pc),
                "suspended handler origin",
            )?;
            execution(&u.execution)?;
            need(
                matches!(u.execution, Execution::Waiting) == u.wait.is_some(),
                "suspended wait/execution consistency",
            )?;
            bank(&u.bank, input, &mut defs, budget)?;
        } else {
            need(
                !c.bank.handler
                    && !matches!(
                        c.execution,
                        Execution::Draining(_)
                            | Execution::HandlerFetch(_)
                            | Execution::ResumeFetch(_)
                            | Execution::DoubleFault
                    ),
                "handler bank without suspension",
            )?;
        }
        need(
            c.suspended.is_none() || c.wait.is_none(),
            "duplicate active and suspended wait",
        )?;
        need(
            matches!(c.execution, Execution::Waiting) == c.wait.is_some(),
            "blocked context without wait",
        )?;
        for b in std::iter::once(&c.bank).chain(c.suspended.iter().map(|u| &u.bank)) {
            allocations.extend(
                b.resources
                    .tags
                    .iter()
                    .chain(&b.resources.dma)
                    .flatten()
                    .filter_map(|r| r.identity),
            );
        }
    }
    let mut discarded = BTreeMap::new();
    for (id, c) in &s.contexts {
        let selected = input.for_core(id.core)?;
        let input = &selected;

        if let Some(u) = &c.suspended {
            need(
                u.discarded.len() <= 24,
                "discarded request history capacity",
            )?;
            let mut tags = BTreeSet::new();
            for d in &u.discarded {
                budget.charge(1)?;
                definition(d.identity, &mut defs)?;
                need(
                    d.tag < if d.dma { 8 } else { 16 }
                        && tags.insert((d.dma, d.tag))
                        && discarded.insert(d.identity, (*id, d)).is_none(),
                    "discarded request identity/tag",
                )?;
                let table = if d.dma {
                    &u.bank.resources.dma[..]
                } else {
                    &u.bank.resources.tags[..]
                };
                need(
                    table[d.tag as usize].is_none(),
                    "discarded tag still allocated",
                )?;
                need(
                    matches!(d.status.bits(), 2 | 4 | 6),
                    "discarded request must be terminal",
                )?;
                range(d.progress.confirmed)?;
                need(
                    d.bytes <= p.max_dma_bytes
                        && d.progress.confirmed.max() <= d.max_progress
                        && (d.progress.blocks
                            || d.max_progress
                                <= d.bytes.saturating_mul(if d.operation == Opcode::ScFill {
                                    2
                                } else {
                                    1
                                }))
                        && d.progress.blocks
                            == matches!(d.operation, Opcode::DmaGather | Opcode::DmaScatter),
                    "discarded request progress units/bounds",
                )?;
                need(
                    input.program().bundles().get(&d.site).is_some_and(|b| {
                        b.instructions.iter().any(|i| {
                            i.opcode == d.operation
                                && i.resources().contains(
                                    &crate::v1::effects::ResourceEffect::Allocate(
                                        if d.dma {
                                            crate::v1::effects::TagBank::Dma
                                        } else {
                                            crate::v1::effects::TagBank::Async
                                        },
                                        d.tag,
                                    ),
                                )
                        })
                    }),
                    "discarded request allocation origin",
                )?;
                need(
                    input
                        .program()
                        .bundles()
                        .get(&d.discard_pc)
                        .is_some_and(|b| {
                            b.instructions.len() == 1
                                && b.instructions[0].opcode == Opcode::TagCancel
                                && b.instructions[0].rd == d.tag
                                && (b.instructions[0].ra != 0) == d.dma
                        }),
                    "discarded request cancellation origin",
                )?;
            }
        }
    }
    for (id, c) in &s.contexts {
        let selected = input.for_core(id.core)?;
        let input = &selected;

        if let Some(w) = &c.wait {
            wait(w, &c.bank, s, *id, input, &mut defs, &[])?;
        }
        if let Some(u) = &c.suspended
            && let Some(w) = &u.wait
        {
            wait(w, &u.bank, s, *id, input, &mut defs, &u.discarded)?;
        }
    }
    let mut archived = BTreeSet::new();
    for (id, c) in &s.contexts {
        let selected = input.for_core(id.core)?;
        let input = &selected;

        if let Some(u) = &c.suspended {
            need(
                u.cause != crate::v1::diagnostic::Cause::External || u.failure.is_some(),
                "external fault without retained evidence",
            )?;
            if let Some(f) = &u.failure {
                budget.charge(1)?;
                need(
                    f.identity.0 != 0
                        && archived.insert(f.identity)
                        && f.tag < if f.dma { 8 } else { 16 },
                    "failure identity/tag",
                )?;
                need(
                    f.bytes <= p.max_dma_bytes
                        && f.progress.confirmed.max() <= f.max_progress
                        && (f.progress.blocks
                            || f.max_progress
                                <= f.bytes.saturating_mul(if f.operation == Opcode::ScFill {
                                    2
                                } else {
                                    1
                                }))
                        && f.progress.blocks
                            == matches!(f.operation, Opcode::DmaGather | Opcode::DmaScatter),
                    "failure progress units/bounds",
                )?;
                range(f.progress.confirmed)?;
                need(
                    input.program().bundles().get(&f.site).is_some_and(|b| {
                        b.instructions.iter().any(|i| {
                            i.opcode == f.operation
                                && i.resources().contains(
                                    &crate::v1::effects::ResourceEffect::Allocate(
                                        if f.dma {
                                            crate::v1::effects::TagBank::Dma
                                        } else {
                                            crate::v1::effects::TagBank::Async
                                        },
                                        f.tag,
                                    ),
                                )
                        })
                    }),
                    "failure decoded allocation origin",
                )?;
                need(
                    input.program().bundles().get(&f.wait_pc).is_some_and(|b| {
                        let i = &b.instructions[0];
                        b.instructions.len() == 1
                            && match i.opcode {
                                Opcode::Fence => true,
                                Opcode::DmaWait => f.dma && i.rd == f.tag,
                                Opcode::LdgWait => !f.dma && i.ra == f.tag,
                                _ => false,
                            }
                    }),
                    "failure wait origin",
                )?;
                need(
                    u.wait
                        .as_ref()
                        .is_some_and(|w| w.failure == Some(f.identity) && w.pc == f.wait_pc)
                        || u.wait.is_none() && u.resume_entry == EntryKind::AlternateQuiet,
                    "retained failure/wait relationship",
                )?;
                if allocations.contains(&f.identity) {
                    need(
                        s.request(*id, f.identity).is_some_and(|q| {
                            q.site == f.site && q.operation == f.operation && q.status.bits() == 4
                        }),
                        "failure identity aliases a different live allocation",
                    )?;
                    let table = if f.dma {
                        &u.bank.resources.dma[..]
                    } else {
                        &u.bank.resources.tags[..]
                    };
                    need(
                        table[f.tag as usize]
                            .as_ref()
                            .is_some_and(|q| q.identity == Some(f.identity)),
                        "failure tag aliases a different live allocation",
                    )?;
                } else if let Some((owner, d)) = discarded.get(&f.identity) {
                    need(
                        *owner == *id
                            && d.tag == f.tag
                            && d.dma == f.dma
                            && d.site == f.site
                            && d.operation == f.operation
                            && d.bytes == f.bytes
                            && d.max_progress == f.max_progress
                            && d.status.bits() == 4,
                        "retained failure/discard relationship",
                    )?;
                } else {
                    definition(f.identity, &mut defs)?;
                }
            } else {
                need(
                    u.wait.as_ref().is_none_or(|w| w.failure.is_none()),
                    "lost suspended failure evidence",
                )?;
            }
        }
    }
    for (id, q) in &s.mailboxes {
        need(q.len() <= p.mailbox_depth as usize, "mailbox capacity")?;
        for m in q {
            definition(m.identity, &mut defs)?;
            need(
                m.sender.is_none_or(|id| enabled.contains(&id))
                    && m.value.affine.is_none()
                    && !m.value.poison
                    && m.value.dependencies.is_empty(),
                "mailbox value/sender",
            )?;
            range(m.value.range)?;
        }
        let _ = id;
    }
    for (core, c) in s.cores.iter().enumerate() {
        budget.charge(1 + c.words.len() + c.pending_words.len())?;
        need(
            c.pending_words.len() <= 2
                && c.pending_words
                    .keys()
                    .all(|a| a.is_multiple_of(8) && *a as u128 + 8 <= p.local_bytes as u128),
            "pending word publication",
        )?;
        need(
            c.words.len() <= 4096
                && c.words
                    .keys()
                    .all(|a| a.is_multiple_of(8) && *a as u128 + 8 <= p.local_bytes as u128),
            "known local word shape",
        )?;
        need(
            c.partition_words.len() <= 32
                && c.partition_words
                    .iter()
                    .all(|a| a.is_multiple_of(8) && *a as u128 + 8 <= p.local_bytes as u128),
            "saved-counter precision cells",
        )?;
        let threads = s
            .contexts
            .keys()
            .filter(|id| id.core as usize == core)
            .count();
        need(
            c.owner.is_none_or(|t| {
                enabled.contains(&ContextId {
                    core: core as u8,
                    thread: t,
                })
            }) && c.cursor < 4
                && c.dma_available
                    .is_none_or(|n| n <= p.local_ports().dma_bytes)
                && !(c.dma_available.is_none()
                    && matches!(s.stage, Stage::External(_))
                    && s.can_admit_inbound(core))
                && (threads == 0 && c.dma_cursor == 0 || threads != 0 && c.dma_cursor < threads),
            "scheduler owner/cursor/service capacity",
        )?;
    }
    need(
        s.ownership.len() == input.deployment().ranges().len(),
        "ownership catalog shape",
    )?;
    let mut transferred = BTreeSet::new();
    for (o, r) in s.ownership.iter().zip(input.deployment().ranges()) {
        need(
            (o.core, o.base, o.bytes, o.kind) == (r.context.core, r.base, r.bytes, r.kind),
            "ownership object declaration",
        )?;
        match o.state {
            Ownership::Owned(id) => need(enabled.contains(&id), "ownership holder")?,
            Ownership::Unknown => {}
            Ownership::Transferring { from, to, request }
            | Ownership::Released { from, to, request }
            | Ownership::Acquired { from, to, request } => {
                need(
                    enabled.contains(&from)
                        && enabled.contains(&to)
                        && (allocations.contains(&request)
                            || s.ownership_receipts.contains(&request)
                            || matches!(o.state, Ownership::Acquired { .. })),
                    "pending ownership reference",
                )?;
                transferred.insert(request);
            }
        }
    }
    for (id, c) in &s.contexts {
        for b in std::iter::once(&c.bank).chain(c.suspended.iter().map(|u| &u.bank)) {
            for q in b.resources.tags.iter().chain(&b.resources.dma).flatten() {
                if let Some(release) = q.release {
                    need(
                        q.operation == crate::v1::Opcode::MboxSend
                            && s.ownership.iter().any(|o| {
                                o.state.transfer().is_some_and(|(from, to, r)| {
                                    r == release
                                        && from == *id
                                        && q.operands[0].range.singleton()
                                            == Some((to.core as u64) * 4 + to.thread as u64)
                                        && q.operands[1].range.singleton()
                                            == Some(super::super::ownership::pointer(o, to))
                                })
                            }),
                        "send release provenance",
                    )?;
                }
            }
        }
    }
    for (dst, queue) in &s.mailboxes {
        for m in queue {
            if let Some(release) = m.release {
                need(s.ownership.iter().any(|o| matches!(o.state,Ownership::Released {from,to,request} if request==release && Some(from)==m.sender && to==*dst && m.value.range.singleton()==Some(super::super::ownership::pointer(o,to)))), "message release provenance")?;
            }
        }
    }
    need(
        s.ownership_receipts.is_subset(&transferred),
        "orphaned ownership receipt",
    )?;
    Ok(())
}
