use super::{VerificationError as Error, VerificationResult as Result, domain::WordRange};
use crate::v1::{
    Bank, Opcode, Register,
    deployment::{ContextId, Deployment, RangeKind},
};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy)]
pub(crate) struct Widening {
    pub values: bool,
    pub time: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Affine {
    pub symbol: u32,
    pub scale: u64,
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
    /// Vector numeric facts summarize every unsigned 32-bit lane. Other
    /// operations can conservatively use TOP while retaining poison/provenance.
    pub fn vector_words(words: [u64; 4]) -> WordRange {
        words
            .into_iter()
            .flat_map(|word| [word & u32::MAX as u64, word >> 32])
            .map(WordRange::constant)
            .reduce(WordRange::join)
            .unwrap()
    }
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
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Space {
    Local(u8),
    Instruction(u8),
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
            && a.scale == c.scale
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
    pub fn same_address(&self, b: &Self) -> bool {
        self.space == b.space
            && self.bytes == b.bytes
            && (self.starts.singleton().is_some()
                && self.starts.singleton() == b.starts.singleton()
                || self.affine.is_some() && self.affine == b.affine)
    }
    pub fn definitely_overlaps(&self, b: &Self) -> bool {
        if self.space != b.space || self.empty() || b.empty() {
            return false;
        }
        if (self.starts.max() as u128) < b.starts.min() as u128 + b.bytes as u128
            && (b.starts.max() as u128) < self.starts.min() as u128 + self.bytes as u128
        {
            return true;
        }
        matches!((self.affine,b.affine),(Some(a),Some(c)) if a.symbol==c.symbol&&a.scale==c.scale&&a.offset<c.offset+b.bytes as i128&&c.offset<a.offset+self.bytes as i128)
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
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
    /// Maximum reservation envelope; never used as an exact completion size.
    pub bytes: u64,
    pub extent: WordRange,
    /// External progress includes possible victim writeback, independently of inbound bytes.
    pub work: WordRange,
    pub status: super::request::RequestStatus,
    pub eligible: bool,
    pub operands: Vec<Value>,
    pub identity: Option<super::request::RequestId>,
    /// Linear delivery authorization, retired on receiver publication; captured
    /// operands, allocation identity and irreversible progress remain immutable.
    pub release: Option<super::request::RequestId>,
    pub site: usize,
    pub operation: Opcode,
    pub progress: super::request::Progress,
    pub action: TagAction,
    pub order: u16,
}
impl Request {
    pub fn successful_progress(&self) -> WordRange {
        if self.progress.blocks {
            self.operands[1].range
        } else {
            self.work
        }
    }
    pub fn publication_extent(&self) -> WordRange {
        if matches!(
            self.operation,
            Opcode::DmaGet | Opcode::DmaGet2d | Opcode::DmaGather | Opcode::ScFill | Opcode::Ifetch
        ) {
            self.extent
        } else {
            WordRange::constant(0)
        }
    }
    pub fn progress_bound(&self) -> u64 {
        self.successful_progress().max()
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
    pub requirements: [Vec<Condition>; 2],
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
    /// Guaranteed absent tags and copies fetched under current ownership.
    pub absent: BTreeSet<u64>,
    pub fresh: BTreeSet<u64>,
    /// Possible remote backing lines, including uncertain replacement victims.
    pub remote: BTreeMap<u64, Footprint>,
    /// Upper bound per set; absence means zero occupied ways.
    pub occupied: BTreeMap<u16, u8>,
    pub pinned: BTreeSet<u64>,
    pub dirty: BTreeSet<u16>,
    pub busy: BTreeMap<u16, u8>, // 255: held by an unconsumed fill/flush
}
impl Cache {
    pub fn set(&self, line: u64) -> u16 {
        (line % self.sets as u64) as u16
    }
    pub fn excludes(&self, line: u64) -> bool {
        self.absent.contains(&line)
            || (!self.resident.contains(&line)
                && self
                    .resident
                    .iter()
                    .filter(|l| self.set(**l) == self.set(line))
                    .count()
                    == self.occupied.get(&self.set(line)).copied().unwrap_or(0) as usize)
    }
    pub fn end(&self) -> u64 {
        self.base + self.line * self.sets as u64 * self.ways as u64
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Act {
    pub origin: Option<usize>,
    pub destination: u8,
    pub footprint: Footprint,
    pub valid: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Speculation {
    pub slot: u8,
    pub order: u8,
    pub alias: bool,
    pub bounds: BTreeSet<usize>,
    pub checks: BTreeSet<usize>,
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
    pub store_values: Vec<Value>,
    pub commit_values: Vec<Value>,
    pub commit_remaining: u8,
    pub cache: Option<Cache>,
    pub act: Vec<Act>,
    pub act_possible: BTreeSet<u8>,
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
    pub fn forget_act_guarantees(&mut self) {
        self.resources.act.clear();
        for origin in self.resources.speculation.values_mut() {
            if origin.alias {
                origin.checked = false;
            }
        }
    }
    pub fn check_size(&self) -> Result<()> {
        let values = self
            .registers
            .scalar
            .iter()
            .chain(&self.registers.vector)
            .chain(&self.registers.branch)
            .chain([&self.registers.lc, &self.registers.ec])
            .chain(&self.resources.store_values)
            .chain(&self.resources.commit_values);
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
        if self
            .registers
            .predicates
            .iter()
            .any(|p| p.requirements.iter().any(|cs| cs.len() > 16))
        {
            return Err(error(
                "predicate growth",
                "more than 16 condition facts per outcome",
                "split the predicate expression",
            ));
        }
        if atoms > 4096
            || self.resources.speculation.len() > 64
            || self
                .resources
                .speculation
                .values()
                .any(|s| s.bounds.len() > 64 || s.checks.len() > 64)
        {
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
                    requirements: std::array::from_fn(|_| vec![]),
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
                store_values: vec![],
                commit_values: vec![],
                commit_remaining: 0,
                cache: None,
                act: vec![],
                act_possible: BTreeSet::new(),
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
    pub fn fresh(&self) -> Result<Value> {
        let used: BTreeSet<_> = self.all_affines().map(|a| a.symbol).collect();
        let bound = u32::try_from(used.len())
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| {
                error(
                    "affine identity",
                    "symbol capacity exhausted",
                    "reject analysis without approval",
                )
            })?;
        let symbol = (1..=bound).find(|n| !used.contains(n)).ok_or_else(|| {
            error(
                "affine identity",
                "no fresh symbol",
                "reject analysis without approval",
            )
        })?;
        Ok(Value {
            affine: Some(Affine {
                symbol,
                scale: 1,
                offset: 0,
            }),
            ..Value::unknown()
        })
    }
    fn all_affines(&self) -> impl Iterator<Item = Affine> + '_ {
        self.registers
            .scalar
            .iter()
            .chain(&self.registers.vector)
            .chain(&self.registers.branch)
            .chain([&self.registers.lc, &self.registers.ec])
            .chain(&self.resources.store_values)
            .chain(&self.resources.commit_values)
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
        // Nominal origin labels are ranked by live issue order, not static PC.
        let mut origins: Vec<_> = self
            .resources
            .speculation
            .iter()
            .map(|(id, s)| (*id, s.order))
            .collect();
        origins.sort_by_key(|(_, order)| *order);
        let ids: BTreeMap<_, _> = origins
            .iter()
            .enumerate()
            .map(|(n, (id, _))| (*id, n + 1))
            .collect();
        self.rename_origins(&ids);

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
            .chain(&mut self.resources.store_values)
            .chain(&mut self.resources.commit_values)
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
    pub fn retire_dead_origins(&mut self) {
        let live: BTreeSet<_> = self
            .registers
            .scalar
            .iter()
            .chain(&self.registers.vector)
            .chain(&self.registers.branch)
            .chain([&self.registers.lc, &self.registers.ec])
            .chain(&self.resources.store_values)
            .chain(&self.resources.commit_values)
            .flat_map(|v| v.dependencies.iter().copied())
            .chain(
                self.registers
                    .predicates
                    .iter()
                    .flat_map(|p| p.dependencies.iter().copied()),
            )
            .chain(
                self.resources
                    .tags
                    .iter()
                    .chain(&self.resources.dma)
                    .flatten()
                    .flat_map(|q| {
                        q.operands
                            .iter()
                            .flat_map(|v| v.dependencies.iter().copied())
                    }),
            )
            .chain(self.resources.act.iter().filter_map(|a| a.origin))
            .collect();
        self.resources.speculation.retain(|id, _| live.contains(id));
    }
    pub fn rename_origins(&mut self, ids: &BTreeMap<usize, usize>) {
        let rename = |ds: &mut BTreeSet<usize>| {
            *ds = ds
                .iter()
                .map(|d| ids.get(d).copied().unwrap_or(*d))
                .collect();
        };
        for v in self
            .registers
            .scalar
            .iter_mut()
            .chain(&mut self.registers.vector)
            .chain(&mut self.registers.branch)
            .chain([&mut self.registers.lc, &mut self.registers.ec])
            .chain(&mut self.resources.store_values)
            .chain(&mut self.resources.commit_values)
        {
            rename(&mut v.dependencies);
        }
        for p in &mut self.registers.predicates {
            rename(&mut p.dependencies);
        }
        for q in self
            .resources
            .tags
            .iter_mut()
            .chain(&mut self.resources.dma)
            .flatten()
        {
            for v in &mut q.operands {
                rename(&mut v.dependencies);
            }
        }
        for a in &mut self.resources.act {
            a.origin = a.origin.map(|id| ids.get(&id).copied().unwrap_or(id));
        }
        let mut origins: Vec<_> = std::mem::take(&mut self.resources.speculation)
            .into_iter()
            .collect();
        origins.sort_by_key(|(_, s)| s.order);
        for (n, (id, mut origin)) in origins.into_iter().enumerate() {
            origin.order = (n + 1) as u8;
            self.resources
                .speculation
                .insert(ids.get(&id).copied().unwrap_or(id), origin);
        }
    }
    pub fn fresh_origin(&self) -> Result<usize> {
        (1..=66)
            .find(|id| !self.resources.speculation.contains_key(id))
            .ok_or_else(|| {
                error(
                    "speculation growth",
                    "64 live speculative generations",
                    "retire old dependency chains before another hoist",
                )
            })
    }
    pub fn forget_predicate(&mut self, p: u8) {
        self.registers.exclusive.retain(|(a, b)| *a != p && *b != p);
        self.registers
            .exhaustive
            .retain(|(a, b)| *a != p && *b != p);
        self.registers.predicates[p as usize] = Predicate {
            truth: 3,
            condition: None,
            requirements: std::array::from_fn(|_| vec![]),
            dependencies: BTreeSet::new(),
        };
    }
    pub fn forget_scalar(&mut self, r: u8) {
        for p in &mut self.registers.predicates {
            if p.condition.is_some_and(|c| c.left == r || c.right == r) {
                p.condition = None;
            }
            for facts in &mut p.requirements {
                facts.retain(|c| c.left != r && c.right != r);
            }
        }
        let origins: Vec<_> = self
            .resources
            .act
            .iter()
            .filter(|a| a.destination == r)
            .filter_map(|a| a.origin)
            .collect();
        for id in origins {
            if let Some(s) = self.resources.speculation.get_mut(&id)
                && s.alias
            {
                s.checked = false;
            }
        }
        self.resources.act_possible.remove(&r);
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
                self.resources.commit_values.clear();
                let writes = std::mem::take(&mut self.resources.commit);
                for w in writes {
                    self.invalidate(&w)
                }
            }
        }
    }
    pub fn invalidate(&mut self, f: &Footprint) {
        self.invalidate_on_write(f, true);
    }
    /// A possible write removes guaranteed validation, but cannot rule out a
    /// successful alias check on executions where the write does not occur.
    pub fn invalidate_on_write(&mut self, f: &Footprint, guaranteed: bool) {
        for s in self.resources.speculation.values_mut() {
            if s.alias && !s.footprint.disjoint(f) {
                s.checked = false;
            }
        }
        for a in &mut self.resources.act {
            if !a.footprint.disjoint(f) {
                a.valid = false;
                if guaranteed && a.footprint.definitely_overlaps(f) {
                    self.resources.act_possible.remove(&a.destination);
                }
            }
        }
    }
    pub fn join(&mut self, b: &Self, widen: Widening) -> Result<bool> {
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
            *a = a.join(b, widen.values);
        }
        for (a, b) in self
            .registers
            .predicates
            .iter_mut()
            .zip(&b.registers.predicates)
        {
            a.truth |= b.truth;
            if a.condition != b.condition {
                a.condition = None;
            }
            for n in 0..2 {
                a.requirements[n].retain(|c| b.requirements[n].contains(c));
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
                    if a.action != b.action
                        || a.release != b.release
                        || a.leases.len() != b.leases.len()
                    {
                        return Err(error(
                            "request join",
                            "captured request actions disagree",
                            "consume requests before merging control paths",
                        ));
                    }
                    for (a, b) in a.leases.iter_mut().zip(&b.leases) {
                        *a = a.join(b, widen.values)?;
                    }
                    a.bytes = a.bytes.max(b.bytes);
                    // The immutable allocation's finite reservation already bounds
                    // the extent; widening it to TOP would invent oversized work.
                    a.extent = a.extent.join(b.extent);
                    a.work = a.work.join(b.work);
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
                        *a = a.join(b, widen.values);
                    }
                    a.status = a.status.join(b.status);
                    a.progress.join(&b.progress)?;
                    if widen.time {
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
            || self.resources.commit_remaining != b.resources.commit_remaining
        {
            return Err(error(
                "store epoch join",
                "epoch entries or fixed publication times disagree",
                "keep distinct publication times in separate partitions",
            ));
        }
        for (a, b) in self
            .resources
            .stores
            .iter_mut()
            .chain(&mut self.resources.commit)
            .zip(b.resources.stores.iter().chain(&b.resources.commit))
        {
            *a = a.join(b, widen.values)?;
        }
        if self.resources.store_values.len() != b.resources.store_values.len()
            || self.resources.commit_values.len() != b.resources.commit_values.len()
        {
            return Err(error(
                "store data join",
                "different ordered store values",
                "partition epoch structures",
            ));
        }
        for (a, b) in self
            .resources
            .store_values
            .iter_mut()
            .chain(&mut self.resources.commit_values)
            .zip(
                b.resources
                    .store_values
                    .iter()
                    .chain(&b.resources.commit_values),
            )
        {
            *a = a.join(b, widen.values);
        }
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
                a.absent = a.absent.intersection(&b.absent).copied().collect();
                a.fresh = a.fresh.intersection(&b.fresh).copied().collect();
                for (set, n) in &b.occupied {
                    a.occupied
                        .entry(*set)
                        .and_modify(|m| *m = (*m).max(*n))
                        .or_insert(*n);
                }
                for (line, f) in &b.remote {
                    if let Some(old) = a.remote.get(line) {
                        a.remote.insert(*line, old.join(f, widen.values)?);
                    } else {
                        a.remote.insert(*line, f.clone());
                    }
                }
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
        self.resources
            .act_possible
            .extend(&b.resources.act_possible);
        // Intersect validation identities. Eviction/overlap loses a validation; never invent it.
        if self.resources.act != b.resources.act {
            self.forget_act_guarantees();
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
            if (a.load, a.slot, a.order, a.alias, a.destination)
                != (b.load, b.slot, b.order, b.alias, b.destination)
            {
                return Err(error(
                    "speculation join",
                    "incompatible origin generations",
                    "partition live issue identities",
                ));
            }
            a.checked &= b.checked;
            a.bounded &= b.bounded;
            a.recovered &= b.recovered;
            a.bounds = a.bounds.intersection(&b.bounds).copied().collect();
            a.checks = a.checks.intersection(&b.checks).copied().collect();
            a.footprint = a.footprint.join(&b.footprint, widen.values)?;
        }
        self.normalize();
        Ok(*self != old)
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
