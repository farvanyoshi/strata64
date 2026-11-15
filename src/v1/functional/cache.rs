//! Concrete way selection and software-cache transactions.
use super::*;
use crate::v1::{Descriptor, deployment::RangeKind, execution::CacheLineState};

#[derive(Clone, Debug)]
struct Line {
    backing: u64,
    dirty: bool,
    pinned: bool,
    fresh: bool,
}

#[derive(Clone)]
pub(super) struct Cache {
    base: u64,
    line: u64,
    ways: u8,
    lru: bool,
    sets: Vec<Set>,
}

#[derive(Clone)]
struct Set {
    lines: Vec<Option<Line>>,
    order: Vec<u8>,
    next: u8,
    ready: u128,
}

#[derive(Clone, Default)]
pub(super) struct State(Option<Cache>);

impl State {
    pub fn overlaps(&self, base: u64, bytes: u64) -> bool {
        self.0
            .as_ref()
            .is_some_and(|c| base < c.base + c.bytes() && c.base < base + bytes)
    }

    pub fn dirty(&self) -> bool {
        self.0.as_ref().is_some_and(|c| {
            c.sets
                .iter()
                .flat_map(|s| s.lines.iter().flatten())
                .any(|l| l.dirty)
        })
    }

    pub fn forget_fresh(&mut self, pointer: u64, bytes: u64) {
        if let Some(cache) = &mut self.0 {
            for line in cache
                .sets
                .iter_mut()
                .flat_map(|s| s.lines.iter_mut().flatten())
            {
                if line.backing < pointer + bytes && pointer < line.backing + cache.line {
                    line.fresh = false;
                }
            }
        }
    }

    pub fn configured_bytes(&self) -> u64 {
        self.0.as_ref().map_or(0, Cache::bytes)
    }

    pub fn configured_line(&self) -> u64 {
        self.0.as_ref().map_or(0, |c| c.line)
    }

    pub fn resume_facts(
        &self,
        context: &Context,
        now: u128,
        m: &Machine,
    ) -> Option<crate::v1::verify::model::Cache> {
        let c = self.0.as_ref()?;
        let mut facts = crate::v1::verify::model::Cache {
            base: c.base,
            line: c.line,
            sets: c.sets.len() as u16,
            ways: c.ways,
            resident: BTreeSet::new(),
            absent: BTreeSet::new(),
            fresh: BTreeSet::new(),
            remote: BTreeMap::new(),
            occupied: BTreeMap::new(),
            pinned: BTreeSet::new(),
            dirty: BTreeSet::new(),
            busy: BTreeMap::new(),
        };
        for (set, s) in c.sets.iter().enumerate() {
            let n = set as u16;
            let count = s.lines.iter().flatten().count() as u8;
            if count != 0 {
                facts.occupied.insert(n, count);
            }
            if s.ready > now {
                facts.busy.insert(n, (s.ready - now) as u8);
            }
            for l in s.lines.iter().flatten() {
                let line = l.backing / c.line;
                facts.resident.insert(line);
                if l.pinned {
                    facts.pinned.insert(line);
                }
                if l.fresh {
                    facts.fresh.insert(line);
                }
                if l.dirty {
                    facts.dirty.insert(n);
                }
                if let Ok(a) = fabric::decode_global(m, l.backing, c.line)
                    && matches!(a.space, AddressSpace::Local(_))
                {
                    facts
                        .remote
                        .insert(line, resume::footprint(&a.lease(c.line, false)));
                }
            }
        }
        for r in context.asynchronous.requests.values() {
            match r.cache_reservation {
                Some(Reservation::Set(set)) => {
                    facts.busy.insert(set as u16, 255);
                }
                Some(Reservation::All) => {
                    facts.busy.extend((0..facts.sets).map(|set| (set, 255)));
                }
                None => {}
            }
        }
        Some(facts)
    }

