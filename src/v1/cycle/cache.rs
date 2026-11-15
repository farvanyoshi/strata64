//! Explicit software-cache geometry, tag state, and staged line operations.
use super::*;
use crate::v1::{diagnostic::TagKind, execution::CacheLineState};

#[derive(Clone)]
pub(super) struct Cache {
    base: u64,
    line: u64,
    ways: usize,
    lru: bool,
    sets: Vec<Set>,
}

#[derive(Clone)]
struct Set {
    ways: Vec<Option<Line>>,
    order: Vec<usize>,
    rr: usize,
    busy_until: u128,
}

#[derive(Clone)]
struct Line {
    address: u64,
    dirty: bool,
    pinned: bool,
    fresh: bool,
}

impl Cache {
    pub fn dirty(&self) -> bool {
        self.sets
            .iter()
            .flat_map(|s| s.ways.iter().flatten())
            .any(|line| line.dirty)
    }

    pub fn size(&self) -> u64 {
        self.line * (self.ways * self.sets.len()) as u64
    }

    pub fn data_range(&self) -> Range<u64> {
        self.base..self.base + self.size()
    }

    fn offset(&self, set: usize, way: usize) -> u64 {
        self.base + self.line * (set * self.ways + way) as u64
    }

    pub fn set(&self, raw: u64) -> usize {
        (raw / self.line) as usize % self.sets.len()
    }

    pub fn snapshot(&self) -> Vec<CacheLineState> {
        self.sets
            .iter()
            .enumerate()
            .flat_map(|(set, s)| {
                s.ways.iter().enumerate().filter_map(move |(way, line)| {
                    line.as_ref().map(|line| {
                        let order = if self.lru {
                            s.order.iter().position(|&w| w == way).unwrap()
                        } else {
                            (way + self.ways - s.rr) % self.ways
                        };
                        CacheLineState {
                            set: set as u32,
                            way: way as u8,
                            backing: line.address,
                            pinned: line.pinned,
                            dirty: line.dirty,
                            replacement_order: order as u8,
                        }
                    })
                })
            })
            .collect()
    }

    pub fn geometry(&self) -> (u64, u64, u8) {
        (self.base, self.line, self.ways as u8)
    }

    pub fn invalidate_freshness(&mut self, pointer: u64, bytes: u64) {
        for line in self
            .sets
            .iter_mut()
            .flat_map(|set| set.ways.iter_mut().flatten())
        {
            if line.address < pointer + bytes && pointer < line.address + self.line {
                line.fresh = false;
            }
        }
    }

    pub fn resume_facts(
        &self,
        port: &fabric::Port,
        machine: &Machine,
    ) -> crate::v1::verify::model::Cache {
        use crate::v1::verify::{
            domain::WordRange,
            model::{Cache, Footprint, Space},
        };
        let mut facts = Cache {
            base: self.base,
            line: self.line,
            sets: self.sets.len() as u16,
            ways: self.ways as u8,
            resident: Default::default(),
            absent: Default::default(),
            fresh: Default::default(),
            remote: Default::default(),
            occupied: Default::default(),
            pinned: Default::default(),
            dirty: Default::default(),
            busy: Default::default(),
        };
        for (index, set) in self.sets.iter().enumerate() {
            let index = index as u16;
            if set.busy_until > machine.cycle {
                facts
                    .busy
                    .insert(index, (set.busy_until - machine.cycle) as u8);
            }
            for line in set.ways.iter().flatten() {
                let key = line.address / self.line;
                *facts.occupied.entry(index).or_default() += 1;
                facts.resident.insert(key);
                if line.pinned {
                    facts.pinned.insert(key);
                }
                if line.dirty {
                    facts.dirty.insert(index);
                }
                if line.fresh {
                    facts.fresh.insert(key);
                }
                if let Ok(address) =
                    fabric::decode_global(machine.profile(), line.address, self.line)
                    && let AddressSpace::Local(core) = address.space
                {
                    facts.remote.insert(
                        key,
                        Footprint {
                            space: Space::Local(core),
                            starts: WordRange::constant(address.offset),
                            bytes: self.line,
                            write: false,
                            affine: None,
                        },
                    );
                }
            }
        }
        for request in port.requests.values() {
            match request.state.opcode {
                Opcode::ScFill => {
                    facts
                        .busy
                        .insert(self.set(request.state.captured[0]) as u16, 255);
                }
                Opcode::ScFlush => facts.busy.extend((0..facts.sets).map(|set| (set, 255))),
                _ => (),
            }
        }
        facts
    }

