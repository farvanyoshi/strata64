use super::{VerificationResult as Result, domain::WordRange, model::*};
use crate::v1::{
    Bank, Bundle, Descriptor, Format, Instruction, Opcode,
    deployment::{ContextId, Deployment},
    profile::MachineProfile,
};
use std::collections::BTreeSet;
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DynamicCheckKind {
    LocalBoundsAlignment,
    GlobalBoundsAlignment,
    OperandPoison,
    BundleMemoryOverlap,
    TagGeneration,
    WaitDeadlineAndExternalError,
    ReturnMembership,
    PreparedTargetMembership,
    ActIdentityAddressWidth,
    CacheHitMiss,
    DoubleFaultStop,
    ParsingValidity,
    SupervisorAccess,
    IssueValueConstraints,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DynamicCheck {
    pub context: ContextId,
    pub pc: usize,
    pub kind: DynamicCheckKind,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Evidence {
    pub dynamic: BTreeSet<DynamicCheck>,
    pub accesses: Vec<(usize, usize, Footprint)>,
    pub leases: Vec<(usize, Footprint)>,
    pub peak: [[u8; 4]; 7],
}
impl Evidence {
    pub fn merge(&mut self, b: Self) {
        self.dynamic.extend(b.dynamic);
        self.accesses.extend(b.accesses);
        self.leases.extend(b.leases);
        for (a, b) in self.peak.iter_mut().flatten().zip(b.peak.iter().flatten()) {
            *a = (*a).max(*b);
        }
    }
}
pub(crate) struct Environment<'a> {
    pub context: ContextId,
    pub deployment: &'a Deployment,
    pub profile: &'a MachineProfile,
    pub proofs: &'a crate::v1::deployment::ProofInputs,
    pub ownership: Option<&'a [super::state::OwnedObject]>,
}
impl Environment<'_> {
    pub fn check(&self, e: &mut Evidence, pc: usize, kind: DynamicCheckKind) {
        e.dynamic.insert(DynamicCheck {
            context: self.context,
            pc,
            kind,
        });
    }
    pub fn local(&self, value: &Value, offset: i64, bytes: u64, write: bool) -> Option<Footprint> {
        if bytes == 0 {
            return Some(Footprint {
                space: Space::Local(self.context.core),
                starts: WordRange::constant(0),
                bytes: 0,
                write,
                affine: None,
            });
        }
        if bytes > self.profile.local_bytes {
            return None;
        }
        let lo = (value.range.min() as i128 + offset as i128).max(0);
        let hi = (value.range.max() as i128 + offset as i128)
            .min((self.profile.local_bytes - bytes) as i128);
        if lo > hi {
            return None;
        }
        // Clipping may change the congruence anchor. Reconstruct from an intersection of the source.
        let source_min = (lo - offset as i128).max(0) as u64;
        let source_max = (hi - offset as i128).min(u64::MAX as i128) as u64;
        let source = value.range.intersect(source_min, source_max)?;
        let starts = WordRange::new(
            (source.min() as i128 + offset as i128) as u64,
            (source.max() as i128 + offset as i128) as u64,
            source.stride(),
        )
        .unwrap();
        Some(Footprint {
            space: Space::Local(self.context.core),
            starts,
            bytes,
            write,
            affine: value.affine.map(|a| Affine {
                offset: a.offset + offset as i128,
                ..a
            }),
        })
    }
    pub fn global(&self, value: &Value, bytes: u64, write: bool) -> Result<Vec<Footprint>> {
        if bytes == 0 {
            return Ok(vec![]);
        }
        let mut out = vec![];
        for (space, base, size) in [
            (Space::Dram, 0, self.profile.dram_bytes),
            (Space::Shared, 1u64 << 60, self.profile.shared_bytes),
        ] {
            if bytes <= size
                && let Some(r) = value.range.intersect(base, base + size - bytes)
            {
                out.push(Footprint {
                    space,
                    starts: WordRange::new(r.min() - base, r.max() - base, r.stride()).unwrap(),
                    bytes,
                    write,
                    affine: None,
                });
            }
        }
        // Remote local access is a separate ownership obligation, never silently DRAM.
        if value
            .range
            .intersect(2u64 << 60, (3u64 << 60) - 1)
            .is_some()
        {
            return Err(error(
                "remote ownership",
                "remote-local address needs a checked ownership handoff contract",
                "use DRAM/shared staging; remote grants are not yet representable by the builtin proof domain",
            ));
        }
        Ok(out)
    }
    pub fn lease_safe(&self, f: &Footprint, s: &BankFacts) -> Result<()> {
        for r in s.resources.tags.iter().chain(&s.resources.dma).flatten() {
            for held in &r.leases {
                if f.conflicts(held) {
                    return Err(error(
                        "DMA lease",
                        "access may conflict with a live read/write lease",
                        "consume the owning tag or prove byte-range disjointness",
                    ));
                }
            }
        }
        for held in &s.resources.commit {
            if !f.disjoint(held) {
                return Err(error(
                    "commit lease",
                    "access may observe an unpublished store epoch",
                    "wait for all 16 commit cycles or use a disjoint object",
                ));
            }
        }
        Ok(())
    }
    pub fn owned(&self, f: &Footprint, s: &BankFacts, raw: bool) -> Result<()> {
        if let Some(objects) = self.ownership {
            if let Space::Local(core) = f.space
                && !f.empty()
                && !objects.iter().any(|o| {
                    o.core == core
                        && o.state == super::state::Ownership::Owned(self.context)
                        && (s.handler == (o.kind == crate::v1::deployment::RangeKind::Trap))
                        && f.starts.min() >= o.base
                        && f.starts.max() as u128 + f.bytes as u128
                            <= o.base as u128 + o.bytes as u128
                })
            {
                return Err(error(
                    "deployment ownership",
                    "possible successful access has unknown, transferring or another context's ownership",
                    "establish a checked ownership transition before access",
                ));
            }
            if raw
                && !s.handler
                && let Some(c) = &s.resources.cache
                && f.space == Space::Local(self.context.core)
                && !f.empty()
                && f.starts.min() < c.end()
                && (c.base as u128) < f.starts.max() as u128 + f.bytes as u128
            {
                return Err(error(
                    "cache reservation",
                    "raw access may alias configured cache data",
                    "use cache operations or reconfigure at a clean quiet point",
                ));
            }
            Ok(())
        } else {
            local_ownership(
                f,
                self.context,
                s.handler,
                self.deployment,
                if raw {
                    s.resources.cache.as_ref()
                } else {
                    None
                },
            )
        }
    }
}
fn amount(v: &Value) -> Result<u64> {
    v.range.singleton().ok_or_else(|| {
        error(
            "DMA geometry",
            "transfer count/size is not a checked constant",
            "bound the transfer with a supported affine proof or use fixed-size chunks",
        )
    })
}
fn put_request(
    s: &mut BankFacts,
    dma: bool,
    tag: u8,
    mut r: Request,
    e: &mut Evidence,
    pc: usize,
) -> Result<()> {
    let order = s
        .resources
        .tags
        .iter()
        .chain(&s.resources.dma)
        .flatten()
        .map(|r| r.order)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| {
            error(
                "request order",
                "order capacity exhausted",
                "canonicalize live requests",
            )
        })?;
    r.order = order;
    let table = if dma {
        &mut s.resources.dma[..]
    } else {
        &mut s.resources.tags[..]
    };
    if table[tag as usize].is_some() {
        return Err(error(
            "tag lifetime",
            "tag reused before successful consuming wait/discard",
            "wait for this exact tag generation before reuse",
        ));
    }
    for f in &r.leases {
        e.leases.push((pc, f.clone()));
    }
    table[tag as usize] = Some(r);
    Ok(())
}
pub(crate) fn footprints(
    i: &Instruction,
    s: &BankFacts,
    env: &Environment<'_>,
    e: &mut Evidence,
    pc: usize,
) -> Result<Option<Vec<Footprint>>> {
    use Opcode::*;
    let spec = i.opcode.spec();
    if matches!(spec.format, Format::Mem | Format::Vmem) {
        env.check(e, pc, DynamicCheckKind::LocalBoundsAlignment);
        env.check(e, pc, DynamicCheckKind::OperandPoison);
        let Descriptor::Memory(m) = i.descriptor else {
            unreachable!()
        };
        let write = spec.name.starts_with("st.") || i.opcode == Vst;
        let f = env.local(s.r(i.ra), m.offset, spec.width as u64, write);
        if f.is_none() && matches!(i.opcode, LdS | LdSa) {
            return Ok(Some(vec![]));
        }
        return Ok(f.map(|f| vec![f]));
    }
    if i.opcode == Vgather {
        env.check(e, pc, DynamicCheckKind::LocalBoundsAlignment);
        env.check(e, pc, DynamicCheckKind::OperandPoison);
        let mut addr = s.r(i.ra).clone();
        let offsets = &s.registers.vector[s.physical(Bank::Vector, i.rb).index as usize];
        // Per-lane offsets are unsigned32; TOP vector values cover all eight lanes.
        let offsets = offsets
            .range
            .intersect(0, u32::MAX as u64)
            .unwrap_or(WordRange::new(0, u32::MAX as u64, 1).unwrap());
        let max = addr.range.max() as u128 + offsets.max() as u128;
        addr.range = if max <= u64::MAX as u128 {
            WordRange::new(addr.range.min() + offsets.min(), max as u64, 1).unwrap()
        } else {
            WordRange::TOP
        };
        addr.affine = None;
        return Ok(env.local(&addr, 0, 4, false).map(|f| vec![f]));
    }
    Ok(Some(vec![]))
}
pub(crate) fn memory_effects(
    i: &Instruction,
    b: &Bundle,
    before: &BankFacts,
    after: &mut BankFacts,
    env: &Environment<'_>,
    e: &mut Evidence,
) -> Result<bool> {
    use Opcode::*;
    let pc = b.pc;
    let Some(fs) = footprints(i, before, env, e, pc)? else {
        return Ok(false);
    };
    for f in &fs {
        env.owned(f, before, true)?;
        env.lease_safe(f, before)?;
        e.accesses.push((pc, i.syllable, f.clone()));
        if f.write {
            if i.opcode == StS {
                after.resources.stores.push(f.clone());
                if after.resources.stores.len() > env.profile.ssb_entries as usize {
                    return Err(error(
                        "SSB capacity",
                        "more than 16 buffered stores",
                        "commit/abort before appending another entry",
                    ));
                }
            }
            // Immediate invalidation is conservative for latency-one stores.
            after.invalidate(f);
        }
    }
    match i.opcode {
        LdgAsync | Stg | AmoAdd | AmoCas | AmoSwap | MboxSend => {
            env.check(e, pc, DynamicCheckKind::OperandPoison);
            env.check(e, pc, DynamicCheckKind::TagGeneration);
            let mut leases = vec![];
            if i.opcode == MboxSend
                && before.r(i.ra).range.min() >= (env.profile.cores() as u64) * 4
            {
                return Ok(false);
            }
            if i.opcode != MboxSend {
                env.check(e, pc, DynamicCheckKind::GlobalBoundsAlignment);
                let fs = env.global(before.r(i.ra), 8, i.opcode != LdgAsync)?;
                if fs.is_empty() {
                    return Ok(false);
                }
                leases.extend(
                    fs.into_iter()
                        .filter(|f| matches!(f.space, Space::Local(_))),
                );
            }
            put_request(
                after,
                false,
                i.rd,
                Request {
                    leases,
                    bytes: 8,
                    status: super::request::RequestStatus::PENDING,
                    eligible: false,
                    operands: vec![before.r(i.ra).clone(), before.r(i.rb).clone()],
                    identity: None,
                    site: pc,
                    operation: i.opcode,
                    progress: super::request::Progress::initial(matches!(
                        i.opcode,
                        Opcode::DmaGather | Opcode::DmaScatter
                    )),
                    action: TagAction::Ordinary,
                    order: 0,
                },
                e,
                pc,
            )?;
        }
        DmaGet | DmaPut | DmaCopy | DmaGet2d | DmaGather | DmaScatter | Ifetch => {
            if i.opcode == Ifetch {
                return Err(error(
                    "executable staging",
                    "inactive instruction-region ownership is not present in this image contract",
                    "stage through a separately verified installer; ifetch cannot grant execution",
                ));
            }
            env.check(e, pc, DynamicCheckKind::OperandPoison);
            env.check(e, pc, DynamicCheckKind::TagGeneration);
            let Descriptor::Dma {
                tag,
                row_bytes,
                stride,
            } = i.descriptor
            else {
                unreachable!()
            };
            let count = amount(before.r(i.rb))?;
            let block = if count == 0 {
                0
            } else if let Some(r) = row_bytes {
                amount(before.r(r))?
            } else {
                1
            };
            let total = count.checked_mul(block).ok_or_else(|| {
                error(
                    "DMA geometry",
                    "count times block bytes overflows",
                    "reduce or prove the transfer endpoints",
                )
            })?;
            if total > env.profile.max_dma_bytes {
                return Err(error(
                    "DMA geometry",
                    "transfer exceeds profile byte limit",
                    "split into bounded transfers",
                ));
            }
            let mut leases = vec![];
            if total != 0 {
                env.check(e, pc, DynamicCheckKind::GlobalBoundsAlignment);
                env.check(e, pc, DynamicCheckKind::LocalBoundsAlignment);
                let local = match i.opcode {
                    DmaGet | DmaGet2d | DmaGather | DmaScatter => {
                        Some((i.rd, i.opcode != DmaScatter))
                    }
                    DmaPut => Some((i.ra, false)),
                    _ => None,
                };
                if let Some((r, w)) = local {
                    let Some(f) = env.local(before.r(r), 0, total, w) else {
                        return Ok(false);
                    };
                    env.owned(&f, before, true)?;
                    env.lease_safe(&f, before)?;
                    leases.push(f);
                }
                if matches!(i.opcode, DmaGather | DmaScatter) {
                    let bytes = count.checked_mul(8).ok_or_else(|| {
                        error(
                            "DMA list",
                            "address-list byte range overflows",
                            "reduce the list count",
                        )
                    })?;
                    let Some(f) = env.local(before.r(i.ra), 0, bytes, false) else {
                        return Ok(false);
                    };
                    env.owned(&f, before, true)?;
                    env.lease_safe(&f, before)?;
                    leases.push(f);
                    // List contents are checked by the engine; they are not proof facts supplied by the host.
                } else if i.opcode == DmaGet2d {
                    let stride = amount(before.r(stride.unwrap()))? as i64;
                    let source = before.r(i.ra).range.singleton().ok_or_else(|| {
                        error(
                            "DMA 2D endpoints",
                            "strided source address is not known",
                            "establish a source range before starting 2D DMA",
                        )
                    })?;
                    let last = source as i128 + (count - 1) as i128 * stride as i128;
                    if !(0..=u64::MAX as i128).contains(&last) {
                        return Err(error(
                            "DMA 2D endpoints",
                            "signed row stride crosses address-space bounds",
                            "adjust the first row/count/stride",
                        ));
                    }
                    let low = source.min(last as u64);
                    let high = source.max(last as u64);
                    let end = (high as u128 + block as u128)
                        .checked_sub(low as u128)
                        .unwrap();
                    if end > u64::MAX as u128
                        || env
                            .global(&Value::constant(low), end as u64, false)?
                            .is_empty()
                    {
                        return Ok(false);
                    }
                    if low >> 60 != high >> 60 {
                        return Err(error(
                            "DMA 2D endpoints",
                            "rows cross a global region boundary",
                            "keep every row in one declared region",
                        ));
                    }
                } else {
                    let src = if i.opcode == DmaPut { i.rd } else { i.ra };
                    if env
                        .global(before.r(src), total, i.opcode == DmaPut)?
                        .is_empty()
                    {
                        return Ok(false);
                    }
                    if i.opcode == DmaCopy && env.global(before.r(i.rd), total, true)?.is_empty() {
                        return Ok(false);
                    }
                }
                for (n, a) in leases.iter().enumerate() {
                    for b in &leases[n + 1..] {
                        if a.conflicts(b) {
                            return Err(error(
                                "DMA list/payload",
                                "same command has overlapping writable local ranges",
                                "place the address list and payload in disjoint ranges",
                            ));
                        }
                    }
                }
            }
            put_request(
                after,
                true,
                tag,
                Request {
                    leases,
                    bytes: total,
                    status: super::request::RequestStatus::PENDING,
                    eligible: false,
                    operands: vec![before.r(i.ra).clone(), before.r(i.rb).clone()],
                    identity: None,
                    site: pc,
                    operation: i.opcode,
                    progress: super::request::Progress::initial(matches!(
                        i.opcode,
                        Opcode::DmaGather | Opcode::DmaScatter
                    )),
                    action: TagAction::Ordinary,
                    order: 0,
                },
                e,
                pc,
            )?;
        }
        LdgWait | DmaWait => {
            let (dma, k) = if i.opcode == DmaWait {
                (true, i.rd)
            } else {
                (false, i.ra)
            };
            env.check(e, pc, DynamicCheckKind::WaitDeadlineAndExternalError);
            env.check(e, pc, DynamicCheckKind::TagGeneration);
            consume_request(after, dma, k)?;
        }
        Fence => {
            env.check(e, pc, DynamicCheckKind::WaitDeadlineAndExternalError);
            // Completion is deliberately NOT consumption/publication or lease release.
            for r in after
                .resources
                .tags
                .iter_mut()
                .chain(&mut after.resources.dma)
                .flatten()
            {
                r.status = super::request::RequestStatus::SUCCESS;
            }
        }
        MboxRecv => env.check(e, pc, DynamicCheckKind::WaitDeadlineAndExternalError),
        Scommit => {
            after.resources.commit = std::mem::take(&mut after.resources.stores);
            after.resources.commit_remaining = env.profile.commit_cycles;
            for f in &after.resources.commit {
                e.leases.push((pc, f.clone()));
            }
        }
        Sabort => after.resources.stores.clear(),
        ScCfg => configure(i, before, after, env)?,
        ScLdw | ScLdd | ScStw | ScStd | ScFill | ScFlush | ScPin | ScUnpin | ScInv => {
            cache_effects(i, b, before, after, env, e)?
        }
        TagCancel => {
            return Err(error(
                "tag cancellation",
                "discard needs a suspended completed/error-tag contract",
                "perform cancellation through a verified handler/resume contract",
            ));
        }
        _ => {}
    }
    Ok(true)
}
fn configure(
    i: &Instruction,
    before: &BankFacts,
    after: &mut BankFacts,
    env: &Environment<'_>,
) -> Result<()> {
    if !before.quiet() {
        return Err(error(
            "cache reconfiguration",
            "configuration is not at a closed-resource quiet point",
            "consume tags and wait for writes/commit",
        ));
    }
    if before
        .resources
        .cache
        .as_ref()
        .is_some_and(|c| !c.pinned.is_empty() || !c.dirty.is_empty() || !c.busy.is_empty())
    {
        return Err(error(
            "cache reconfiguration",
            "old cache may be dirty, pinned or leased",
            "flush, wait and unpin before reconfiguring",
        ));
    }
    let base = amount(before.r(i.ra))?;
    let cfg = amount(before.r(i.rb))?;
    if cfg >> 12 != 0 {
        return Err(error(
            "cache configuration",
            "reserved configuration bits set",
            "use the documented packed geometry",
        ));
    }
    if cfg & (1 << 11) == 0 {
        if cfg != 0 || base != 0 {
            return Err(error(
                "cache configuration",
                "invalid disable value",
                "use base=0/configuration=0",
            ));
        }
        after.resources.cache = None;
        return Ok(());
    }
    let logline = (cfg & 15) as u8;
    let logsets = ((cfg >> 4) & 15) as u8;
    let ways = ((cfg >> 8) & 3) as u8 + 1;
    if !(6..=10).contains(&logline) || logsets > 11 {
        return Err(error(
            "cache geometry",
            "unsupported line or set size",
            "use line log2 6..10 and set log2 0..11",
        ));
    }
    let line = 1u64 << logline;
    let sets = 1u16 << logsets;
    let bytes = line * sets as u64 * ways as u64;
    if sets as u64 * ways as u64 > env.profile.cache_entries as u64
        || !base.is_multiple_of(line)
        || base
            .checked_add(bytes)
            .is_none_or(|end| end > env.profile.local_bytes)
    {
        return Err(error(
            "cache geometry",
            "tag/data capacity or alignment violated",
            "choose geometry within the profile and reserved cache range",
        ));
    }
    let reserved = env.deployment.ranges().iter().any(|r| {
        r.context == env.context
            && r.kind == crate::v1::deployment::RangeKind::Cache
            && r.base == base
            && r.bytes >= bytes
    });
    if !reserved {
        return Err(error(
            "cache ownership",
            "geometry is not covered by a reserved cache range",
            "declare a disjoint cache range in the deployment",
        ));
    }
    after.resources.cache = Some(Cache {
        base,
        line,
        sets,
        ways,
        resident: BTreeSet::new(),
        pinned: BTreeSet::new(),
        dirty: BTreeSet::new(),
        busy: Default::default(),
    });
    Ok(())
}
fn sets_for(c: &Cache, address: WordRange) -> BTreeSet<u16> {
    let first = address.min() / c.line;
    let last = address.max() / c.line;
    if last - first >= c.sets as u64 {
        return (0..c.sets).collect();
    }
    (first..=last).map(|line| c.set(line)).collect()
}
fn cache_effects(
    i: &Instruction,
    b: &Bundle,
    before: &BankFacts,
    after: &mut BankFacts,
    env: &Environment<'_>,
    e: &mut Evidence,
) -> Result<()> {
    use Opcode::*;
    let c = before.resources.cache.as_ref().ok_or_else(|| {
        error(
            "cache state",
            "cache operation while disabled",
            "configure and reserve cache data first",
        )
    })?;
    let all = i.opcode == ScFlush;
    let address = before.r(i.ra);
    let sets = if all {
        (0..c.sets).collect()
    } else {
        sets_for(c, address.range)
    };
    for set in &sets {
        if c.busy.contains_key(set)
            || after
                .resources
                .cache
                .as_ref()
                .unwrap()
                .busy
                .contains_key(set)
        {
            return Err(error(
                "cache set reservation",
                "lookup/control overlaps a four-cycle or tag-held reservation",
                "separate possible same-set operations, including both M slots",
            ));
        }
    }
    env.check(e, b.pc, DynamicCheckKind::OperandPoison);
    env.check(e, b.pc, DynamicCheckKind::GlobalBoundsAlignment);
    let line = address.range.singleton().map(|a| a / c.line);
    let lookup = matches!(i.opcode, ScLdw | ScLdd | ScStw | ScStd);
    let write = matches!(i.opcode, ScStw | ScStd);
    if lookup {
        env.check(e, b.pc, DynamicCheckKind::CacheHitMiss);
        for set in &sets {
            let f = Footprint {
                space: Space::Local(env.context.core),
                starts: WordRange::constant(c.base + *set as u64 * c.ways as u64 * c.line),
                bytes: c.ways as u64 * c.line,
                write,
                affine: None,
            };
            env.lease_safe(&f, before)?;
            e.accesses.push((b.pc, i.syllable, f.clone()));
            if write {
                after.invalidate(&f);
            }
        }
        let c = after.resources.cache.as_mut().unwrap();
        for set in sets {
            c.busy.insert(set, 4);
            if write {
                c.dirty.insert(set);
            }
        }
        return Ok(());
    }
    match i.opcode {
        ScFill | ScFlush => {
            if i.opcode == ScFill {
                for set in &sets {
                    if c.pinned.iter().filter(|p| c.set(**p) == *set).count() >= c.ways as usize
                        && !line.is_some_and(|l| c.resident.contains(&l))
                    {
                        return Err(error(
                            "cache victim",
                            "all possible victims may be pinned",
                            "unpin or use a different set",
                        ));
                    }
                }
            }
            let mut leases = vec![];
            for set in &sets {
                let f = Footprint {
                    space: Space::Local(env.context.core),
                    starts: WordRange::constant(c.base + *set as u64 * c.ways as u64 * c.line),
                    bytes: c.ways as u64 * c.line,
                    write: i.opcode == ScFill,
                    affine: None,
                };
                env.lease_safe(&f, before)?;
                leases.push(f);
            }
            let Descriptor::Dma { tag, .. } = i.descriptor else {
                unreachable!()
            };
            let bytes = if all { c.end() - c.base } else { c.line };
            put_request(
                after,
                true,
                tag,
                Request {
                    leases,
                    bytes,
                    status: super::request::RequestStatus::PENDING,
                    eligible: false,
                    operands: vec![before.r(i.ra).clone(), before.r(i.rb).clone()],
                    identity: None,
                    site: b.pc,
                    operation: i.opcode,
                    progress: super::request::Progress::initial(matches!(
                        i.opcode,
                        Opcode::DmaGather | Opcode::DmaScatter
                    )),
                    order: 0,
                    action: if all {
                        TagAction::Flush
                    } else {
                        TagAction::Fill {
                            line,
                            sets: sets.clone(),
                        }
                    },
                },
                e,
                b.pc,
            )?;
            let c = after.resources.cache.as_mut().unwrap();
            for set in &sets {
                c.busy.insert(*set, 255);
            }
        }
        ScPin => {
            let line = line.ok_or_else(|| {
                error(
                    "cache pin",
                    "resident identity is not proven",
                    "fill and consume a known line before pinning",
                )
            })?;
            if !c.resident.contains(&line)
                || c.pinned
                    .iter()
                    .any(|p| c.set(*p) == c.set(line) && *p != line)
            {
                return Err(error(
                    "cache pin",
                    "line may be absent or another way pinned",
                    "establish residency and unpin the old line",
                ));
            }
            after.resources.cache.as_mut().unwrap().pinned.insert(line);
        }
        ScUnpin => {
            if let Some(line) = line {
                after.resources.cache.as_mut().unwrap().pinned.remove(&line);
            } /* unknown unpin cannot establish that any pin was removed */
        }
        ScInv => {
            if sets
                .iter()
                .any(|set| c.dirty.contains(set) || c.pinned.iter().any(|p| c.set(*p) == *set))
            {
                return Err(error(
                    "cache invalidate",
                    "candidate may be dirty or pinned",
                    "flush/wait and unpin before invalidation",
                ));
            }
            let c = after.resources.cache.as_mut().unwrap();
            if let Some(line) = line {
                c.resident.remove(&line);
            } else {
                let sets_count = c.sets as u64;
                c.resident
                    .retain(|line| !sets.contains(&((*line % sets_count) as u16)));
            }
        }
        _ => unreachable!(),
    }
    if !matches!(i.opcode, ScFill | ScFlush) {
        let c = after.resources.cache.as_mut().unwrap();
        for set in sets {
            c.busy.insert(set, 1);
        }
    }
    Ok(())
}

