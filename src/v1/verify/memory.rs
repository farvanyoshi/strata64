use super::{VerificationResult as Result, domain::WordRange, model::*};
use crate::v1::{
    Access, Bank, Bundle, Descriptor, Instruction, Opcode,
    deployment::{ContextId, Deployment},
    profile::MachineProfile,
};
use std::collections::{BTreeMap, BTreeSet};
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
    ResumeContract,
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
    pub code_regions: Option<&'a [crate::v1::image::Region]>,
    pub local_words: Option<&'a BTreeMap<u64, u64>>,
    pub ownership: Option<&'a [super::state::OwnedObject]>,
    /// Common control values from before issue. Guarded scalar transfer owns
    /// publication; the kernel must never overwrite a possibly inactive result.
    pub control_reads: Option<&'a BTreeMap<u8, Value>>,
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
        self.global_aligned(value, bytes, 1, write)
    }
    fn global_aligned(
        &self,
        value: &Value,
        bytes: u64,
        alignment: u64,
        write: bool,
    ) -> Result<Vec<Footprint>> {
        if bytes == 0 {
            return Ok(vec![]);
        }
        let mut out = vec![];
        for (space, base, size) in [
            (Space::Dram, 0, self.profile.dram_bytes),
            (Space::Shared, 1u64 << 60, self.profile.shared_bytes),
        ] {
            if let Some(r) = global_starts(value.range, base, size, bytes, alignment) {
                out.push(Footprint {
                    space,
                    starts: WordRange::new(r.min() - base, r.max() - base, r.stride()).unwrap(),
                    bytes,
                    write,
                    affine: None,
                });
            }
        }
        for core in 0..self.profile.cores() {
            for thread in 0..4 {
                let base = (2u64 << 60) | ((core as u64) << 48) | ((thread as u64) << 46);
                if let Some(r) = global_starts(
                    value.range,
                    base,
                    self.profile.local_bytes,
                    bytes,
                    alignment,
                ) {
                    let f = Footprint {
                        space: Space::Local(core),
                        starts: WordRange::new(r.min() - base, r.max() - base, r.stride()).unwrap(),
                        bytes,
                        write,
                        affine: None,
                    };
                    if thread != self.context.thread
                        || self.ownership.is_none_or(|objects| {
                            !objects.iter().any(|o| {
                                o.core == core
                                    && o.kind == crate::v1::deployment::RangeKind::Owned
                                    && o.state.holder() == Some(self.context)
                                    && f.starts.min() >= o.base
                                    && f.starts.max() as u128 + bytes as u128
                                        <= o.base as u128 + o.bytes as u128
                            })
                        })
                    {
                        return Err(error(
                            "remote ownership",
                            "possible remote access does not name the checked current holder of a complete owned range",
                            "receive the generation-bound release and encode the receiver thread in the pointer",
                        ));
                    }
                    out.push(f);
                }
            }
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
                        && o.state.holder() == Some(self.context)
                        && (s.handler == (o.kind == crate::v1::deployment::RangeKind::Trap))
                        && f.starts.min() >= o.base
                        && f.starts.max() as u128 + f.bytes as u128
                            <= o.base as u128 + o.bytes as u128
                })
            {
                return Err(error(
                    "deployment ownership",
                    &format!(
                        "possible successful access at {:#x}..={:#x} (width {}) has unknown, transferring or another context's ownership",
                        f.starts.min(),
                        f.starts.max(),
                        f.bytes,
                    ),
                    "establish a checked ownership transition before access",
                ));
            }
            if let Space::Local(core) = f.space
                && let Some(c) = &s.resources.cache
            {
                for o in objects.iter().filter(|o|o.core==core && matches!(o.state,super::state::Ownership::Acquired {to,..} if to==self.context) && !f.empty() && f.starts.min()<o.base+o.bytes && (o.base as u128)<f.starts.max() as u128+f.bytes as u128) {
                    let start=super::ownership::pointer(o,self.context);
                    for line in start/c.line..=(start+o.bytes-1)/c.line {
                        if !c.excludes(line) && !c.fresh.contains(&line) {
                            return Err(error("cache ownership freshness","acquired object may have a stale cached copy","flush dirty copies, unpin and invalidate before accessing the received object"));
                        }
                    }
                }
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
/// Enclose every row of a positive-size 2D transfer. The signed stride range
/// must stay within one signed half of the word range. The same
/// packed local footprint applies to every stride in this envelope.
pub(super) fn strided_envelope(
    source: u64,
    rows: u64,
    width: u64,
    stride: WordRange,
) -> Option<(u64, u64)> {
    let (min_stride, max_stride) = stride.signed()?;
    let intervals = rows.checked_sub(1)? as i128;
    let lo = u64::try_from(source as i128 + intervals * min_stride.min(0) as i128).ok()?;
    let hi = u64::try_from(source as i128 + intervals * max_stride.max(0) as i128).ok()?;
    Some((lo, (hi - lo).checked_add(width)?))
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
/// A command's internally ordered accesses reserve one conservative physical
/// envelope. This does not weaken checks against other allocations or issue.
fn coalesce(fs: &mut Vec<Footprint>) {
    let mut joined: BTreeMap<Space, Footprint> = BTreeMap::new();
    for f in fs.drain(..) {
        joined
            .entry(f.space)
            .and_modify(|a| {
                let lo = a.starts.min().min(f.starts.min());
                let end = (a.starts.max() as u128 + a.bytes as u128)
                    .max(f.starts.max() as u128 + f.bytes as u128);
                a.starts = WordRange::constant(lo);
                a.bytes = (end - lo as u128) as u64;
                a.write |= f.write;
                a.affine = None;
            })
            .or_insert(f);
    }
    fs.extend(joined.into_values());
}
/// The first two slots preserve route/source and data/count conventions. Extras
/// are the remaining decoded scalar reads in register order, including rd and
/// extension-named operands. Reserved fields capture constant r0, not GP data.
pub(crate) fn capture_registers(i: &Instruction) -> Vec<u8> {
    let sources: BTreeSet<_> = i
        .accesses()
        .into_iter()
        .filter_map(|a| match a {
            Access::Read(r) if r.bank == Bank::Scalar => Some(r.index),
            _ => None,
        })
        .collect();
    let mut registers = vec![
        if sources.contains(&i.ra) { i.ra } else { 0 },
        if sources.contains(&i.rb) { i.rb } else { 0 },
    ];
    let extras: Vec<_> = sources
        .into_iter()
        .filter(|r| !registers.contains(r))
        .collect();
    registers.extend(extras);
    registers
}
fn capture(i: &Instruction, s: &BankFacts) -> Vec<Value> {
    capture_registers(i)
        .into_iter()
        .map(|r| Value {
            poison: false,
            ..s.r(r).clone()
        })
        .collect()
}
fn byte_product(count: WordRange, block: WordRange, maximum: u64) -> Result<WordRange> {
    let max = count.max().checked_mul(block.max()).ok_or_else(|| {
        error(
            "DMA geometry",
            "count times block bytes may overflow",
            "bound both operands before issuing DMA",
        )
    })?;
    if max > maximum {
        return Err(error(
            "DMA geometry",
            "possible transfer exceeds profile byte limit",
            "refine the count/block ranges or split into bounded transfers",
        ));
    }
    Ok(WordRange::new(count.min() * block.min(), max, 1).unwrap())
}
fn variable_local(
    env: &Environment<'_>,
    value: &Value,
    extent: WordRange,
    write: bool,
) -> Result<Option<Footprint>> {
    // Clipping a variable transfer using only its maximum would erase successful
    // shorter transfers near the boundary. Reject unsupported envelopes instead.
    if extent.singleton().is_none()
        && value
            .range
            .max()
            .checked_add(extent.max())
            .is_none_or(|end| end > env.profile.local_bytes)
    {
        return Err(error(
            "DMA variable endpoint",
            "maximum local envelope is not proven in bounds; shorter transfers may still succeed",
            "refine the address/size ranges or split the boundary case",
        ));
    }
    Ok(env.local(value, 0, extent.max(), write))
}
fn variable_global(
    env: &Environment<'_>,
    value: &Value,
    extent: WordRange,
    write: bool,
) -> Result<Vec<Footprint>> {
    if extent.singleton().is_none() {
        let fits = [
            (0, env.profile.dram_bytes),
            (1u64 << 60, env.profile.shared_bytes),
        ]
        .into_iter()
        .chain((0..env.profile.cores()).flat_map(|core| {
            (0..4).map(move |thread| {
                (
                    (2u64 << 60) | ((core as u64) << 48) | ((thread as u64) << 46),
                    env.profile.local_bytes,
                )
            })
        }))
        .any(|(base, size)| {
            value.range.min() >= base
                && value
                    .range
                    .max()
                    .checked_add(extent.max())
                    .is_some_and(|end| end <= base + size)
        });
        if !fits {
            return Err(error(
                "DMA variable endpoint",
                "maximum global envelope lacks a nonwrapping single-region proof",
                "refine the address/size ranges; remote-local DMA also needs a checked ownership grant",
            ));
        }
    }
    env.global(value, extent.max(), write)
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
pub(crate) struct LocalAccess {
    pub footprint: Option<Footprint>,
    pub all_valid: bool,
}

/// Restrict a footprint to aligned starts without discarding its congruence.
/// Instruction widths are at most 32, so one alignment period is bounded.
fn aligned_starts(starts: WordRange, width: u64) -> Option<WordRange> {
    let step = starts.stride();
    let lo = (0..width)
        .map(|n| starts.min() as u128 + n as u128 * step as u128)
        .find(|n| *n <= starts.max() as u128 && n.is_multiple_of(width as u128))?
        as u64;
    let stride = step as u128 * (width / super::domain::gcd(step, width)) as u128;
    Some(if stride > (starts.max() - lo) as u128 {
        WordRange::constant(lo)
    } else {
        WordRange::new(lo, starts.max(), stride as u64).unwrap()
    })
}

fn global_starts(
    range: WordRange,
    base: u64,
    size: u64,
    bytes: u64,
    alignment: u64,
) -> Option<WordRange> {
    let last = base + size.checked_sub(bytes)?;
    aligned_starts(range.intersect(base, last)?, alignment)
}

pub(crate) fn local_access(
    i: &Instruction,
    s: &BankFacts,
    env: &Environment<'_>,
) -> Option<LocalAccess> {
    let mut address = s.r(i.ra).clone();
    let (offset, width, write, high) = if let Descriptor::Memory(m) = i.descriptor {
        let spec = i.opcode.spec();
        (
            m.offset,
            spec.width as u64,
            spec.name.starts_with("st.") || i.opcode == Opcode::Vst,
            address.range.max() as i128 + m.offset as i128,
        )
    } else if i.opcode == Opcode::Vgather {
        let offsets = s.registers.vector[s.physical(Bank::Vector, i.rb).index as usize]
            .range
            .intersect(0, u32::MAX as u64)
            .unwrap_or(WordRange::new(0, u32::MAX as u64, 1).unwrap());
        let high = address.range.max() as i128 + offsets.max() as i128;
        let offset = if let Some(offset) = offsets.singleton() {
            // A repeated lane preserves the base's affine identity.
            offset as i64
        } else {
            let low = address.range.min() as u128 + offsets.min() as u128;
            if low > u64::MAX as u128 {
                return Some(LocalAccess {
                    footprint: None,
                    all_valid: false,
                });
            }
            let base_step = if address.range.singleton().is_some() {
                0
            } else {
                address.range.stride()
            };
            address.range = WordRange::new(
                low as u64,
                high.min(u64::MAX as i128) as u64,
                super::domain::gcd(base_step, offsets.stride()),
            )
            .unwrap();
            address.affine = None;
            0
        };
        (offset, 4, false, high)
    } else {
        return None;
    };
    let low = address.range.min() as i128 + offset as i128;
    let all_valid = low >= 0
        && high + width as i128 <= env.profile.local_bytes as i128
        && (low as u128).is_multiple_of(width as u128)
        && (address.range.singleton().is_some() || address.range.stride().is_multiple_of(width));
    let footprint = env.local(&address, offset, width, write).and_then(|mut f| {
        f.starts = aligned_starts(f.starts, width)?;
        Some(f)
    });
    Some(LocalAccess {
        footprint,
        all_valid,
    })
}

pub(crate) fn footprints(
    i: &Instruction,
    s: &BankFacts,
    env: &Environment<'_>,
    e: &mut Evidence,
    pc: usize,
) -> Result<Option<Vec<Footprint>>> {
    use Opcode::*;
    if let Some(access) = local_access(i, s, env) {
        env.check(e, pc, DynamicCheckKind::LocalBoundsAlignment);
        env.check(e, pc, DynamicCheckKind::OperandPoison);
        if access.footprint.is_none() && matches!(i.opcode, LdS | LdSa) {
            return Ok(Some(vec![]));
        }
        return Ok(access.footprint.map(|f| vec![f]));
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
                let mut value = before.r(i.rd).clone();
                value.poison = false; // Only the unpoisoned issue alternative buffers.
                after.resources.store_values.push(value);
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
                let fs = env.global_aligned(before.r(i.ra), 8, 8, i.opcode != LdgAsync)?;
                if fs.is_empty() {
                    return Ok(false);
                }
                for f in &fs {
                    env.owned(f, before, true)?;
                    env.lease_safe(f, before)?;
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
                    extent: WordRange::constant(8),
                    work: WordRange::constant(8),
                    status: super::request::RequestStatus::PENDING,
                    eligible: false,
                    operands: capture(i, before),
                    identity: None,
                    release: None,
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
            let count_range = before.r(i.rb).range;
            let block_range = if count_range.max() == 0 {
                WordRange::constant(0)
            } else if let Some(r) = row_bytes {
                before.r(r).range
            } else {
                WordRange::constant(1)
            };
            let extent = byte_product(count_range, block_range, env.profile.max_dma_bytes)?;
            let total = extent.max();
            let count = count_range.max();
            let block = block_range.max();
            let mut leases = vec![];
            if i.opcode == Ifetch {
                let bytes = amount(before.r(i.rb))?;
                let destination = if bytes == 0 {
                    before.r(i.rd).range.singleton().unwrap_or(0)
                } else {
                    amount(before.r(i.rd))?
                };
                if bytes != 0
                    && (!destination.is_multiple_of(4)
                        || !bytes.is_multiple_of(4)
                        || destination as u128 + bytes as u128 > env.profile.code_bytes() as u128)
                {
                    return Ok(false);
                }
                let regions = env.code_regions.ok_or_else(|| {
                    error(
                        "executable staging",
                        "installed code regions are unavailable",
                        "analyze exact inspected inputs through the unified driver",
                    )
                })?;
                if bytes != 0
                    && regions.iter().any(|r| {
                        r.executable
                            && (destination as u128) < r.base as u128 * 4 + r.bytes.len() as u128
                            && r.base as u128 * 4 < destination as u128 + bytes as u128
                    })
                {
                    return Err(error(
                        "executable staging",
                        "destination overlaps installed executable bytes or retained control targets",
                        "stage only into an unused nonexecutable instruction-store interval; replacement needs the separate installer",
                    ));
                }
                let f = Footprint {
                    space: Space::Instruction(env.context.core),
                    starts: WordRange::constant(destination),
                    bytes,
                    write: true,
                    affine: None,
                };
                env.lease_safe(&f, before)?;
                leases.push(f);
            }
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
                    let Some(f) = variable_local(env, before.r(r), extent, w)? else {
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
                    let list_extent = WordRange::new(count_range.min() * 8, bytes, 1).unwrap();
                    let Some(f) = variable_local(env, before.r(i.ra), list_extent, false)? else {
                        return Ok(false);
                    };
                    env.owned(&f, before, true)?;
                    env.lease_safe(&f, before)?;
                    leases.push(f);
                    let start = before.r(i.ra).range.singleton().ok_or_else(|| {
                        error(
                            "DMA list contents",
                            "list base is not a checked constant",
                            "materialize a bounded immutable address list",
                        )
                    })?;
                    if count > 4096 {
                        return Err(error(
                            "DMA list contents",
                            "list proof exceeds 4096 tracked words",
                            "split the transfer into bounded lists",
                        ));
                    }
                    let mut remote = vec![];
                    for index in 0..count {
                        let address=env.local_words.and_then(|w|w.get(&(start+index*8))).copied().ok_or_else(||error("DMA list contents","address-list word is not independently established","initialize every list entry with a known aligned 64-bit store and retain its read lease"))?;
                        let fs =
                            env.global(&Value::constant(address), block, i.opcode == DmaScatter)?;
                        for f in fs
                            .into_iter()
                            .filter(|f| matches!(f.space, Space::Local(_)))
                        {
                            env.owned(&f, before, true)?;
                            env.lease_safe(&f, before)?;
                            remote.push(f);
                        }
                    }
                    // Duplicate scatter destinations are ordered within the command.
                    for f in &remote {
                        if leases.iter().any(|l| f.conflicts(l)) {
                            return Err(error(
                                "DMA list/payload",
                                "remote list entry aliases a writable local list or payload",
                                "use disjoint list, payload and remote target objects",
                            ));
                        }
                    }
                    coalesce(&mut remote);
                    leases.extend(remote);
                } else if i.opcode == DmaGet2d {
                    let stride = before.r(stride.unwrap()).range;
                    let source = before.r(i.ra).range.singleton().ok_or_else(|| {
                        error(
                            "DMA 2D endpoints",
                            "strided source address is not known",
                            "establish the first source row before starting 2D DMA",
                        )
                    })?;
                    let (low, end) = strided_envelope(source, count, block, stride).ok_or_else(|| {
                        error(
                            "DMA 2D endpoints",
                            "signed stride cannot be enclosed without crossing address-space bounds",
                            "refine the first row, count, width and signed stride",
                        )
                    })?;
                    let remote = env.global(&Value::constant(low), end, false)?;
                    if remote.is_empty() {
                        if extent.singleton().is_none()
                            || count_range.singleton().is_none()
                            || block_range.singleton().is_none()
                            || stride.singleton().is_none()
                        {
                            return Err(error(
                                "DMA variable endpoint",
                                "maximum strided source envelope is not proven; shorter transfers may succeed",
                                "refine the source/count/block ranges",
                            ));
                        }
                        return Ok(false);
                    }
                    for f in remote
                        .into_iter()
                        .filter(|f| matches!(f.space, Space::Local(_)))
                    {
                        env.owned(&f, before, true)?;
                        env.lease_safe(&f, before)?;
                        leases.push(f);
                    }
                    if low >> 60 != (low + (end - block)) >> 60 {
                        return Err(error(
                            "DMA 2D endpoints",
                            "rows cross a global region boundary",
                            "keep every row in one declared region",
                        ));
                    }
                } else {
                    let src = if i.opcode == DmaPut { i.rd } else { i.ra };
                    let mut remote =
                        variable_global(env, before.r(src), extent, i.opcode == DmaPut)?;
                    if remote.is_empty() {
                        return Ok(false);
                    }
                    if i.opcode == DmaCopy {
                        let dst = variable_global(env, before.r(i.rd), extent, true)?;
                        if dst.is_empty() {
                            return Ok(false);
                        }
                        remote.extend(dst);
                    }
                    for f in remote
                        .into_iter()
                        .filter(|f| matches!(f.space, Space::Local(_)))
                    {
                        env.owned(&f, before, true)?;
                        env.lease_safe(&f, before)?;
                        leases.push(f);
                    }
                }
                if i.opcode == DmaCopy {
                    coalesce(&mut leases);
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
                    extent,
                    work: extent,
                    status: super::request::RequestStatus::PENDING,
                    eligible: false,
                    operands: capture(i, before),
                    identity: None,
                    release: None,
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
            after.resources.commit_values = std::mem::take(&mut after.resources.store_values);
            after.resources.commit_remaining = env.profile.commit_cycles;
            for f in &after.resources.commit {
                e.leases.push((pc, f.clone()));
            }
        }
        Sabort => {
            after.resources.stores.clear();
            after.resources.store_values.clear();
        }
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
        absent: Default::default(),
        fresh: Default::default(),
        remote: Default::default(),
        occupied: Default::default(),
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
/// Guaranteed tag outcome only. Unknown outcomes retain both hit and miss.
pub(crate) fn cache_hit(i: &Instruction, bank: &BankFacts) -> Option<bool> {
    let c = bank.resources.cache.as_ref()?;
    let address = bank.r(i.ra).range;
    let first = address.min() / c.line;
    let last = address.max() / c.line;
    if first == last {
        if c.absent.contains(&first) {
            return Some(false);
        }
        if c.resident.contains(&first) {
            return Some(true);
        }
        let set = c.set(first);
        if c.resident
            .iter()
            .filter(|line| c.set(**line) == set)
            .count()
            == c.occupied.get(&set).copied().unwrap_or(0) as usize
        {
            return Some(false);
        }
    }
    if sets_for(c, address)
        .iter()
        .all(|set| c.occupied.get(set).copied().unwrap_or(0) == 0)
    {
        return Some(false);
    }
    None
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
    let mut backing = vec![];
    if lookup || i.opcode == ScFill {
        let aligned = Value {
            range: WordRange::new(
                address.range.min() / c.line * c.line,
                address.range.max() / c.line * c.line,
                c.line,
            )
            .unwrap(),
            affine: None,
            ..address.clone()
        };
        backing = env.global_aligned(
            if lookup { address } else { &aligned },
            if lookup {
                i.opcode.spec().width as u64
            } else {
                c.line
            },
            if lookup {
                i.opcode.spec().width as u64
            } else {
                1
            },
            write,
        )?;
        for f in &backing {
            env.owned(f, before, false)?;
            env.lease_safe(f, before)?;
        }
        if i.opcode == ScFill
            && line.is_none()
            && backing.iter().any(|f| matches!(f.space, Space::Local(_)))
        {
            return Err(error(
                "remote cache identity",
                "remote fill has no finite checked line identity",
                "materialize a single line address before remote cache fill",
            ));
        }
    }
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
            if write && cache_hit(i, before) != Some(false) {
                // The lease covers the entire set, not the selected word.
                after.invalidate_on_write(&f, false);
            }
        }
        let c = after.resources.cache.as_mut().unwrap();
        for set in sets {
            c.busy.insert(set, 4);
            if write && cache_hit(i, before) != Some(false) {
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
            let mut leases: Vec<_> = if all {
                vec![]
            } else {
                backing
                    .into_iter()
                    .filter(|f| matches!(f.space, Space::Local(_)))
                    .collect()
            };
            if all || !line.is_some_and(|l| c.resident.contains(&l)) {
                for (old, f) in &c.remote {
                    if sets.contains(&c.set(*old)) && c.dirty.contains(&c.set(*old)) {
                        let mut f = f.clone();
                        f.write = true;
                        env.owned(&f, before, false)?;
                        env.lease_safe(&f, before)?;
                        leases.push(f);
                    }
                }
            }
            let data: Vec<_> = if all {
                vec![Footprint {
                    space: Space::Local(env.context.core),
                    starts: WordRange::constant(c.base),
                    bytes: c.end() - c.base,
                    write: false,
                    affine: None,
                }]
            } else {
                sets.iter()
                    .map(|set| Footprint {
                        space: Space::Local(env.context.core),
                        starts: WordRange::constant(c.base + *set as u64 * c.ways as u64 * c.line),
                        bytes: c.ways as u64 * c.line,
                        write: true,
                        affine: None,
                    })
                    .collect()
            };
            for f in data {
                env.lease_safe(&f, before)?;
                leases.push(f);
            }
            let Descriptor::Dma { tag, .. } = i.descriptor else {
                unreachable!()
            };
            let no_op = if all {
                c.dirty.is_empty()
            } else {
                line.is_some_and(|l| c.resident.contains(&l))
            };
            let bytes = if no_op {
                0
            } else if all {
                c.end() - c.base
            } else {
                c.line
            };
            put_request(
                after,
                true,
                tag,
                Request {
                    leases,
                    bytes,
                    extent: if all {
                        WordRange::constant(0)
                    } else {
                        WordRange::constant(bytes)
                    },
                    work: WordRange::new(
                        0,
                        if no_op {
                            0
                        } else if all {
                            bytes
                        } else {
                            bytes
                                + if sets.iter().any(|s| c.dirty.contains(s)) {
                                    c.line
                                } else {
                                    0
                                }
                        },
                        1,
                    )
                    .unwrap(),
                    status: super::request::RequestStatus::PENDING,
                    eligible: false,
                    operands: capture(i, before),
                    identity: None,
                    release: None,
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
                c.remote.remove(&line);
                c.absent.insert(line);
                c.fresh.remove(&line);
                if c.resident.remove(&line) {
                    let set = c.set(line);
                    if let Some(n) = c.occupied.get_mut(&set) {
                        *n -= 1;
                        if *n == 0 {
                            c.occupied.remove(&set);
                        }
                    }
                }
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

pub(crate) fn consume_request(
    bank: &mut BankFacts,
    dma: bool,
    k: u8,
) -> Result<Vec<(Footprint, bool)>> {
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
    let mut writes = vec![];
    if request.publication_extent().max() != 0 {
        for f in request.leases.iter().filter(|f| f.write) {
            if matches!(
                request.operation,
                Opcode::DmaGet | Opcode::DmaGet2d | Opcode::DmaGather
            ) {
                // Only the minimum inbound prefix is certain to be published.
                let mut prefix = f.clone();
                prefix.bytes = request.extent.min();
                bank.invalidate(&prefix);
                writes.push((prefix, true));
            }
            bank.invalidate_on_write(f, false);
            writes.push((f.clone(), false));
        }
    }
    match request.action {
        TagAction::Fill { line, sets } => {
            let c = bank.resources.cache.as_mut().unwrap();
            for set in &sets {
                c.busy.remove(set);
            }
            if let Some(line) = line {
                for f in &request.leases {
                    if matches!(f.space, Space::Local(_)) && !f.write {
                        c.remote.insert(line, f.clone());
                    }
                }
            }
            if !line.is_some_and(|l| c.resident.contains(&l)) {
                for set in &sets {
                    let count = c.occupied.get(set).copied().unwrap_or(0);
                    if count == c.ways {
                        let sets_count = c.sets as u64;
                        let pinned = &c.pinned;
                        c.resident.retain(|old| {
                            (*old % sets_count) as u16 != *set || pinned.contains(old)
                        });
                    }
                    c.occupied.insert(*set, count.saturating_add(1).min(c.ways));
                }
                if let Some(line) = line {
                    c.absent.remove(&line);
                    c.fresh.insert(line);
                    c.resident.insert(line);
                }
            }
            if line.is_none() {
                let sets_count = c.sets as u64;
                c.absent
                    .retain(|l| !sets.contains(&((*l % sets_count) as u16)));
                c.fresh.clear();
            }
            if c.ways == 1 && line.is_some() && request.work.max() != 0 {
                for set in &sets {
                    c.dirty.remove(set);
                }
            }
            // Retain possible dirty victims after uncertain replacement;
            // only confirmed writeback/flush can establish cleanliness.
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

#[cfg(test)]
mod geometry_oracle {
    use super::*;
    #[test]
    fn exact_integer_products_challenge_nonwrapping_geometry() {
        let ranges = [
            WordRange::constant(0),
            WordRange::constant(1),
            WordRange::new(0, 8, 1).unwrap(),
            WordRange::new(1, 16, 3).unwrap(),
            WordRange::constant(u64::MAX),
            WordRange::new(u64::MAX - 16, u64::MAX, 3).unwrap(),
        ];
        let mut cases = 0;
        let mut products = 0;
        for a in ranges {
            for b in ranges {
                for limit in [0, 16, 16 * 1024 * 1024, u64::MAX] {
                    let result = byte_product(a, b, limit);
                    let exact_max = a.max() as u128 * b.max() as u128;
                    assert_eq!(result.is_ok(), exact_max <= limit as u128);
                    if let Ok(envelope) = result {
                        let mut x = a.min();
                        loop {
                            let mut y = b.min();
                            loop {
                                let exact = x as u128 * y as u128;
                                assert!(envelope.contains(exact as u64));
                                products += 1;
                                if y == b.max() {
                                    break;
                                }
                                y += b.stride();
                            }
                            if x == a.max() {
                                break;
                            }
                            x += a.stride();
                        }
                    }
                    cases += 1;
                }
            }
        }
        assert_eq!(cases, 144);
        println!("V1_DMA_GEOMETRY_ORACLE cases={cases} products={products}");
    }
}
