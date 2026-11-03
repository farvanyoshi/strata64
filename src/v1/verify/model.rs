use super::{VerificationError as Error, VerificationResult as Result, domain::WordRange};
use crate::v1::{
    Bank, Opcode, Register,
    deployment::{ContextId, Deployment, RangeKind},
};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Affine {
    pub symbol: u32,
    pub offset: i128,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Value {
    pub range: WordRange,
    pub poison: bool,
    pub dependencies: BTreeSet<usize>,
    pub affine: Option<Affine>,
}
impl Value {
    pub fn constant(n: u64) -> Self {
        Self {
            range: WordRange::constant(n),
            poison: false,
            dependencies: BTreeSet::new(),
            affine: None,
        }
    }
    pub fn unknown() -> Self {
        Self {
            range: WordRange::TOP,
            ..Self::constant(0)
        }
    }
    pub fn join(&self, b: &Self, widen: bool) -> Self {
        Self {
            range: if widen {
                self.range.widen(b.range)
            } else {
                self.range.join(b.range)
            },
            poison: self.poison || b.poison,
            dependencies: self.dependencies.union(&b.dependencies).copied().collect(),
            affine: if self.affine == b.affine {
                self.affine
            } else {
                None
            },
        }
    }
    pub fn entails(&self, b: &Self) -> bool {
        self.range.entails(b.range)
            && (!self.poison || b.poison)
            && self.dependencies.is_subset(&b.dependencies)
            && (b.affine.is_none() || self.affine == b.affine)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Space {
    Local(u8),
    Dram,
    Shared,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Footprint {
    pub space: Space,
    pub starts: WordRange,
    pub bytes: u64,
    pub write: bool,
    pub affine: Option<Affine>,
}
impl Footprint {
    pub fn empty(&self) -> bool {
        self.bytes == 0
    }
    pub fn disjoint(&self, b: &Self) -> bool {
        if self.empty() || b.empty() || self.space != b.space {
            return true;
        }
        if u128::from(self.starts.max()) + u128::from(self.bytes) <= u128::from(b.starts.min())
            || u128::from(b.starts.max()) + u128::from(b.bytes) <= u128::from(self.starts.min())
        {
            return true;
        }
        if let (Some(a), Some(c)) = (self.affine, b.affine)
            && a.symbol == c.symbol
        {
            return a.offset + self.bytes as i128 <= c.offset
                || c.offset + b.bytes as i128 <= a.offset;
        }
        // Modular disjointness is useful for strided interleaved objects.
        let a = if self.starts.singleton().is_some() {
            0
        } else {
            self.starts.stride()
        };
        let c = if b.starts.singleton().is_some() {
            0
        } else {
            b.starts.stride()
        };
        let g = super::domain::gcd(a, c);
        if g > 0 && self.bytes <= g && b.bytes <= g {
            let delta =
                (b.starts.min() as i128 - self.starts.min() as i128).rem_euclid(g as i128) as u64;
            return delta >= self.bytes && g - delta >= b.bytes;
        }
        false
    }
    pub fn conflicts(&self, b: &Self) -> bool {
        (self.write || b.write) && !self.disjoint(b)
    }
    pub fn join(&self, b: &Self, widen: bool) -> Result<Self> {
        if self.space != b.space || self.write != b.write || self.bytes != b.bytes {
            return Err(error(
                "lease join",
                "incompatible captured request geometry",
                "separate the lifetimes or consume requests before the join",
            ));
        }
        Ok(Self {
            starts: if widen {
                self.starts.widen(b.starts)
            } else {
                self.starts.join(b.starts)
            },
            affine: if self.affine == b.affine {
                self.affine
            } else {
                None
            },
            ..self.clone()
        })
    }
    pub fn entails(&self, b: &Self) -> bool {
        self.space == b.space
            && self.bytes == b.bytes
            && self.write == b.write
            && self.starts.entails(b.starts)
            && (b.affine.is_none() || self.affine == b.affine)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TagAction {
    Ordinary,
    Fill {
        line: Option<u64>,
        sets: BTreeSet<u16>,
    },
    Flush,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub leases: Vec<Footprint>,
    pub bytes: u64,
    pub status: super::request::RequestStatus,
    pub eligible: bool,
    pub operands: Vec<Value>,
    pub identity: Option<super::request::RequestId>,
    pub site: usize,
    pub operation: Opcode,
    pub progress: super::request::Progress,
    pub action: TagAction,
    pub order: u16,
}
impl Request {
    pub fn progress_bound(&self) -> u64 {
        if self.progress.blocks {
            self.operands.get(1).map_or(0, |v| v.range.max())
        } else {
            self.bytes
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Preparation {
    pub targets: BTreeSet<usize>,
    pub age: u8,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Predicate {
    pub truth: u8, // bit0: false possible, bit1: true possible
    pub condition: Option<Condition>,
    pub dependencies: BTreeSet<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Condition {
    pub opcode: Opcode,
    pub left: u8,
    pub right: u8,
    pub positive: bool,
    pub pc: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cache {
    pub base: u64,
    pub line: u64,
    pub sets: u16,
    pub ways: u8,
    pub resident: BTreeSet<u64>,
    pub pinned: BTreeSet<u64>,
    pub dirty: BTreeSet<u16>,
    pub busy: BTreeMap<u16, u8>, // 255: held by an unconsumed fill/flush
}
impl Cache {
    pub fn set(&self, line: u64) -> u16 {
        (line % self.sets as u64) as u16
    }
    pub fn end(&self) -> u64 {
        self.base + self.line * self.sets as u64 * self.ways as u64
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Act {
    pub destination: u8,
    pub footprint: Footprint,
    pub valid: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Speculation {
    pub load: usize,
    pub destination: u8,
    pub footprint: Footprint,
    pub checked: bool,
    pub bounded: bool,
    pub recovered: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RegisterFacts {
    pub scalar: [Value; 64],
    pub vector: [Value; 32],
    pub branch: [Value; 8],
    pub predicates: [Predicate; 16],
    pub exclusive: BTreeSet<(u8, u8)>,
    pub exhaustive: BTreeSet<(u8, u8)>,
    pub lc: Value,
    pub ec: Value,
    pub rrb: u8,
    pub ready: BTreeMap<Register, u8>,
    pub ports: [[u8; 17]; 7],
    pub preparations: [Option<Preparation>; 8],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResourceFacts {
    pub tags: [Option<Request>; 16],
    pub dma: [Option<Request>; 8],
    pub stores: Vec<Footprint>,
    pub commit: Vec<Footprint>,
    pub commit_remaining: u8,
    pub cache: Option<Cache>,
    pub act: Vec<Act>,
    pub speculation: BTreeMap<usize, Speculation>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BankFacts {
    pub registers: RegisterFacts,
    pub resources: ResourceFacts,
    pub supervisor: bool,
    pub handler: bool,
}

pub(crate) fn error(obligation: &str, detail: &str, remedy: &str) -> Error {
    Error::global(obligation, detail, remedy)
}
pub(crate) fn pair(a: u8, b: u8) -> (u8, u8) {
    if a < b { (a, b) } else { (b, a) }
}
pub(crate) fn port(bank: Bank) -> Option<usize> {
    match bank {
        Bank::Scalar => Some(0),
        Bank::Vector => Some(1),
        Bank::Predicate => Some(2),
        Bank::Branch => Some(3),
        Bank::Lc => Some(4),
        Bank::Ec => Some(5),
        Bank::Rrb => Some(6),
        Bank::Special => None,
    }
}
impl BankFacts {
    pub fn check_size(&self) -> Result<()> {
        let values = self
            .registers
            .scalar
            .iter()
            .chain(&self.registers.vector)
            .chain(&self.registers.branch)
            .chain([&self.registers.lc, &self.registers.ec]);
        let mut atoms = 0usize;
        for v in values {
            if v.dependencies.len() > 64 {
                return Err(error(
                    "analysis growth",
                    "a value has more than 64 speculative origins",
                    "retire dependency chains before merging more speculative regions",
                ));
            }
            atoms += v.dependencies.len();
        }
        atoms += self
            .registers
            .predicates
            .iter()
            .map(|p| p.dependencies.len())
            .sum::<usize>();
        if atoms > 4096 || self.resources.speculation.len() > 64 {
            return Err(error(
                "analysis growth",
                "speculative fact payload exceeds the deterministic memory bound",
                "close/recover and retire speculative regions",
            ));
        }
        Ok(())
    }
    pub fn reset(supervisor: bool) -> Self {
        Self {
            registers: RegisterFacts {
                scalar: std::array::from_fn(|_| Value::constant(0)),
                vector: std::array::from_fn(|_| Value::constant(0)),
                branch: std::array::from_fn(|_| Value::constant(0)),
                predicates: std::array::from_fn(|p| Predicate {
                    truth: if p == 0 { 2 } else { 1 },
                    condition: None,
                    dependencies: BTreeSet::new(),
                }),
                exclusive: BTreeSet::new(),
                exhaustive: BTreeSet::new(),
                lc: Value::constant(0),
                ec: Value::constant(0),
                rrb: 0,
                ready: BTreeMap::new(),
                ports: [[0; 17]; 7],
                preparations: std::array::from_fn(|_| None),
            },
            resources: ResourceFacts {
                tags: std::array::from_fn(|_| None),
                dma: std::array::from_fn(|_| None),
                stores: vec![],
                commit: vec![],
                commit_remaining: 0,
                cache: None,
                act: vec![],
                speculation: BTreeMap::new(),
            },
            supervisor,
            handler: false,
        }
    }
    pub fn physical(&self, bank: Bank, index: u8) -> Register {
        Register::new(bank, index).physical(self.registers.rrb)
    }
    pub fn r(&self, index: u8) -> &Value {
        &self.registers.scalar[self.physical(Bank::Scalar, index).index as usize]
    }
    pub fn p(&self, index: u8) -> u8 {
        self.physical(Bank::Predicate, index).index
    }
    pub fn quiet(&self) -> bool {
        self.registers.ready.is_empty()
            && self.resources.stores.is_empty()
            && self.resources.commit_remaining == 0
            && self
                .resources
                .tags
                .iter()
                .chain(&self.resources.dma)
                .all(Option::is_none)
    }
    pub fn fresh(&self) -> Value {
        let symbol = self.all_affines().map(|a| a.symbol).max().unwrap_or(0) + 1;
        Value {
            affine: Some(Affine { symbol, offset: 0 }),
            ..Value::unknown()
        }
    }
    fn all_affines(&self) -> impl Iterator<Item = Affine> + '_ {
        self.registers
            .scalar
            .iter()
            .chain(&self.registers.vector)
            .chain(&self.registers.branch)
            .chain([&self.registers.lc, &self.registers.ec])
            .filter_map(|v| v.affine)
            .chain(
                self.resources
                    .tags
                    .iter()
                    .chain(&self.resources.dma)
                    .flatten()
                    .flat_map(|r| r.leases.iter().filter_map(|f| f.affine)),
            )
            .chain(
                self.resources
                    .stores
                    .iter()
                    .chain(&self.resources.commit)
                    .filter_map(|f| f.affine),
            )
            .chain(
                self.resources
                    .tags
                    .iter()
                    .chain(&self.resources.dma)
                    .flatten()
                    .flat_map(|r| r.operands.iter().filter_map(|v| v.affine)),
            )
            .chain(self.resources.act.iter().filter_map(|a| a.footprint.affine))
            .chain(
                self.resources
                    .speculation
                    .values()
                    .filter_map(|s| s.footprint.affine),
            )
    }
    pub fn normalize(&mut self) {
        let mut order: Vec<_> = self
            .resources
            .tags
            .iter()
            .chain(&self.resources.dma)
            .flatten()
            .map(|r| r.order)
            .collect();
        order.sort();
        order.dedup();
        for r in self
            .resources
            .tags
            .iter_mut()
            .chain(&mut self.resources.dma)
            .flatten()
        {
            r.order = (order.binary_search(&r.order).unwrap() + 1) as u16;
        }

        let mut ids = BTreeMap::new();
        for a in self.all_affines() {
            let n = ids.len() as u32 + 1;
            ids.entry(a.symbol).or_insert(n);
        }
        let fix = |a: &mut Option<Affine>| {
            if let Some(a) = a {
                a.symbol = ids[&a.symbol]
            }
        };
        for v in self
            .registers
            .scalar
            .iter_mut()
            .chain(&mut self.registers.vector)
            .chain(&mut self.registers.branch)
            .chain([&mut self.registers.lc, &mut self.registers.ec])
        {
            fix(&mut v.affine);
        }
        for f in self
            .resources
            .tags
            .iter_mut()
            .chain(&mut self.resources.dma)
            .flatten()
            .flat_map(|r| r.leases.iter_mut())
            .chain(self.resources.stores.iter_mut())
            .chain(self.resources.commit.iter_mut())
        {
            fix(&mut f.affine);
        }
        for r in self
            .resources
            .tags
            .iter_mut()
            .chain(&mut self.resources.dma)
            .flatten()
        {
            for v in &mut r.operands {
                fix(&mut v.affine);
            }
        }
        for a in &mut self.resources.act {
            fix(&mut a.footprint.affine);
        }
        for a in self.resources.speculation.values_mut() {
            fix(&mut a.footprint.affine);
        }
    }
    pub fn forget_predicate(&mut self, p: u8) {
        self.registers.exclusive.retain(|(a, b)| *a != p && *b != p);
        self.registers
            .exhaustive
            .retain(|(a, b)| *a != p && *b != p);
        self.registers.predicates[p as usize] = Predicate {
            truth: 3,
            condition: None,
            dependencies: BTreeSet::new(),
        };
    }
    pub fn forget_scalar(&mut self, r: u8) {
        for p in &mut self.registers.predicates {
            if p.condition.is_some_and(|c| c.left == r || c.right == r) {
                p.condition = None;
            }
        }
        self.resources.act.retain(|a| a.destination != r);
    }
    pub fn age(&mut self, n: u64) {
        let small = n.min(17) as usize;
        if n > 0 {
            for r in self
                .resources
                .tags
                .iter_mut()
                .chain(&mut self.resources.dma)
                .flatten()
            {
                r.eligible = true;
            }
        }

        for x in self.registers.ready.values_mut() {
            *x = x.saturating_sub(small as u8)
        }
        self.registers.ready.retain(|_, v| *v != 0);
        for calendar in &mut self.registers.ports {
            let old = *calendar;
            for (i, v) in calendar.iter_mut().enumerate() {
                *v = old.get(i + small).copied().unwrap_or(0)
            }
        }
        for prep in self.registers.preparations.iter_mut().flatten() {
            prep.age = prep.age.saturating_add(n.min(4) as u8).min(4)
        }
        if let Some(c) = &mut self.resources.cache {
            for n in c.busy.values_mut() {
                if *n != 255 {
                    *n = n.saturating_sub(small as u8)
                }
            }
            c.busy.retain(|_, n| *n != 0);
        }
        if self.resources.commit_remaining != 0 {
            self.resources.commit_remaining =
                self.resources.commit_remaining.saturating_sub(small as u8);
            if self.resources.commit_remaining == 0 {
                let writes = std::mem::take(&mut self.resources.commit);
                for w in writes {
                    self.invalidate(&w)
                }
            }
        }
    }
    pub fn invalidate(&mut self, f: &Footprint) {
        for a in &mut self.resources.act {
            if !a.footprint.disjoint(f) {
                a.valid = false
            }
        }
    }
    pub fn join(&mut self, b: &Self, widen: bool) -> Result<bool> {
        let old = self.clone();
        if self.registers.rrb != b.registers.rrb
            || self.supervisor != b.supervisor
            || self.handler != b.handler
        {
            return Err(error(
                "entry join",
                "incompatible mapping or privilege",
                "use separate verified entries",
            ));
        }
        for (a, b) in self
            .registers
            .scalar
            .iter_mut()
            .chain(&mut self.registers.vector)
            .chain(&mut self.registers.branch)
            .chain([&mut self.registers.lc, &mut self.registers.ec])
            .zip(
                b.registers
                    .scalar
                    .iter()
                    .chain(&b.registers.vector)
                    .chain(&b.registers.branch)
                    .chain([&b.registers.lc, &b.registers.ec]),
            )
        {
            *a = a.join(b, widen);
        }
        for (a, b) in self
            .registers
            .predicates
            .iter_mut()
            .zip(&b.registers.predicates)
        {
            a.truth |= b.truth;
            if a.condition != b.condition {
                a.condition = None
            }
            a.dependencies.extend(&b.dependencies);
        }
        self.registers.exclusive = self
            .registers
            .exclusive
            .intersection(&b.registers.exclusive)
            .copied()
            .collect();
        self.registers.exhaustive = self
            .registers
            .exhaustive
            .intersection(&b.registers.exhaustive)
            .copied()
            .collect();
        for (r, n) in &b.registers.ready {
            self.registers
                .ready
                .entry(*r)
                .and_modify(|a| *a = (*a).max(*n))
                .or_insert(*n);
        }
        for (a, b) in self
            .registers
            .ports
            .iter_mut()
            .flatten()
            .zip(b.registers.ports.iter().flatten())
        {
            *a = (*a).max(*b);
        }
        for (a, b) in self
            .registers
            .preparations
            .iter_mut()
            .zip(&b.registers.preparations)
        {
            match (a.as_mut(), b) {
                (Some(a), Some(b)) => {
                    a.targets.extend(&b.targets);
                    a.age = a.age.min(b.age)
                }
                _ => *a = None,
            }
        }
        for (a, b) in self
            .resources
            .tags
            .iter_mut()
            .chain(&mut self.resources.dma)
            .zip(b.resources.tags.iter().chain(&b.resources.dma))
        {
            match (a.as_mut(), b) {
                (None, None) => {}
                (Some(a), Some(b)) => {
                    if a.action != b.action || a.leases.len() != b.leases.len() {
                        return Err(error(
                            "request join",
                            "captured request actions disagree",
                            "consume requests before merging control paths",
                        ));
                    }
                    for (a, b) in a.leases.iter_mut().zip(&b.leases) {
                        *a = a.join(b, widen)?;
                    }
                    a.bytes = a.bytes.max(b.bytes);
                    if (a.identity, a.site, a.operation, a.order)
                        != (b.identity, b.site, b.operation, b.order)
                    {
                        return Err(error(
                            "request identity join",
                            "allocation identity/order differs",
                            "partition incompatible lifetimes",
                        ));
                    }
                    a.eligible &= b.eligible;
                    if a.operands.len() != b.operands.len() {
                        return Err(error(
                            "request operands",
                            "captured operand shapes differ",
                            "partition requests",
                        ));
                    }
                    for (a, b) in a.operands.iter_mut().zip(&b.operands) {
                        *a = a.join(b, widen);
                    }
                    a.status = a.status.join(b.status);
                    a.progress.join(&b.progress)?;
                    if widen {
                        a.progress.confirmed =
                            WordRange::new(a.progress.confirmed.min(), a.progress_bound(), 1)
                                .unwrap();
                    }
                }
                _ => {
                    return Err(error(
                        "tag join",
                        "tag lifetimes disagree",
                        "add consuming waits on every predecessor",
                    ));
                }
            }
        }
        if self.resources.stores.len() != b.resources.stores.len()
            || self.resources.commit.len() != b.resources.commit.len()
        {
            return Err(error(
                "store epoch join",
                "epoch entries disagree",
                "close each epoch before the join",
            ));
        }
        for (a, b) in self
            .resources
            .stores
            .iter_mut()
            .chain(&mut self.resources.commit)
            .zip(b.resources.stores.iter().chain(&b.resources.commit))
        {
            *a = a.join(b, widen)?;
        }
        self.resources.commit_remaining = self
            .resources
            .commit_remaining
            .max(b.resources.commit_remaining);
        match (&mut self.resources.cache, &b.resources.cache) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                if (a.base, a.line, a.sets, a.ways) != (b.base, b.line, b.sets, b.ways) {
                    return Err(error(
                        "cache join",
                        "cache configurations differ",
                        "reconfigure to a common clean idle configuration",
                    ));
                }
                a.resident = a.resident.intersection(&b.resident).copied().collect();
                a.pinned.extend(&b.pinned);
                a.dirty.extend(&b.dirty);
                for (s, n) in &b.busy {
                    a.busy
                        .entry(*s)
                        .and_modify(|a| *a = (*a).max(*n))
                        .or_insert(*n);
                }
            }
            _ => {
                return Err(error(
                    "cache join",
                    "enabled state differs",
                    "merge only after a common cache configuration",
                ));
            }
        }
        // Intersect validation identities. Eviction/overlap loses a validation; never invent it.
        if self.resources.act != b.resources.act {
            self.resources.act.clear();
        }
        if self
            .resources
            .speculation
            .keys()
            .ne(b.resources.speculation.keys())
        {
            return Err(error(
                "speculation join",
                "outstanding dependency regions differ",
                "check or recover the regions on all incoming paths",
            ));
        }
        for (pc, a) in &mut self.resources.speculation {
            let b = &b.resources.speculation[pc];
            a.checked &= b.checked;
            a.bounded &= b.bounded;
            a.recovered &= b.recovered;
            a.footprint = a.footprint.join(&b.footprint, widen)?;
        }
        self.normalize();
        Ok(*self != old)
    }
    pub fn entails(&self, b: &Self) -> bool {
        let values = self
            .registers
            .scalar
            .iter()
            .chain(&self.registers.vector)
            .chain(&self.registers.branch)
            .chain([&self.registers.lc, &self.registers.ec])
            .zip(
                b.registers
                    .scalar
                    .iter()
                    .chain(&b.registers.vector)
                    .chain(&b.registers.branch)
                    .chain([&b.registers.lc, &b.registers.ec]),
            )
            .all(|(a, b)| a.entails(b));
        let predicates = self
            .registers
            .predicates
            .iter()
            .zip(&b.registers.predicates)
            .all(|(a, b)| {
                a.truth & !b.truth == 0
                    && (b.condition.is_none() || a.condition == b.condition)
                    && a.dependencies.is_subset(&b.dependencies)
            });
        let requests = self
            .resources
            .tags
            .iter()
            .chain(&self.resources.dma)
            .zip(b.resources.tags.iter().chain(&b.resources.dma))
            .all(|(a, b)| match (a, b) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.action == b.action
                        && (a.identity, a.site, a.operation, a.order)
                            == (b.identity, b.site, b.operation, b.order)
                        && (!b.eligible || a.eligible)
                        && a.operands.len() == b.operands.len()
                        && a.operands
                            .iter()
                            .zip(&b.operands)
                            .all(|(a, b)| a.entails(b))
                        && a.status.entails(b.status)
                        && a.progress.entails(&b.progress)
                        && a.bytes <= b.bytes
                        && a.leases.len() == b.leases.len()
                        && a.leases.iter().zip(&b.leases).all(|(a, b)| a.entails(b))
                }
                _ => false,
            });
        let preps = self
            .registers
            .preparations
            .iter()
            .zip(&b.registers.preparations)
            .all(|(a, b)| match (a, b) {
                (_, None) => true,
                (Some(a), Some(b)) => a.targets.is_subset(&b.targets) && a.age >= b.age,
                _ => false,
            });
        let cache = match (&self.resources.cache, &b.resources.cache) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                (a.base, a.line, a.sets, a.ways) == (b.base, b.line, b.sets, b.ways)
                    && b.resident.is_subset(&a.resident)
                    && a.pinned.is_subset(&b.pinned)
                    && a.dirty.is_subset(&b.dirty)
                    && a.busy
                        .iter()
                        .all(|(set, n)| b.busy.get(set).is_some_and(|m| n <= m))
            }
            _ => false,
        };
        let speculation = self.resources.speculation.len() == b.resources.speculation.len()
            && self.resources.speculation.iter().all(|(pc, a)| {
                b.resources.speculation.get(pc).is_some_and(|b| {
                    a.destination == b.destination
                        && (!b.checked || a.checked)
                        && (!b.bounded || a.bounded)
                        && (!b.recovered || a.recovered)
                        && a.footprint.entails(&b.footprint)
                })
            });
        values
            && predicates
            && requests
            && preps
            && cache
            && speculation
            && self.registers.rrb == b.registers.rrb
            && self.supervisor == b.supervisor
            && self.handler == b.handler
            && b.registers.exclusive.is_subset(&self.registers.exclusive)
            && b.registers.exhaustive.is_subset(&self.registers.exhaustive)
            && self
                .registers
                .ready
                .iter()
                .all(|(r, n)| b.registers.ready.get(r).is_some_and(|m| n <= m))
            && self
                .registers
                .ports
                .iter()
                .flatten()
                .zip(b.registers.ports.iter().flatten())
                .all(|(a, b)| a <= b)
            && self.resources.stores.len() == b.resources.stores.len()
            && self.resources.commit.len() == b.resources.commit.len()
            && self.resources.commit_remaining <= b.resources.commit_remaining
            && self
                .resources
                .stores
                .iter()
                .chain(&self.resources.commit)
                .zip(b.resources.stores.iter().chain(&b.resources.commit))
                .all(|(a, b)| a.entails(b))
            && b.resources
                .act
                .iter()
                .all(|a| self.resources.act.contains(a))
    }
}
pub(crate) fn local_ownership(
    f: &Footprint,
    ctx: ContextId,
    handler: bool,
    deployment: &Deployment,
    cache: Option<&Cache>,
) -> Result<()> {
    if f.empty() {
        return Ok(());
    }
    let Space::Local(core) = f.space else {
        return Ok(());
    };
    let end = f.starts.max() as u128 + f.bytes as u128;
    let owned = deployment.ranges().iter().any(|r| {
        r.context == ctx
            && r.context.core == core
            && (handler == (r.kind == RangeKind::Trap))
            && f.starts.min() >= r.base
            && end <= r.base as u128 + r.bytes as u128
    });
    if !owned {
        return Err(error(
            "local ownership",
            "possible successful access is outside this context's declared ownership",
            "bound/refine the address, declare its owned range, or use a verified transfer protocol",
        ));
    }
    if !handler
        && let Some(c) = cache
        && f.starts.min() < c.end()
        && (c.base as u128) < end
    {
        return Err(error(
            "cache reservation",
            "raw access may alias configured cache data",
            "use cache operations or reconfigure at a clean quiet point",
        ));
    }
    Ok(())
}
