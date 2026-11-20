//! Checker-owned inclusion. No inference joins, widening or normalization.
use super::super::{
    domain::WordRange,
    request::{Progress, RequestId},
    time::Countdown,
};
use super::*;
#[derive(Default)]
struct Symbols {
    bindings: BTreeMap<u32, Binding>,
    dependencies: BTreeMap<usize, usize>,
    use_nominal_points: bool,
}
#[derive(Clone, Copy)]
enum Binding {
    Nominal {
        symbol: u32,
        left: u64,
        right: u64,
        delta: i128,
    },
    Point {
        numerator: i128,
        denominator: u64,
    },
}
fn point(n: u64, b: Option<Affine>, s: &mut Symbols) -> bool {
    let Some(b) = b else {
        return true;
    };
    let Some(numerator) = (n as i128).checked_sub(b.offset) else {
        return false;
    };
    match s.bindings.get(&b.symbol) {
        Some(Binding::Point {
            numerator: old,
            denominator,
        }) => numerator
            .checked_mul(*denominator as i128)
            .zip(old.checked_mul(b.scale as i128))
            .is_some_and(|(a, b)| a == b),
        Some(_) => false,
        None => {
            s.bindings.insert(
                b.symbol,
                Binding::Point {
                    numerator,
                    denominator: b.scale,
                },
            );
            true
        }
    }
}
#[derive(Default)]
struct Ids {
    forward: BTreeMap<RequestId, RequestId>,
    reverse: BTreeMap<RequestId, RequestId>,
}
impl Ids {
    fn pair(&mut self, a: RequestId, b: RequestId) -> bool {
        if self.forward.get(&a).is_some_and(|v| *v != b)
            || self.reverse.get(&b).is_some_and(|v| *v != a)
        {
            return false;
        }
        self.forward.insert(a, b);
        self.reverse.insert(b, a);
        true
    }
}
pub(super) fn range(a: WordRange, b: WordRange) -> bool {
    a.min() >= b.min()
        && a.max() <= b.max()
        && (a.min() - b.min()).is_multiple_of(b.stride())
        && (a.min() == a.max() || a.stride().is_multiple_of(b.stride()))
}
fn time(a: Countdown, b: Countdown) -> bool {
    a.lo >= b.lo && a.hi <= b.hi && a.residues & !b.residues == 0
}
fn affine(a: Option<Affine>, b: Option<Affine>, symbols: &mut Symbols) -> bool {
    let Some(b) = b else {
        return true;
    };
    let Some(a) = a else {
        return false;
    };
    let Some(delta) = a.offset.checked_sub(b.offset) else {
        return false;
    };
    match symbols.bindings.get(&b.symbol) {
        Some(Binding::Nominal {
            symbol,
            left,
            right,
            delta: old,
        }) => {
            *symbol == a.symbol
                && (a.scale as u128) * (*right as u128) == (*left as u128) * (b.scale as u128)
                && delta
                    .checked_mul(*right as i128)
                    .zip(old.checked_mul(b.scale as i128))
                    .is_some_and(|(a, b)| a == b)
        }
        Some(_) => false,
        None => {
            symbols.bindings.insert(
                b.symbol,
                Binding::Nominal {
                    symbol: a.symbol,
                    left: a.scale,
                    right: b.scale,
                    delta,
                },
            );
            true
        }
    }
}
fn value(a: &Value, b: &Value, s: &mut Symbols) -> bool {
    range(a.range, b.range)
        && (!a.poison || b.poison)
        && a.dependencies.iter().all(|id| {
            s.dependencies
                .get(id)
                .is_some_and(|other| b.dependencies.contains(other))
        })
        && numeric_relation(a.range, a.affine, b.affine, s)
}
fn footprint(a: &Footprint, b: &Footprint, s: &mut Symbols) -> bool {
    a.space == b.space
        && a.bytes == b.bytes
        && a.write == b.write
        && range(a.starts, b.starts)
        && numeric_relation(a.starts, a.affine, b.affine, s)
}
fn numeric_relation(
    source: WordRange,
    a: Option<Affine>,
    b: Option<Affine>,
    symbols: &mut Symbols,
) -> bool {
    if symbols.use_nominal_points && a.is_some() && affine(a, b, symbols) {
        // A refined singleton can still share its checked base with other
        // ranges. Runtime captures instead establish concrete point equality.
        return true;
    }
    if let Some(n) = source.singleton() {
        point(n, b, symbols)
    } else {
        affine(a, b, symbols)
    }
}
fn progress(a: &Progress, b: &Progress) -> bool {
    a.blocks == b.blocks && (!a.irreversible || b.irreversible) && range(a.confirmed, b.confirmed)
}
fn bank(
    a: &BankFacts,
    b: &BankFacts,
    ids: &mut Ids,
    path: &mut &'static str,
    runtime: bool,
) -> bool {
    *path = "privilege and RRB";
    let mut symbols = Symbols {
        use_nominal_points: !runtime,
        ..Symbols::default()
    };
    let ar = &a.registers;
    let br = &b.registers;
    let ax = &a.resources;
    let bx = &b.resources;
    let mut origins_a: Vec<_> = ax.speculation.iter().collect();
    origins_a.sort_by_key(|(_, s)| s.order);
    let mut origins_b: Vec<_> = bx.speculation.iter().collect();
    origins_b.sort_by_key(|(_, s)| s.order);
    *path = "speculation generation definitions";
    if origins_a.len() != origins_b.len() {
        return false;
    }
    for ((a_id, a), (b_id, b)) in origins_a.iter().zip(&origins_b) {
        if (a.load, a.slot, a.destination, a.alias) != (b.load, b.slot, b.destination, b.alias) {
            return false;
        }
        symbols.dependencies.insert(**a_id, **b_id);
    }

    if a.supervisor != b.supervisor || a.handler != b.handler || ar.rrb != br.rrb {
        return false;
    }
    *path = "register ranges, affine aliases, poison and dependencies";
    if !ar
        .scalar
        .iter()
        .chain(&ar.vector)
        .chain(&ar.branch)
        .chain([&ar.lc, &ar.ec])
        .zip(
            br.scalar
                .iter()
                .chain(&br.vector)
                .chain(&br.branch)
                .chain([&br.lc, &br.ec]),
        )
        .all(|(a, b)| value(a, b, &mut symbols))
    {
        return false;
    }
    *path = "predicate truth and provenance";
    if !ar.predicates.iter().zip(&br.predicates).all(|(a, b)| {
        a.truth & !b.truth == 0
            && (b.condition.is_none() || a.condition == b.condition)
            && (0..2).all(|n| {
                (runtime && a.truth & (1 << n) == 0)
                    || b.requirements[n]
                        .iter()
                        .all(|c| a.requirements[n].contains(c))
            })
            && a.dependencies.iter().all(|id| {
                symbols
                    .dependencies
                    .get(id)
                    .is_some_and(|other| b.dependencies.contains(other))
            })
    }) {
        return false;
    }
    *path = "predicate relationships, pending destinations and writeback reservations";
    if !br.exclusive.is_subset(&ar.exclusive)
        || !br.exhaustive.is_subset(&ar.exhaustive)
        || !ar
            .ready
            .iter()
            .all(|(r, n)| br.ready.get(r).is_some_and(|m| n <= m))
        || !ar
            .ports
            .iter()
            .flatten()
            .zip(br.ports.iter().flatten())
            .all(|(a, b)| a <= b)
    {
        return false;
    }
    *path = "preparation targets and minimum ages";
    for (a, b) in ar.preparations.iter().zip(&br.preparations) {
        match (a, b) {
            (_, None) => {}
            (Some(a), Some(b)) if a.age >= b.age && a.targets.is_subset(&b.targets) => {}
            _ => return false,
        }
    }
    *path = "request identity, status, progress, operands or lease";
    let ars: Vec<_> = ax.tags.iter().chain(&ax.dma).collect();
    let brs: Vec<_> = bx.tags.iter().chain(&bx.dma).collect();
    for (a, b) in ars.iter().zip(&brs) {
        match (a, b) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                if (a.site, a.operation, a.bytes, a.action.clone())
                    != (b.site, b.operation, b.bytes, b.action.clone())
                    || !match (a.release, b.release) {
                        (None, None) => true,
                        (Some(a), Some(b)) => ids.pair(a, b),
                        _ => false,
                    }
                    || !range(a.extent, b.extent)
                    || !range(a.work, b.work)
                    || (!a.eligible && b.eligible)
                    || a.status.bits() & !b.status.bits() != 0
                    || !progress(&a.progress, &b.progress)
                    || !matches!((a.identity,b.identity),(Some(x),Some(y)) if ids.pair(x,y))
                    || a.operands.len() != b.operands.len()
                    || !a
                        .operands
                        .iter()
                        .zip(&b.operands)
                        .all(|(a, b)| value(a, b, &mut symbols))
                    || a.leases.len() != b.leases.len()
                    || !a
                        .leases
                        .iter()
                        .zip(&b.leases)
                        .all(|(a, b)| footprint(a, b, &mut symbols))
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    // Allocation order is ordinal; a monotone relabeling is harmless.
    for (i, a) in ars.iter().enumerate() {
        for (j, c) in ars.iter().enumerate() {
            if let (Some(a), Some(c), Some(b), Some(d)) = (a, c, brs[i], brs[j])
                && a.order.cmp(&c.order) != b.order.cmp(&d.order)
            {
                return false;
            }
        }
    }
    *path = "store epochs and pending commit publication";
    if ax.stores.len() != bx.stores.len()
        || ax.commit.len() != bx.commit.len()
        || ax.commit_remaining != bx.commit_remaining
        || !ax
            .stores
            .iter()
            .chain(&ax.commit)
            .zip(bx.stores.iter().chain(&bx.commit))
            .all(|(a, b)| footprint(a, b, &mut symbols))
    {
        return false;
    }
    if ax.store_values.len() != bx.store_values.len()
        || ax.commit_values.len() != bx.commit_values.len()
        || !ax
            .store_values
            .iter()
            .chain(&ax.commit_values)
            .zip(bx.store_values.iter().chain(&bx.commit_values))
            .all(|(a, b)| value(a, b, &mut symbols))
    {
        return false;
    }
    *path = "cache configuration, residency, pins, dirty lines or busy sets";
    match (&ax.cache, &bx.cache) {
        (None, None) => {}
        (Some(a), Some(b))
            if (a.base, a.line, a.sets, a.ways) == (b.base, b.line, b.sets, b.ways)
                && b.resident.is_subset(&a.resident)
                && if runtime {
                    b.absent.is_disjoint(&a.resident)
                } else {
                    b.absent.is_subset(&a.absent)
                }
                && b.fresh.is_subset(&a.fresh)
                && a.remote.iter().all(|(l, f)| {
                    b.remote
                        .get(l)
                        .is_some_and(|g| footprint(f, g, &mut symbols))
                })
                && a.occupied
                    .iter()
                    .all(|(set, n)| *n <= b.occupied.get(set).copied().unwrap_or(0))
                && a.pinned.is_subset(&b.pinned)
                && a.dirty.is_subset(&b.dirty)
                && a.busy
                    .iter()
                    .all(|(k, n)| b.busy.get(k).is_some_and(|m| n <= m)) => {}
        _ => return false,
    }
    // ACT entries are guaranteed validation facts, unlike possible outstanding
    // requests. A target may forget validation, never invent it.
    *path = "ACT validation identities and replacement order";
    if !ax.act_possible.is_subset(&bx.act_possible) {
        return false;
    }
    if !bx.act.is_empty() {
        if ax.act.len() != bx.act.len() {
            return false;
        }
        for (a, b) in ax.act.iter().zip(&bx.act) {
            if match (a.origin, b.origin) {
                (None, None) => false,
                (Some(a), Some(b)) => symbols.dependencies.get(&a) != Some(&b),
                _ => true,
            } || a.destination != b.destination
                || (!a.valid && b.valid)
                || !footprint(&a.footprint, &b.footprint, &mut symbols)
            {
                return false;
            }
        }
    }
    *path = "speculation dependencies and established checks";
    for (key, a) in &ax.speculation {
        let b = &bx.speculation[&symbols.dependencies[key]];
        if a.load != b.load
            || a.destination != b.destination
            || (!a.checked && b.checked)
            || (!a.bounded && b.bounded)
            || (!a.recovered && b.recovered)
            || !b.bounds.is_subset(&a.bounds)
            || !b.checks.is_subset(&a.checks)
            || !footprint(&a.footprint, &b.footprint, &mut symbols)
        {
            return false;
        }
    }
    true
}
fn execution(a: &Execution, b: &Execution) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
        && match (a.timer(), b.timer()) {
            (None, None) => true,
            (Some(a), Some(b)) => time(a, b),
            _ => false,
        }
}
fn wait(a: &Option<WaitFacts>, b: &Option<WaitFacts>, ids: &mut Ids) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            if !match (a.failure, b.failure) {
                (None, None) => true,
                (Some(a), Some(b)) => ids.pair(a, b),
                _ => false,
            } {
                return false;
            }
            if (
                a.pc,
                a.continuation,
                a.kind,
                a.destination,
                a.original_budget,
                a.outcome,
            ) != (
                b.pc,
                b.continuation,
                b.kind,
                b.destination,
                b.original_budget,
                b.outcome,
            ) || !ids.pair(a.identity, b.identity)
                || !time(a.minimum, b.minimum)
                || !time(a.publication, b.publication)
            {
                return false;
            }
            if !match (a.deadline, b.deadline) {
                (None, None) => true,
                (Some(a), Some(b)) => time(a, b),
                _ => false,
            } {
                return false;
            }
            if !match (a.request, b.request) {
                (None, None) => true,
                (Some(a), Some(b)) => ids.pair(a, b),
                _ => false,
            } {
                return false;
            }
            if a.fence.len() != b.fence.len()
                || !a.fence.iter().all(|a| {
                    ids.forward
                        .get(a)
                        .is_some_and(|mapped| b.fence.contains(mapped))
                })
            {
                return false;
            }
            match (&a.message, &b.message) {
                (None, None) => true,
                (Some(a), Some(b)) => message(a, b, ids),
                _ => false,
            }
        }
        _ => false,
    }
}
fn message(a: &Message, b: &Message, ids: &mut Ids) -> bool {
    ids.pair(a.identity, b.identity)
        && match (a.release, b.release) {
            (None, None) => true,
            (Some(a), Some(b)) => ids.pair(a, b),
            _ => false,
        }
        && a.sender == b.sender
        && value(&a.value, &b.value, &mut Symbols::default())
}
/// Both inputs have already passed structural validation. No canonicalization.
pub(super) fn included(a: &AnalysisState, b: &AnalysisState, budget: &mut Budget) -> Result<()> {
    compare(a, b, budget, false)
}