    fn touched(&mut self, set: usize, way: usize, installed: bool) {
        let s = &mut self.sets[set];
        if self.lru {
            let previous = s.order.iter().position(|&n| n == way).unwrap();
            s.order[previous..].rotate_left(1);
        } else if installed {
            s.rr = (way + 1) % self.ways;
        }
    }

    fn victim(&self, set: usize) -> Option<usize> {
        let s = &self.sets[set];
        s.ways.iter().position(Option::is_none).or_else(|| {
            (0..self.ways)
                .map(|n| {
                    if self.lru {
                        s.order[n]
                    } else {
                        (s.rr + n) % self.ways
                    }
                })
                .find(|&way| !s.ways[way].as_ref().unwrap().pinned)
        })
    }
}

pub(super) enum IssueEffect {
    Configure(Option<Cache>),
    Reserve {
        set: usize,
        until: u128,
    },
    ReplaceTag {
        set: usize,
        way: usize,
        action: Opcode,
    },
}

impl IssueEffect {
    pub fn apply(self, cache: &mut Option<Cache>) {
        match self {
            Self::Configure(c) => *cache = c,
            Self::Reserve { set, until } => cache.as_mut().unwrap().sets[set].busy_until = until,
            Self::ReplaceTag { set, way, action } => {
                let line = &mut cache.as_mut().unwrap().sets[set].ways[way];
                match action {
                    Opcode::ScInv => *line = None,
                    _ => line.as_mut().unwrap().pinned = action == Opcode::ScPin,
                }
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct Hit {
    pub ready: u128,
    pub set: usize,
    pub way: usize,
    pub dirty: bool,
    pub data: Option<memory::LocalStore>,
}

impl Hit {
    pub fn update(&self, cache: &mut Option<Cache>) {
        let cache = cache.as_mut().unwrap();
        cache.sets[self.set].ways[self.way].as_mut().unwrap().dirty |= self.dirty;
        cache.touched(self.set, self.way, false);
    }
}

#[derive(Clone)]
pub(super) struct Transaction {
    line: u64,
    pub written: u64,
    dirty: Vec<(usize, usize, dma::Address, dma::Address)>,
    fill: Option<Fill>,
}

#[derive(Clone)]
struct Fill {
    set: usize,
    way: usize,
    backing: u64,
    from: dma::Address,
    to: dma::Address,
    data: Option<Arc<[u8]>>,
}

impl Transaction {
    pub fn output(&self) -> u64 {
        self.line * self.dirty.len() as u64
    }

    pub fn publication(&self) -> u64 {
        if self.fill.is_some() { self.line } else { 0 }
    }

    pub fn total(&self) -> u64 {
        self.output() + self.publication()
    }

    pub fn chunk(
        &mut self,
        m: &mut Machine,
        id: ContextId,
        amount: u64,
        trace: &mut Vec<TraceRecord>,
    ) -> Result<()> {
        if amount == 0
            || amount > 32
            || amount > self.output() - self.written
            || amount > self.line - self.written % self.line
        {
            return Err("cache progress does not fit the next dirty-line service".into());
        }
        let (set, way, mut from, mut to) = self.dirty[(self.written / self.line) as usize];
        let intra = self.written % self.line;
        from.offset += intra;
        to.offset += intra;
        dma::reserve_service(m, from, to, amount)?;
        let mut bytes = vec![];
        m.read_bytes(from, amount as usize, &mut bytes);
        m.write_bytes(id, to, bytes, trace)?;
        self.written += amount;
        if self.written.is_multiple_of(self.line) {
            m.contexts
                .get_mut(&id)
                .unwrap()
                .user_mut()
                .cache
                .as_mut()
                .unwrap()
                .sets[set]
                .ways[way]
                .as_mut()
                .unwrap()
                .dirty = false;
        }
        Ok(())
    }

    pub fn capture_fill(&mut self, m: &Machine) {
        if let Some(fill) = &mut self.fill {
            let mut bytes = Vec::with_capacity(self.line as usize);
            m.read_bytes(fill.from, self.line as usize, &mut bytes);
            fill.data = Some(bytes.into());
        }
    }

    pub fn publish(self, m: &mut Machine, id: ContextId, trace: &mut Vec<TraceRecord>) {
        let Some(fill) = self.fill else { return };
        m.write_bytes(id, fill.to, fill.data.unwrap().to_vec(), trace)
            .expect("cache owns fill destination");
        let cache = m.contexts.get_mut(&id).unwrap().cache.as_mut().unwrap();
        cache.sets[fill.set].ways[fill.way] = Some(Line {
            address: fill.backing,
            dirty: false,
            pinned: false,
            fresh: true,
        });
        cache.touched(fill.set, fill.way, true);
    }
}

pub(super) fn supports(op: Opcode) -> bool {
    use Opcode::*;
    matches!(
        op,
        ScCfg | ScLdw | ScLdd | ScStw | ScStd | ScFill | ScPin | ScUnpin | ScFlush | ScInv
    )
}

pub(super) fn evaluate(i: &Instruction, e: &Issue<'_>, out: &mut IssuePacket) -> IssueResult<()> {
    use Opcode::*;
    if i.opcode == ScCfg {
        return configure(i, e, out);
    }
    let c = e.context;
    let config = c
        .cache
        .as_ref()
        .ok_or_else(|| Fault::new(Cause::Resource, "software cache is disabled"))?;
    let lookup = matches!(i.opcode, ScLdw | ScLdd | ScStw | ScStd);
    let writes = matches!(i.opcode, ScStw | ScStd);
    if c.memory.commit.is_some() || c.memory.buffered.is_some() && (!lookup || writes) {
        return Err(Fault::new(
            Cause::Resource,
            "cache operation conflicts with an epoch or commit",
        )
        .into());
    }
    let raw = if i.opcode == ScFlush {
        0
    } else {
        control::clean(e.scalar(i.ra)?)?
    };
    let line_base = raw & !(config.line - 1);
    let set = config.set(raw);
    let sets = if i.opcode == ScFlush {
        0..config.sets.len()
    } else {
        set..set + 1
    };
    let now = e.state.cycle;
    let core = e.id.core;
    if sets
        .clone()
        .any(|n| config.sets[n].busy_until > now || out.cache_sets.contains(&n))
    {
        return Err(Fault::new(Cause::Resource, "software-cache set is reserved").into());
    }
    out.cache_sets.extend(sets.clone());
    let data_start = config.offset(sets.start, 0);
    let lease = Lease {
        space: AddressSpace::Local(core),
        base: data_start,
        bytes: config.line * (config.ways * sets.len()) as u64,
        write: if i.opcode == ScFlush {
            false
        } else {
            !lookup || writes
        },
    };
    memory::authorize_cache(e, &lease)?;
    if c.port.requests.values().any(|r| {
        matches!(r.state.opcode, ScFill | ScFlush)
            && r.state.leases.iter().any(|owned| {
                owned.space == lease.space
                    && lease.base < owned.base + owned.bytes
                    && owned.base < lease.base + lease.bytes
            })
    }) {
        return Err(Fault::new(Cause::Resource, "cache set held until consuming DMA wait").into());
    }
    let span = lease.base as usize..(lease.base + lease.bytes) as usize;
    if out
        .accesses
        .iter()
        .any(|(old, write)| (*write || lease.write) && memory::overlaps(&span, old))
    {
        return Err(Fault::at(
            Cause::Data,
            lease.base,
            "bundled cache data access overlaps",
        )
        .into());
    }
    out.accesses.push((span, lease.write));
    let tagset = &config.sets[set];
    let hit = tagset
        .ways
        .iter()
        .position(|l| l.as_ref().is_some_and(|l| l.address == line_base));
    let address = |raw, bytes| fabric::decode_global(e.state.profile(), raw, bytes);
    match i.opcode {
        ScLdw | ScLdd | ScStw | ScStd => {
            let width = usize::from(i.opcode.spec().width);
            if !raw.is_multiple_of(width as u64) {
                return Err(Fault::at(Cause::Data, raw, "cache word is misaligned").into());
            }
            let backing = address(raw, width as u64)?;
            fabric::grant_remote(e, raw, &backing.lease(width as u64, writes))?;
            let written = if writes {
                Some(control::clean(e.scalar(i.rd)?)?)
            } else {
                None
            };
            let latency = e.state.profile().cache_exclusion;
            let at = now + u128::from(latency);
            out.write(
                e,
                c.mapped(Bank::Predicate, i.rb),
                [u64::from(hit.is_none()), 0, 0, 0],
                false,
                latency,
            )?;
            out.cache_effects
                .push(IssueEffect::Reserve { set, until: at });
            if let Some(way) = hit {
                let start = (config.offset(set, way) + raw - line_base) as usize;
                let data = if let Some(bits) = written {
                    Some(memory::LocalStore {
                        address: start,
                        bytes: bits.to_le_bytes()[..width].to_vec(),
                        sources: Default::default(),
                    })
                } else {
                    let mut bytes = [0; 8];
                    bytes[..width].copy_from_slice(&e.core.local[start..start + width]);
                    out.word(
                        e,
                        i.rd,
                        Word {
                            bits: u64::from_le_bytes(bytes),
                            poison: false,
                        },
                        latency,
                    )?;
                    None
                };
                out.cache_hits.push(Hit {
                    ready: at,
                    set,
                    way,
                    dirty: writes,
                    data,
                });
            } else if !writes {
                out.reserve_miss(e, c.mapped(Bank::Scalar, i.rd), at)?;
            }
        }
        ScPin | ScUnpin | ScInv => {
            address(line_base, config.line)?;
            out.cache_effects.push(IssueEffect::Reserve {
                set,
                until: now + 1,
            });
            if i.opcode == ScPin
                && (hit.is_none()
                    || tagset
                        .ways
                        .iter()
                        .enumerate()
                        .any(|(n, l)| Some(n) != hit && l.as_ref().is_some_and(|l| l.pinned)))
            {
                return Err(Fault::new(
                    Cause::Resource,
                    "pin requires a resident way and one pin per set",
                )
                .into());
            }
            if let Some(way) = hit {
                let line = tagset.ways[way].as_ref().unwrap();
                if i.opcode == ScInv && (line.dirty || line.pinned) {
                    return Err(Fault::new(
                        Cause::Resource,
                        "invalidate requires clean unpinned line",
                    )
                    .into());
                }
                out.cache_effects.push(IssueEffect::ReplaceTag {
                    set,
                    way,
                    action: i.opcode,
                });
            }
        }
        ScFill | ScFlush => {
            let Descriptor::Dma { tag, .. } = i.descriptor else {
                unreachable!()
            };
            let mut leases = Vec::new();
            let mut backing = |raw, write| -> IssueResult<dma::Address> {
                let addr = address(raw, config.line)?;
                if matches!(addr.space, AddressSpace::Local(_)) {
                    let lease = addr.lease(config.line, write);
                    fabric::grant_remote(e, raw, &lease)?;
                    leases.push(lease);
                }
                Ok(addr)
            };
            let mut work = Transaction {
                line: config.line,
                written: 0,
                dirty: vec![],
                fill: None,
            };
            let local = |set, way| dma::Address {
                space: AddressSpace::Local(core),
                offset: config.offset(set, way),
            };
            if i.opcode == ScFill {
                let from = backing(line_base, false)?;
                if hit.is_none() {
                    let way = config.victim(set).ok_or_else(|| {
                        Fault::new(Cause::Resource, "cache set has no unpinned victim")
                    })?;
                    let to = local(set, way);
                    if let Some(line) = &tagset.ways[way]
                        && line.dirty
                    {
                        work.dirty
                            .push((set, way, to, backing(line.address, true)?));
                    }
                    work.fill = Some(Fill {
                        set,
                        way,
                        backing: line_base,
                        from,
                        to,
                        data: None,
                    });
                }
            } else {
                for set in sets {
                    for way in 0..config.ways {
                        if let Some(line) = &config.sets[set].ways[way]
                            && line.dirty
                        {
                            work.dirty.push((
                                set,
                                way,
                                local(set, way),
                                backing(line.address, true)?,
                            ));
                        }
                    }
                }
            }
            let target = if work.total() > 0 {
                fabric::Target::Cache(work)
            } else {
                fabric::Target::Empty
            };
            leases.push(lease);
            fabric::submit(i, e, out, (TagKind::Dma, tag), vec![raw], leases, target)?;
        }
        _ => unreachable!("cache dispatch"),
    }
    Ok(())
}

fn configure(i: &Instruction, e: &Issue<'_>, out: &mut IssuePacket) -> IssueResult<()> {
    e.quiet()?;
    if let Some(c) = &e.context.cache
        && (c.dirty()
            || c.sets
                .iter()
                .any(|s| s.busy_until > e.state.cycle || s.ways.iter().flatten().any(|l| l.pinned)))
    {
        return Err(Fault::new(
            Cause::Resource,
            "configuration requires clean idle unpinned cache",
        )
        .into());
    }
    let base = control::clean(e.scalar(i.ra)?)?;
    let raw = control::clean(e.scalar(i.rb)?)?;
    if base == 0 && raw == 0 {
        out.cache_effects.push(IssueEffect::Configure(None));
        return Ok(());
    }
    let log_line = raw & 15;
    let log_sets = (raw >> 4) & 15;
    if raw >> 12 != 0 || raw & 2048 == 0 || !(6..=10).contains(&log_line) || log_sets > 11 {
        return Err(Fault::new(Cause::Illegal, "invalid cache geometry or reserved bits").into());
    }
    let line = 1 << log_line;
    let sets = 1usize << log_sets;
    let ways = ((raw >> 8) & 3) as usize + 1;
    let bytes = line * (sets * ways) as u64;
    if !base.is_multiple_of(line) || sets * ways > usize::from(e.state.profile().cache_entries) {
        return Err(Fault::new(Cause::Illegal, "invalid cache alignment or capacity").into());
    }
    if !e
        .state
        .installed
        .image(e.id.core)
        .unwrap()
        .deployment()
        .ranges()
        .iter()
        .any(|r| {
            r.context == e.id && r.kind == RangeKind::Cache && r.base == base && r.bytes >= bytes
        })
    {
        return Err(Fault::new(
            Cause::Resource,
            "cache configuration lacks a matching local reservation",
        )
        .into());
    }
    let set = Set {
        ways: vec![None; ways],
        order: (0..ways).collect(),
        rr: 0,
        busy_until: e.state.cycle + 1,
    };
    out.cache_effects.push(IssueEffect::Configure(Some(Cache {
        base,
        line,
        ways,
        lru: raw & 1024 != 0,
        sets: vec![set; sets],
    })));
    Ok(())
}