    pub fn snapshot(&self) -> (Option<(u64, u64, u8)>, Vec<CacheLineState>) {
        let Some(c) = &self.0 else {
            return (None, vec![]);
        };
        let mut lines = Vec::new();
        for (index, set) in c.sets.iter().enumerate() {
            for (way, entry) in set.lines.iter().enumerate() {
                if let Some(l) = entry {
                    lines.push(CacheLineState {
                        set: index as u32,
                        way: way as u8,
                        backing: l.backing,
                        pinned: l.pinned,
                        dirty: l.dirty,
                        replacement_order: if c.lru {
                            set.order
                                .iter()
                                .position(|n| usize::from(*n) == way)
                                .unwrap() as u8
                        } else {
                            (way as u8 + c.ways - set.next) % c.ways
                        },
                    });
                }
            }
        }
        (Some((c.base, c.line, c.ways)), lines)
    }
}

impl Cache {
    fn bytes(&self) -> u64 {
        self.sets.len() as u64 * u64::from(self.ways) * self.line
    }
    fn set(&self, address: u64) -> usize {
        ((address / self.line) % self.sets.len() as u64) as usize
    }
    fn data(&self, set: usize, way: usize) -> u64 {
        self.base + (set as u64 * u64::from(self.ways) + way as u64) * self.line
    }
    fn set_lease(&self, core: u8, set: usize, write: bool) -> Lease {
        dma::Address {
            space: AddressSpace::Local(core),
            base: self.data(set, 0),
        }
        .lease(u64::from(self.ways) * self.line, write)
    }
    fn touch(&mut self, set: usize, way: usize, fill: bool) {
        let state = &mut self.sets[set];
        if self.lru {
            state.order.retain(|n| usize::from(*n) != way);
            state.order.push(way as u8);
        } else if fill {
            state.next = (way as u8 + 1) % self.ways;
        }
    }
    fn hit(&self, set: usize, backing: u64) -> Option<usize> {
        self.sets[set]
            .lines
            .iter()
            .position(|l| l.as_ref().is_some_and(|l| l.backing == backing))
    }
    fn victim(&self, set: usize) -> Option<usize> {
        let s = &self.sets[set];
        s.lines.iter().position(Option::is_none).or_else(|| {
            let order = if self.lru {
                s.order.clone()
            } else {
                (0..self.ways).map(|n| (s.next + n) % self.ways).collect()
            };
            order
                .into_iter()
                .map(usize::from)
                .find(|&n| !s.lines[n].as_ref().unwrap().pinned)
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum Reservation {
    Set(usize),
    All,
}

fn reserve_request(out: &mut Changes, reservation: Reservation) {
    let Some(fabric::Effect::Request(r)) = out.fabric.last_mut() else {
        unreachable!()
    };
    r.cache_reservation = Some(reservation);
}

pub(super) enum Effect {
    Configure(State),
    Reserve {
        set: usize,
        until: u128,
    },
    Hit {
        set: usize,
        way: usize,
        dirty: bool,
        at: u128,
    },
    Pin {
        set: usize,
        way: usize,
        pinned: bool,
    },
    Invalidate {
        set: usize,
        way: usize,
    },
}

#[derive(Clone)]
pub(super) struct DirtyLine {
    pub set: usize,
    pub way: usize,
    pub from: dma::Address,
    pub to: dma::Address,
}

#[derive(Clone)]
pub(super) struct Work {
    pub dirty: Vec<DirtyLine>,
    pub line: u64,
    pub written: u64,
    pub fill: Option<(usize, usize, u64, dma::Transfer)>,
}
impl Work {
    pub fn write_bytes(&self) -> u64 {
        self.dirty.len() as u64 * self.line
    }
    pub fn total(&self) -> u64 {
        self.write_bytes() + self.fill.as_ref().map_or(0, |(_, _, _, t)| t.total())
    }
    pub fn advance(
        &mut self,
        machine: &mut Machine,
        id: ContextId,
        amount: u64,
        trace: &mut Vec<TraceRecord>,
    ) -> Result<()> {
        let index = (self.written / self.line) as usize;
        let within = self.written % self.line;
        let entry = &self.dirty[index];
        let from = dma::Address {
            base: entry.from.base + within,
            ..entry.from
        };
        let to = dma::Address {
            base: entry.to.base + within,
            ..entry.to
        };
        dma::reserve_chunk(machine, from, to, amount)?;
        let bytes = fabric::read(machine, from, amount as usize);
        fabric::write(machine, id, to, &bytes, trace)?;
        self.written += amount;
        if self.written.is_multiple_of(self.line) {
            let cache = machine
                .contexts
                .get_mut(&id)
                .unwrap()
                .cache
                .0
                .as_mut()
                .unwrap();
            cache.sets[entry.set].lines[entry.way]
                .as_mut()
                .unwrap()
                .dirty = false;
        }
        Ok(())
    }

    pub fn publish(
        &self,
        machine: &mut Machine,
        id: ContextId,
        key: crate::v1::execution::RequestKey,
        trace: &mut Vec<TraceRecord>,
    ) {
        if let Some((set, way, backing, t)) = &self.fill {
            t.publish(machine, id, key, 0, trace);
            let c = machine
                .contexts
                .get_mut(&id)
                .unwrap()
                .cache
                .0
                .as_mut()
                .unwrap();
            c.sets[*set].lines[*way] = Some(Line {
                backing: *backing,
                dirty: false,
                pinned: false,
                fresh: true,
            });
            c.touch(*set, *way, true);
        }
    }
}

pub(super) fn supports(i: &Instruction) -> bool {
    use Opcode::*;
    matches!(
        i.opcode,
        ScCfg | ScLdw | ScLdd | ScStw | ScStd | ScFill | ScPin | ScUnpin | ScFlush | ScInv
    )
}

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>, out: &mut Changes) -> Issued<()> {
    use Opcode::*;
    let c = e.context;
    let now = e.machine.cycle;
    if i.opcode == ScCfg {
        if !c.quiet()
            || c.cache.dirty()
            || c.cache.0.as_ref().is_some_and(|c| {
                c.sets
                    .iter()
                    .any(|s| s.ready > now || s.lines.iter().flatten().any(|l| l.pinned))
            })
        {
            return Err(Problem::new(
                Cause::Resource,
                "cache configuration requires clean, unpinned quiet state",
            ));
        }
        let base = control::clean(c.word(i.ra)?)?;
        let cfg = control::clean(c.word(i.rb)?)?;
        let fail = || Problem::new(Cause::Illegal, "invalid software cache configuration");
        if cfg >> 12 != 0 {
            return Err(fail());
        }
        if cfg & 2048 == 0 {
            if base != 0 || cfg != 0 {
                return Err(fail());
            }
            out.cache.push(Effect::Configure(State(None)));
            return Ok(());
        }
        let logline = cfg & 15;
        let logsets = cfg >> 4 & 15;
        if !(6..=10).contains(&logline) || logsets > 11 {
            return Err(fail());
        }
        let line = 1u64 << logline;
        let sets = 1usize << logsets;
        let ways = ((cfg >> 8) & 3) as u8 + 1;
        let bytes = sets as u64 * u64::from(ways) * line;
        let profile = e.machine.installed.approval().profile();
        if sets * usize::from(ways) > usize::from(profile.cache_entries)
            || !base.is_multiple_of(line)
            || base
                .checked_add(bytes)
                .is_none_or(|end| end > profile.local_bytes())
        {
            return Err(fail());
        }
        let lease = dma::Address {
            space: AddressSpace::Local(e.id.core),
            base,
        }
        .lease(bytes, true);
        ownership::permit(e.machine, e.id, &lease, false, true)?;
        if !e.machine.objects.iter().any(|o| {
            o.range.kind == RangeKind::Cache
                && o.owner == ownership::Owner::Held(e.id)
                && o.range.base == base
                && o.range.bytes >= bytes
        }) {
            return Err(Problem::new(
                Cause::Resource,
                "cache geometry lacks a reserved local range",
            ));
        }
        let set = Set {
            lines: vec![None; ways as usize],
            order: (0..ways).collect(),
            next: 0,
            ready: now + 1,
        };
        out.cache.push(Effect::Configure(State(Some(Cache {
            base,
            line,
            ways,
            lru: cfg & 1024 != 0,
            sets: vec![set; sets],
        }))));
        return Ok(());
    }
    let cache = c
        .cache
        .0
        .as_ref()
        .ok_or_else(|| Problem::new(Cause::Resource, "software cache is disabled"))?;
    let lookup = matches!(i.opcode, ScLdw | ScLdd | ScStw | ScStd);
    let writing = matches!(i.opcode, ScStw | ScStd);
    if c.memory.commit.is_some()
        || (c.memory.stores.is_some() && !matches!(i.opcode, ScLdw | ScLdd))
    {
        return Err(Problem::new(
            Cause::Resource,
            "cache command in store epoch or commit",
        ));
    }
    let raw = if i.opcode == ScFlush {
        0
    } else {
        control::clean(c.word(i.ra)?)?
    };
    let backing = raw & !(cache.line - 1);
    let set = cache.set(raw);
    if c.asynchronous
        .requests
        .values()
        .any(|r| match r.cache_reservation {
            Some(Reservation::All) => true,
            Some(Reservation::Set(n)) => n == set || i.opcode == ScFlush,
            None => false,
        })
    {
        return Err(Problem::new(
            Cause::Resource,
            "cache reservation retained until consuming DMA wait",
        ));
    }
    let fail = || Problem::new(Cause::Resource, "cache set is reserved");
    if i.opcode == ScFlush {
        if cache.sets.iter().any(|s| s.ready > now) {
            return Err(fail());
        }
    } else if cache.sets[set].ready > now {
        return Err(fail());
    }
    let lease = if i.opcode == ScFlush {
        dma::Address {
            space: AddressSpace::Local(e.id.core),
            base: cache.base,
        }
        .lease(cache.bytes(), false)
    } else {
        cache.set_lease(e.id.core, set, !lookup || writing)
    };
    ownership::permit(e.machine, e.id, &lease, false, true)?;
    out.claim_cache_set(&lease)?;
    let hit = cache.hit(set, backing);
    if lookup {
        let width = u64::from(i.opcode.spec().width);
        if !raw.is_multiple_of(width) {
            return Err(Problem::at(Cause::Data, raw, "misaligned cache lookup"));
        }
        fabric::global(e, raw, width, writing)?;
        let value = if writing {
            Some(control::clean(c.word(i.rd)?)?)
        } else {
            None
        };
        let ready = now + 4;
        out.narrow(
            c,
            c.physical(Bank::Predicate, i.rb),
            u64::from(hit.is_none()),
            ready,
        )?;
        out.cache.push(Effect::Reserve { set, until: ready });
        if hit.is_none() && !writing {
            out.reserve_miss_result(c, c.physical(Bank::Scalar, i.rd), ready)?;
        }
        out.claim_memory(&lease)?;

        if let Some(way) = hit {
            let base = cache.data(set, way) + (raw - backing);
            if let Some(value) = value {
                out.cache_stores.push((
                    ready,
                    memory::Store::new(
                        base as usize,
                        value.to_le_bytes()[..width as usize].to_vec(),
                    ),
                ));
            } else {
                let mut bytes = [0u8; 8];
                bytes[..width as usize]
                    .copy_from_slice(&e.core.local[base as usize..(base + width) as usize]);
                out.scalar(
                    c,
                    i.rd,
                    Word {
                        bits: u64::from_le_bytes(bytes),
                        poison: false,
                    },
                    ready,
                )?;
            }
            out.cache.push(Effect::Hit {
                set,
                way,
                dirty: writing,
                at: ready,
            });
        }
        return Ok(());
    }
    match i.opcode {
        ScPin | ScUnpin | ScInv => {
            out.claim_memory(&lease)?;
            // These are tag operations. An old remote line can be invalidated
            // even after its backing ownership changed.
            let _ = fabric::decode_global(e.machine, backing, cache.line)?;
            out.cache.push(Effect::Reserve {
                set,
                until: now + 1,
            });
            if i.opcode == ScPin
                && (hit.is_none()
                    || cache.sets[set]
                        .lines
                        .iter()
                        .enumerate()
                        .any(|(way, l)| Some(way) != hit && l.as_ref().is_some_and(|l| l.pinned)))
            {
                return Err(Problem::new(
                    Cause::Resource,
                    "cache pin needs an unreserved resident way and unique pin",
                ));
            }
            if let Some(way) = hit {
                let line = cache.sets[set].lines[way].as_ref().unwrap();
                if i.opcode == ScInv {
                    if line.dirty || line.pinned {
                        return Err(Problem::new(
                            Cause::Resource,
                            "cannot invalidate dirty or pinned cache line",
                        ));
                    }
                    out.cache.push(Effect::Invalidate { set, way });
                } else {
                    out.cache.push(Effect::Pin {
                        set,
                        way,
                        pinned: i.opcode == ScPin,
                    })
                }
            }
        }
        ScFill | ScFlush => {
            let Descriptor::Dma { tag, .. } = i.descriptor else {
                unreachable!()
            };
            let mut leases = Vec::new();
            let mut work = Work {
                dirty: vec![],
                line: cache.line,
                written: 0,
                fill: None,
            };
            let source = if i.opcode == ScFill {
                Some(fabric::global(e, backing, cache.line, false)?)
            } else {
                None
            };
            if let Some(source) = source
                && matches!(source.space, AddressSpace::Local(_))
            {
                leases.push(source.lease(cache.line, false));
            }
            if i.opcode == ScFill && hit.is_some() {
                leases.push(lease);
                fabric::allocate(i, e, out, tag, vec![raw], leases, fabric::Work::Empty)?;
                reserve_request(out, Reservation::Set(set));
                return Ok(());
            }
            let mut capture_dirty = |set, way, line: &Line| -> Issued<()> {
                if line.dirty {
                    let to = fabric::global(e, line.backing, cache.line, true)?;
                    if matches!(to.space, AddressSpace::Local(_)) {
                        leases.push(to.lease(cache.line, true));
                    }
                    work.dirty.push(DirtyLine {
                        set,
                        way,
                        from: dma::Address {
                            space: AddressSpace::Local(e.id.core),
                            base: cache.data(set, way),
                        },
                        to,
                    });
                }
                Ok(())
            };
            if let Some(source) = source {
                let way = cache
                    .victim(set)
                    .ok_or_else(|| Problem::new(Cause::Resource, "cache has no unpinned victim"))?;
                if let Some(line) = &cache.sets[set].lines[way] {
                    capture_dirty(set, way, line)?;
                }
                let t = dma::Transfer::new(
                    dma::Rows::Linear(source),
                    dma::Rows::Linear(dma::Address {
                        space: AddressSpace::Local(e.id.core),
                        base: cache.data(set, way),
                    }),
                    cache.line,
                    1,
                    true,
                );
                work.fill = Some((set, way, backing, t));
            } else {
                for (set, s) in cache.sets.iter().enumerate() {
                    for (way, l) in s.lines.iter().enumerate() {
                        if let Some(l) = l {
                            capture_dirty(set, way, l)?
                        }
                    }
                }
            }
            leases.push(lease);
            let work = if work.total() == 0 {
                fabric::Work::Empty
            } else {
                fabric::Work::Cache(work)
            };
            fabric::allocate(i, e, out, tag, vec![raw], leases, work)?;
            reserve_request(
                out,
                if i.opcode == ScFlush {
                    Reservation::All
                } else {
                    Reservation::Set(set)
                },
            );
            return Ok(());
        }
        _ => unreachable!(),
    }
    Ok(())
}

pub(super) fn accept(c: &mut Context, effects: Vec<Effect>) {
    for effect in effects {
        if let Effect::Configure(state) = effect {
            c.cache = state;
            continue;
        }
        let cache = c.cache.0.as_mut().unwrap();
        match effect {
            Effect::Reserve { set, until } => cache.sets[set].ready = until,
            Effect::Hit {
                set,
                way,
                dirty,
                at,
            } => c.cache_hits.push((at, set, way, dirty)),
            Effect::Pin { set, way, pinned } => {
                cache.sets[set].lines[way].as_mut().unwrap().pinned = pinned
            }
            Effect::Invalidate { set, way } => cache.sets[set].lines[way] = None,
            Effect::Configure(_) => unreachable!(),
        }
    }
}

pub(super) fn publish(c: &mut Context, cycle: u128) {
    c.cache_hits.retain(|&(at, set, way, dirty)| {
        if at > cycle {
            return true;
        }
        let cache = c.cache.0.as_mut().unwrap();
        cache.sets[set].lines[way].as_mut().unwrap().dirty |= dirty;
        cache.touch(set, way, false);
        false
    });
}