pub(super) fn concrete_included(
    a: &AnalysisState,
    b: &AnalysisState,
    budget: &mut Budget,
) -> Result<()> {
    compare(a, b, budget, true)
}

fn compare(a: &AnalysisState, b: &AnalysisState, budget: &mut Budget, runtime: bool) -> Result<()> {
    budget.charge(1 + (a.estimated_bytes() / 4096))?;
    let mut ids = Ids::default();
    let fail = |component: &str| {
        error(
            "invariant preservation",
            &format!("checker-owned inclusion failed for {component}"),
            "retain every possible value, effect, resource and original wait/delay obligation",
        )
    };
    if a.identity != b.identity
        || a.stage != b.stage
        || a.phase != b.phase
        || a.contexts.keys().ne(b.contexts.keys())
        || a.cores.len() != b.cores.len()
        || a.ownership.len() != b.ownership.len()
        || a.mailboxes.keys().ne(b.mailboxes.keys())
        || !a.policies.is_subset(&b.policies)
        || a.control_applied != b.control_applied
    {
        return Err(fail(&format!(
            "joint shape/binding: identity={} stage={} phase={} contexts={} cores={} ownership={} queues={} policies={} controls={}",
            a.identity == b.identity,
            a.stage == b.stage,
            a.phase == b.phase,
            a.contexts.keys().eq(b.contexts.keys()),
            a.cores.len() == b.cores.len(),
            a.ownership.len() == b.ownership.len(),
            a.mailboxes.keys().eq(b.mailboxes.keys()),
            a.policies.is_subset(&b.policies),
            a.control_applied == b.control_applied
        )));
    }
    // First map every allocation, then references (which may be in another context).
    let mut component = "register/resource bank";
    for (id, ac) in &a.contexts {
        let bc = &b.contexts[id];
        if !bank(&ac.bank, &bc.bank, &mut ids, &mut component, runtime) {
            return Err(fail(component).at(*id, ac.pc, None));
        }
        match (&ac.suspended, &bc.suspended) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                if a.discarded.len() != b.discarded.len() {
                    return Err(fail("discarded request history"));
                }
                for (a, b) in a.discarded.iter().zip(&b.discarded) {
                    if (
                        a.dma,
                        a.tag,
                        a.site,
                        a.discard_pc,
                        a.operation,
                        a.bytes,
                        a.max_progress,
                    ) != (
                        b.dma,
                        b.tag,
                        b.site,
                        b.discard_pc,
                        b.operation,
                        b.bytes,
                        b.max_progress,
                    ) || !ids.pair(a.identity, b.identity)
                        || a.status.bits() & !b.status.bits() != 0
                        || !progress(&a.progress, &b.progress)
                    {
                        return Err(fail("discarded request status, identity or effects"));
                    }
                }
                match (&a.failure, &b.failure) {
                    (None, None) => {}
                    (Some(a), Some(b))
                        if (
                            a.dma,
                            a.tag,
                            a.site,
                            a.wait_pc,
                            a.operation,
                            a.bytes,
                            a.max_progress,
                        ) == (
                            b.dma,
                            b.tag,
                            b.site,
                            b.wait_pc,
                            b.operation,
                            b.bytes,
                            b.max_progress,
                        ) && ids.pair(a.identity, b.identity)
                            && progress(&a.progress, &b.progress) => {}
                    _ => return Err(fail("retained external failure identity/progress")),
                }
                if a.pc != b.pc
                    || a.origin_pc != b.origin_pc
                    || a.handler_entry != b.handler_entry
                    || a.cause != b.cause
                    || a.retryable != b.retryable
                    || a.resume_entry != b.resume_entry
                    || a.drain > b.drain
                    || !bank(&a.bank, &b.bank, &mut ids, &mut component, runtime)
                    || !execution(&a.execution, &b.execution)
                {
                    return Err(fail(component).at(*id, ac.pc, None));
                }
            }
            _ => return Err(fail("suspension presence")),
        }
    }
    for (id, ac) in &a.contexts {
        let bc = &b.contexts[id];
        let mut special = ac.special.clone();
        if runtime && bc.special.irq_must & !special.irq_must == 0 {
            // Checked interrupt transitions explore every external source at
            // eligibility. The concrete latch also retains masked levels and
            // may reassert during a handler. No mandatory IRQ may disappear.
            special.irq_may = bc.special.irq_may;
            special.irq_must = bc.special.irq_must;
        }
        if ac.pc != bc.pc
            || ac.entry != bc.entry
            || special != bc.special
            || !execution(&ac.execution, &bc.execution)
            || !wait(&ac.wait, &bc.wait, &mut ids)
        {
            return Err(
                fail("active entry, special registers, execution or wait").at(*id, ac.pc, None)
            );
        }
        if let (Some(a), Some(b)) = (&ac.suspended, &bc.suspended)
            && !wait(&a.wait, &b.wait, &mut ids)
        {
            return Err(fail("suspended wait identity or publication"));
        }
    }
    for (id, q) in &a.mailboxes {
        let r = &b.mailboxes[id];
        if q.len() != r.len() || !q.iter().zip(r).all(|(a, b)| message(a, b, &mut ids)) {
            return Err(fail("mailbox value or generation"));
        }
    }
    for (a, b) in a.cores.iter().zip(&b.cores) {
        // Counter spill keys guide abstract partitioning. Runtime checks the
        // concrete contents and publication below, regardless of these keys.
        if !runtime && a.partition_words != b.partition_words {
            return Err(fail("saved-counter precision partition"));
        }
        if !b.words.iter().all(|(k, v)| a.words.get(k) == Some(v))
            || !b
                .pending_words
                .iter()
                .all(|(k, v)| a.pending_words.get(k) == Some(v))
        {
            return Err(fail("known local words"));
        }
        if (a.owner, a.cursor, a.dma_cursor, a.commit_used)
            != (b.owner, b.cursor, b.dma_cursor, b.commit_used)
            || b.dma_available.is_some() && a.dma_available != b.dma_available
            || !a
                .ports
                .iter()
                .flatten()
                .zip(b.ports.iter().flatten())
                .all(|(a, b)| a <= b)
        {
            return Err(fail("shared scheduler calendars"));
        }
    }
    for (a, b) in a.ownership.iter().zip(&b.ownership) {
        if (a.core, a.base, a.bytes, a.kind) != (b.core, b.base, b.bytes, b.kind) {
            return Err(fail("ownership provenance or receipts"));
        }
        match (&a.state, &b.state) {
            (Ownership::Owned(a), Ownership::Owned(b)) if a == b => {}
            (Ownership::Unknown, Ownership::Unknown) => {}
            (
                Ownership::Transferring {
                    from: a,
                    to: c,
                    request: r,
                },
                Ownership::Transferring {
                    from: b,
                    to: d,
                    request: s,
                },
            ) if a == b && c == d && ids.pair(*r, *s) => {}
            (
                Ownership::Released {
                    from: a,
                    to: c,
                    request: r,
                },
                Ownership::Released {
                    from: b,
                    to: d,
                    request: s,
                },
            )
            | (
                Ownership::Acquired {
                    from: a,
                    to: c,
                    request: r,
                },
                Ownership::Acquired {
                    from: b,
                    to: d,
                    request: s,
                },
            ) if a == b && c == d && ids.pair(*r, *s) => {}
            _ => return Err(fail("ownership provenance or receipts")),
        }
    }
    // A consumed transfer receipt may outlive its allocation. Ownership above
    // establishes its correspondence without guessing labels from their numbers.
    if a.ownership_receipts.len() != b.ownership_receipts.len()
        || !a.ownership_receipts.iter().all(|r| {
            ids.forward
                .get(r)
                .is_some_and(|s| b.ownership_receipts.contains(s))
        })
    {
        return Err(fail("ownership provenance or receipts"));
    }
    Ok(())
}