pub(crate) fn consume_request(bank: &mut BankFacts, dma: bool, k: u8) -> Result<Vec<Footprint>> {
    let table = if dma {
        &mut bank.resources.dma[..]
    } else {
        &mut bank.resources.tags[..]
    };
    let request = table[k as usize].take().ok_or_else(|| {
        error(
            "wait lifetime",
            "wait names a free tag",
            "reserve the matching request first",
        )
    })?;
    let writes = request.leases.iter().filter(|f| f.write).cloned().collect();
    for f in &request.leases {
        if f.write {
            bank.invalidate(f);
        }
    }
    match request.action {
        TagAction::Fill { line, sets } => {
            let c = bank.resources.cache.as_mut().unwrap();
            for set in &sets {
                c.busy.remove(set);
            }
            if let Some(line) = line {
                let set = c.set(line);
                let sets_count = c.sets as u64;
                let pinned = c.pinned.clone();
                c.resident
                    .retain(|old| (*old % sets_count) as u16 != set || pinned.contains(old));
                c.resident.insert(line);
                // Dirty victim choice is not inferred: only confirmed flush can clear its summary.
            }
        }
        TagAction::Flush => {
            let c = bank.resources.cache.as_mut().unwrap();
            c.busy.clear();
            c.dirty.clear();
        }
        _ => {}
    }
    Ok(writes)
}

pub(crate) fn discard_request(bank: &mut BankFacts, dma: bool, k: u8) -> Result<()> {
    let table = if dma {
        &mut bank.resources.dma[..]
    } else {
        &mut bank.resources.tags[..]
    };
    let r = table
        .get(k as usize)
        .and_then(Option::as_ref)
        .ok_or_else(|| {
            error(
                "tag cancellation",
                "tag is free",
                "cancel a completed/error allocation",
            )
        })?;
    if r.status.may_pending() {
        return Err(error(
            "tag cancellation",
            "request may still be pending",
            "establish external completion/error before discard",
        ));
    }
    let r = table[k as usize].take().unwrap();
    if let Some(cache) = &mut bank.resources.cache {
        match r.action {
            TagAction::Fill { sets, .. } => {
                for set in sets {
                    cache.busy.remove(&set);
                }
            }
            TagAction::Flush => cache.busy.clear(),
            _ => {}
        }
    }
    Ok(())
}
