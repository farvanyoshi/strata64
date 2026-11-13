//! Strict STRATA04 inspection. An inspected image is NOT a verified deployment.
//! No engine accepts this type; timing, lease, proof and deployment approval follow.
use super::{
    catalog,
    deployment::{Deployment, ProofInputs},
    metadata::{Json, digest, parse_canonical, sha256},
    profile::MachineProfile,
    structure::{ControlFlowMetadata, ProgramStructure},
};
use crate::Result;
use std::collections::BTreeSet;
pub(crate) const CODE_WINDOW: u64 = 0x8000_0000_0000_0000;
pub(crate) const MAX_FILE: usize = 16 * 1024 * 1024;
fn view(b: &[u8], at: usize, n: usize) -> Result<&[u8]> {
    let end = at.checked_add(n).ok_or("ELF range overflow")?;
    b.get(at..end).ok_or_else(|| "truncated ELF range".into())
}
fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(view(b, at, 2)?.try_into().unwrap()))
}
fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(view(b, at, 4)?.try_into().unwrap()))
}
fn u64_at(b: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(view(b, at, 8)?.try_into().unwrap()))
}
fn offset(b: &[u8], at: usize) -> Result<usize> {
    usize::try_from(u64_at(b, at)?).map_err(|_| "ELF field exceeds host size".into())
}
fn num(j: &Json, k: &str) -> Result<u64> {
    j.get(k)?.number()
}
fn hash(j: &Json, k: &str) -> Result<[u8; 32]> {
    digest(j.get(k)?.string()?)
}
fn code_pc(n: u64, p: &MachineProfile) -> Result<usize> {
    if n >= p.code_bytes / 4 {
        return Err("code PC outside profile".into());
    }
    usize::try_from(n).map_err(|_| "code PC exceeds host size".into())
}
fn target_set(j: &Json, k: &str, p: &MachineProfile) -> Result<BTreeSet<usize>> {
    let mut out = BTreeSet::new();
    let mut last = None;
    for n in j.get(k)?.array()? {
        let pc = code_pc(n.number()?, p)?;
        if last.is_some_and(|old| old >= pc) {
            return Err(format!("{k} must be sorted unique PCs"));
        }
        last = Some(pc);
        out.insert(pc);
    }
    Ok(out)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub id: u32,
    pub executable: bool,
    pub base: u64,
    pub supervisor: bool,
    pub writable: bool,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handler {
    pub pc: usize,
    pub claimed_resume_digest: [u8; 32],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overlay {
    pub region_id: u32,
    pub global_source: u64,
    pub byte_count: u64,
    pub digest: [u8; 32],
    pub entry_targets: BTreeSet<usize>,
}
#[derive(Clone, Debug)]
pub struct InspectedImage {
    regions: Vec<Region>,
    entry: usize,
    handlers: Vec<Handler>,
    overlays: Vec<Overlay>,
    deployment: Deployment,
    proofs: ProofInputs,
    structure: ProgramStructure,
    file_digest: [u8; 32],
    manifest: Vec<u8>,
    profile_digest: [u8; 32],
}
#[derive(Clone, Copy)]
struct Segment {
    kind: u32,
    flags: u32,
    offset: usize,
    addr: u64,
    size: usize,
    memory: usize,
    align: u64,
}
struct Sections {
    proofs: Vec<u8>,
    deployment: Vec<u8>,
}
fn mark(areas: &mut Vec<(usize, usize)>, at: usize, size: usize, file: &[u8]) -> Result<()> {
    view(file, at, size)?;
    if size == 0 {
        return Ok(());
    }
    let end = at + size;
    if areas.iter().any(|(a, b)| *a < end && at < *b) {
        return Err("overlapping ELF file structures".into());
    }
    areas.push((at, end));
    Ok(())
}
impl InspectedImage {
    pub fn parse(file: &[u8], profile: &MachineProfile) -> Result<Self> {
        Self::parse_scope(file, profile, None)
    }
    pub(crate) fn parse_for_core(file: &[u8], profile: &MachineProfile, core: u8) -> Result<Self> {
        Self::parse_scope(file, profile, Some(core))
    }
    fn parse_scope(file: &[u8], profile: &MachineProfile, core: Option<u8>) -> Result<Self> {
        if file.len() > MAX_FILE || file.len() < 64 {
            return Err("V1 ELF file size limit".into());
        }
        if view(file, 0, 16)? != b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0"
            || u16_at(file, 16)? != 2
            || u16_at(file, 18)? != 0xff64
            || u32_at(file, 20)? != 1
            || u32_at(file, 48)? != 0
            || u16_at(file, 52)? != 64
            || u16_at(file, 54)? != 56
            || u16_at(file, 58)? != 64
        {
            return Err("not a supported STRATA04 ELF64 header".into());
        }
        let phoff = offset(file, 32)?;
        let shoff = offset(file, 40)?;
        let phnum = u16_at(file, 56)? as usize;
        let shnum = u16_at(file, 60)? as usize;
        let strings = u16_at(file, 62)? as usize;
        if phnum < 2
            || shnum < 4
            || strings == 0
            || strings >= shnum
            || !phoff.is_multiple_of(8)
            || !shoff.is_multiple_of(8)
        {
            return Err("invalid V1 ELF table dimensions/alignment".into());
        }
        let mut areas = vec![(0, 64)];
        mark(&mut areas, phoff, phnum * 56, file)?;
        mark(&mut areas, shoff, shnum * 64, file)?;
        let mut segments = vec![];
        let mut materialized = 0usize;
        let mut note = None;
        for n in 0..phnum {
            let a = phoff + n * 56;
            let seg = Segment {
                kind: u32_at(file, a)?,
                flags: u32_at(file, a + 4)?,
                offset: offset(file, a + 8)?,
                addr: u64_at(file, a + 16)?,
                size: offset(file, a + 32)?,
                memory: offset(file, a + 40)?,
                align: u64_at(file, a + 48)?,
            };
            let physical = u64_at(file, a + 24)?;
            if seg.memory < seg.size {
                return Err("ELF memory size smaller than file size".into());
            }
            match seg.kind {
                4 => {
                    if note.is_some()
                        || seg.flags != 4
                        || seg.addr != 0
                        || physical != 0
                        || seg.align != 4
                        || seg.size != seg.memory
                        || !seg.offset.is_multiple_of(4)
                    {
                        return Err("invalid/duplicate STRATA04 note segment".into());
                    }
                    mark(&mut areas, seg.offset, seg.size, file)?;
                    note = Some(view(file, seg.offset, seg.size)?);
                }
                1 => {
                    if seg.align != 4096
                        || !seg.offset.is_multiple_of(4096)
                        || physical != seg.addr
                        || !matches!(seg.flags, 4..=6)
                        || seg.memory == 0
                    {
                        return Err("invalid V1 load segment".into());
                    }
                    if seg.memory > MAX_FILE {
                        return Err("image materialization exceeds loader resource budget".into());
                    }
                    materialized = materialized
                        .checked_add(seg.memory)
                        .ok_or("image materialization overflow")?;
                    if materialized > MAX_FILE {
                        return Err(
                            "total image materialization exceeds loader resource budget".into()
                        );
                    }
                    mark(&mut areas, seg.offset, seg.size, file)?;
                    segments.push(seg);
                }
                _ => return Err("unsupported V1 program-header type".into()),
            }
        }
        let note = note.ok_or("missing STRATA04 note")?;
        if u32_at(note, 0)? != 9
            || u32_at(note, 8)? != 1
            || view(note, 12, 12)? != b"STRATA64\0\0\0\0"
        {
            return Err("invalid STRATA04 note owner/type".into());
        }
        let desc_len = u32_at(note, 4)? as usize;
        if !(112..=112 + 1048576).contains(&desc_len)
            || note.len() != 24 + desc_len.next_multiple_of(4)
            || view(note, 24 + desc_len, note.len() - 24 - desc_len)?
                .iter()
                .any(|v| *v != 0)
        {
            return Err("invalid STRATA04 note size/padding".into());
        }
        let d = view(note, 24, desc_len)?;
        if view(d, 0, 8)? != b"STRATA04" || u32_at(d, 8)? != 1 || u32_at(d, 12)? != 0 {
            return Err("unsupported STRATA04 version".into());
        }
        if view(d, 16, 32)? != catalog::CATALOG_SHA256 || view(d, 48, 32)? != profile.hash() {
            return Err("V1 catalog/profile mismatch: rebuild or reschedule".into());
        }
        let manifest = &d[112..];
        if view(d, 80, 32)? != sha256(manifest) {
            return Err("manifest digest mismatch".into());
        }
        let m = parse_canonical(manifest)?;
        m.exact_keys(&[
            "architecture",
            "abi",
            "profile_digest",
            "entry",
            "regions",
            "calls",
            "returns",
            "preparations",
            "indirect_targets",
            "handlers",
            "proofs_digest",
            "deployment_digest",
            "return_bitmap_digest",
            "overlays",
        ])?;
        if m.get("architecture")?.string()? != "strata64-v1"
            || m.get("abi")?.string()? != "strata64-baremetal-v1"
            || hash(&m, "profile_digest")? != profile.hash()
        {
            return Err("V1 manifest identity/ABI mismatch".into());
        }
        let entry = code_pc(num(&m, "entry")?, profile)?;
        if u64_at(file, 24)? != CODE_WINDOW + 4 * entry as u64 {
            return Err("ELF and manifest entry differ".into());
        }
        let sections = read_sections(file, shoff, shnum, strings, &mut areas)?;
        if sha256(&sections.proofs) != hash(&m, "proofs_digest")?
            || sha256(&sections.deployment) != hash(&m, "deployment_digest")?
        {
            return Err("proof/deployment digest mismatch".into());
        }
        let deployment = Deployment::parse(&sections.deployment, profile)?;
        let proofs = ProofInputs::parse(&sections.proofs, profile)?;
        let descriptions = m.get("regions")?.array()?;
        if descriptions.len() != segments.len() {
            return Err("region/load-segment count mismatch".into());
        }
        let mut regions: Vec<Region> = vec![];
        let mut previous_id = None;
        let mut code = vec![];
        for (r, seg) in descriptions.iter().zip(segments) {
            r.exact_keys(&["id", "kind", "base", "bytes", "sha256", "privilege"])?;
            let id = u32::try_from(num(r, "id")?).map_err(|_| "region ID exceeds u32")?;
            if previous_id.is_some_and(|old| old >= id) {
                return Err("region IDs must be sorted unique".into());
            }
            previous_id = Some(id);
            let executable = match r.get("kind")?.string()? {
                "code" => true,
                "data" => false,
                _ => return Err("unknown image region kind".into()),
            };
            let privilege = num(r, "privilege")?;
            if privilege > 1 {
                return Err("invalid region privilege".into());
            }
            let base = num(r, "base")?;
            let size = num(r, "bytes")?;
            if size != seg.memory as u64 {
                return Err("region/segment memory size mismatch".into());
            }
            let addr = if executable {
                if size % 4 != 0
                    || seg.size != seg.memory
                    || base
                        .checked_add(size / 4)
                        .is_none_or(|end| end > profile.code_bytes / 4)
                {
                    return Err("invalid code region range/size".into());
                }
                CODE_WINDOW + base * 4
            } else {
                if base
                    .checked_add(size)
                    .is_none_or(|end| end > profile.local_bytes)
                {
                    return Err("data region exceeds local capacity".into());
                }
                base
            };
            if seg.addr != addr
                || (executable && seg.flags != 5)
                || (!executable && !matches!(seg.flags, 4 | 6))
            {
                return Err("region/ELF address or flags mismatch".into());
            }
            let end = base + if executable { size / 4 } else { size };
            if regions.iter().any(|o| {
                o.executable == executable
                    && o.base < end
                    && base
                        < o.base
                            + if executable {
                                o.bytes.len() as u64 / 4
                            } else {
                                o.bytes.len() as u64
                            }
            }) {
                return Err("overlapping image memory regions".into());
            }
            let mut bytes = vec![0; seg.memory];
            bytes[..seg.size].copy_from_slice(view(file, seg.offset, seg.size)?);
            if sha256(&bytes) != hash(r, "sha256")? {
                return Err("region digest mismatch".into());
            }
            if executable {
                code.push((
                    base as usize,
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|n| u32::from_le_bytes(*n))
                        .collect(),
                ));
            }
            regions.push(Region {
                id,
                executable,
                base,
                supervisor: privilege == 1,
                writable: seg.flags & 2 != 0,
                bytes,
            });
        }
        let mut handlers = vec![];
        let mut last = None;
        for h in m.get("handlers")?.array()? {
            h.exact_keys(&["pc", "resume_contract_digest"])?;
            let pc = code_pc(num(h, "pc")?, profile)?;
            if last.is_some_and(|n| n >= pc) {
                return Err("handler PCs must be sorted unique".into());
            }
            last = Some(pc);
            if !regions.iter().any(|r| {
                r.executable
                    && r.supervisor
                    && r.base <= pc as u64
                    && (pc as u64) < r.base + r.bytes.len() as u64 / 4
            }) {
                return Err("handler not in supervisor code region".into());
            }
            handlers.push(Handler {
                pc,
                claimed_resume_digest: hash(h, "resume_contract_digest")?,
            });
        }
        let mut roots = vec![entry];
        roots.extend(
            deployment
                .entries()
                .iter()
                .filter(|e| core.is_none_or(|c| c == e.context.core))
                .map(|e| e.pc),
        );
        roots.extend(handlers.iter().map(|h| h.pc));
        let structure = ProgramStructure::analyze(&code, &roots, profile)?;
        if core.is_none() {
            deployment.validate_entries(&structure)?;
        } else if deployment
            .entries()
            .iter()
            .filter(|e| core == Some(e.context.core))
            .any(|e| !structure.bundles().contains_key(&e.pc))
        {
            return Err("assigned deployment entry is not a bundle start".into());
        }
        proofs.validate_locations(&structure)?;
        let claimed = ControlFlowMetadata {
            calls: target_set(&m, "calls", profile)?,
            returns: target_set(&m, "returns", profile)?,
            preparations: target_set(&m, "preparations", profile)?,
            indirect: target_set(&m, "indirect_targets", profile)?,
        };
        structure.control().validate_persisted(&claimed)?;
        let bitmap = structure
            .control()
            .return_bitmap(profile.code_bytes as usize / 4)?;
        let bytes: Vec<_> = bitmap.iter().flat_map(|n| n.to_le_bytes()).collect();
        if sha256(&bytes) != hash(&m, "return_bitmap_digest")? {
            return Err("return bitmap digest mismatch".into());
        }
        let mut overlays = vec![];
        let mut seen = BTreeSet::new();
        for o in m.get("overlays")?.array()? {
            o.exact_keys(&[
                "region_id",
                "global_source",
                "byte_count",
                "sha256",
                "entry_targets",
            ])?;
            let id = u32::try_from(num(o, "region_id")?).map_err(|_| "overlay ID overflow")?;
            let r = regions
                .iter()
                .find(|r| r.id == id && r.executable)
                .ok_or("overlay references absent/noncode region")?;
            let source = num(o, "global_source")?;
            let size = num(o, "byte_count")?;
            if size != r.bytes.len() as u64 {
                return Err("overlay size differs from destination region".into());
            }
            let offset = source & ((1 << 60) - 1);
            let capacity = match source >> 60 {
                0 => profile.dram_bytes,
                1 => profile.shared_bytes,
                _ => return Err("overlay source must be DRAM/shared scratchpad".into()),
            };
            if offset.checked_add(size).is_none_or(|end| end > capacity) {
                return Err("overlay source range outside profile".into());
            }
            let digest = hash(o, "sha256")?;
            if !seen.insert((id, source, digest)) {
                return Err("duplicate overlay descriptor".into());
            }
            let targets = target_set(o, "entry_targets", profile)?;
            if targets
                .iter()
                .any(|pc| (*pc as u64) < r.base || *pc as u64 >= r.base + size / 4)
            {
                return Err("overlay entry outside destination region".into());
            }
            overlays.push(Overlay {
                region_id: id,
                global_source: source,
                byte_count: size,
                digest,
                entry_targets: targets,
            });
        }
        // Reject all nonzero bytes not accounted for by a named ELF structure.
        areas.sort();
        let mut end = 0;
        for (a, b) in areas {
            if file[end..a].iter().any(|v| *v != 0) {
                return Err("nonzero ELF padding".into());
            }
            end = b;
        }
        if file[end..].iter().any(|v| *v != 0) {
            return Err("unaccounted ELF trailing bytes".into());
        }
        Ok(Self {
            regions,
            entry,
            handlers,
            overlays,
            deployment,
            proofs,
            structure,
            file_digest: sha256(file),
            manifest: manifest.to_vec(),
            profile_digest: profile.hash(),
        })
    }
    pub fn regions(&self) -> &[Region] {
        &self.regions
    }
    pub fn entry(&self) -> usize {
        self.entry
    }
    pub fn handlers(&self) -> &[Handler] {
        &self.handlers
    }
    pub fn overlays(&self) -> &[Overlay] {
        &self.overlays
    }
    pub fn deployment(&self) -> &Deployment {
        &self.deployment
    }
    pub fn proof_inputs(&self) -> &ProofInputs {
        &self.proofs
    }
    pub fn structure(&self) -> &ProgramStructure {
        &self.structure
    }
    pub fn digest(&self) -> [u8; 32] {
        self.file_digest
    }
    pub fn manifest(&self) -> &[u8] {
        &self.manifest
    }
    pub fn profile_digest(&self) -> [u8; 32] {
        self.profile_digest
    }
}
fn read_sections(
    file: &[u8],
    table: usize,
    count: usize,
    strings: usize,
    areas: &mut Vec<(usize, usize)>,
) -> Result<Sections> {
    if view(file, table, 64)?.iter().any(|n| *n != 0) {
        return Err("nonnull ELF section zero".into());
    }
    let s = table + strings * 64;
    if u32_at(file, s + 4)? != 3 {
        return Err("missing ELF section-name string table".into());
    }
    let names = view(file, offset(file, s + 24)?, offset(file, s + 32)?)?;
    if names.first() != Some(&0) || names.last() != Some(&0) {
        return Err("invalid section-name string table".into());
    }
    let mut proofs = None;
    let mut deployment = None;
    let mut names_seen = BTreeSet::new();
    for n in 1..count {
        let h = table + n * 64;
        let name = u32_at(file, h)? as usize;
        let tail = names.get(name..).ok_or("section name out of range")?;
        let len = tail
            .iter()
            .position(|n| *n == 0)
            .ok_or("unterminated section name")?;
        let name = std::str::from_utf8(&tail[..len]).map_err(|_| "invalid section name UTF-8")?;
        if !names_seen.insert(name) {
            return Err("duplicate ELF section name".into());
        }
        if u64_at(file, h + 8)? != 0
            || u64_at(file, h + 16)? != 0
            || u32_at(file, h + 40)? != 0
            || u32_at(file, h + 44)? != 0
            || u64_at(file, h + 48)? != 1
            || u64_at(file, h + 56)? != 0
        {
            return Err("unsupported V1 section attributes".into());
        }
        let at = offset(file, h + 24)?;
        let size = offset(file, h + 32)?;
        mark(areas, at, size, file)?;
        if n == strings {
            if name != ".shstrtab" {
                return Err("unexpected section-name table name".into());
            }
            continue;
        }
        if u32_at(file, h + 4)? != 1 || size > 1048576 {
            return Err("invalid V1 proof/deployment section".into());
        }
        match name {
            ".strata.proofs" => proofs = Some(view(file, at, size)?.to_vec()),
            ".strata.deployment" => deployment = Some(view(file, at, size)?.to_vec()),
            _ => return Err("unknown V1 ELF section".into()),
        }
    }
    Ok(Sections {
        proofs: proofs.ok_or("missing proof section")?,
        deployment: deployment.ok_or("missing deployment section")?,
    })
}
