//! Canonical STRATA04 emission. Only final-byte verification grants approval.
use super::{
    catalog,
    deployment::{Deployment, ProofInputs},
    image::{CODE_WINDOW, Handler, InspectedImage, MAX_FILE, Overlay},
    metadata::{Json, hex, sha256},
    profile::MachineProfile,
    structure::ProgramStructure,
};
use crate::Result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SegmentContents {
    Code(Vec<u32>),
    Data {
        initialized: Vec<u8>,
        memory_size: usize,
        writable: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageSegment {
    pub id: u32,
    /// Syllables for code, local byte offsets for data.
    pub base: u64,
    pub supervisor: bool,
    pub contents: SegmentContents,
}

pub struct ImageSpec<'a> {
    pub entry: usize,
    /// For a member of a joint deployment, scope entry roots to this core.
    pub core: Option<u8>,
    pub segments: &'a [ImageSegment],
    pub handlers: &'a [Handler],
    pub overlays: &'a [Overlay],
    pub deployment: &'a Deployment,
    pub proofs: &'a ProofInputs,
}

pub(super) fn object<const N: usize>(pairs: [(&str, Json); N]) -> Json {
    Json::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}
fn hash(bytes: &[u8]) -> Json {
    Json::String(hex(&sha256(bytes)))
}
fn digest(value: &[u8; 32]) -> Json {
    Json::String(hex(value))
}
fn pcs(values: &std::collections::BTreeSet<usize>) -> Json {
    Json::Array(values.iter().map(|pc| Json::Number(*pc as u64)).collect())
}

struct Load {
    address: u64,
    flags: u32,
    file_bytes: Vec<u8>,
    memory_size: usize,
}

impl ImageSpec<'_> {
    pub fn emit(&self, profile: &MachineProfile) -> Result<Vec<u8>> {
        if self.segments.is_empty() || self.segments.len() >= u16::MAX as usize {
            return Err("invalid V1 segment count".into());
        }
        let deployment = Deployment::parse(self.deployment.bytes(), profile)?;
        let proofs = ProofInputs::parse(self.proofs.bytes(), profile)?;
        let mut roots = vec![self.entry];
        roots.extend(self.handlers.iter().map(|h| h.pc));
        roots.extend(
            deployment
                .entries()
                .iter()
                .filter(|entry| self.core.is_none_or(|c| c == entry.context.core))
                .map(|entry| entry.pc),
        );
        if let Some(core) = self.core
            && !deployment
                .entries()
                .iter()
                .any(|e| e.context.core == core && e.pc == self.entry)
        {
            return Err("joint member entry must belong to its assigned core".into());
        }

        let mut loads = Vec::new();
        let mut regions = Vec::new();
        let mut code = Vec::new();
        let mut materialized = 0usize;
        let mut previous = None;
        for segment in self.segments {
            if previous.is_some_and(|id| id >= segment.id) {
                return Err("V1 segment IDs must be sorted unique".into());
            }
            previous = Some(segment.id);
            let memory_size = match &segment.contents {
                SegmentContents::Code(words) => words.len().checked_mul(4).ok_or("code size")?,
                SegmentContents::Data { memory_size, .. } => *memory_size,
            };
            materialized = materialized.checked_add(memory_size).ok_or("image size")?;
            if memory_size == 0 || materialized > MAX_FILE {
                return Err("empty segment or materialization limit exceeded".into());
            }

            let (kind, address, flags, file_bytes) = match &segment.contents {
                SegmentContents::Code(words) => {
                    let base = usize::try_from(segment.base).map_err(|_| "code base overflow")?;
                    if segment
                        .base
                        .checked_add(words.len() as u64)
                        .is_none_or(|end| end > profile.code_bytes() / 4)
                    {
                        return Err("V1 code exceeds instruction store".into());
                    }
                    code.push((base, words.clone()));
                    (
                        "code",
                        CODE_WINDOW + segment.base * 4,
                        5,
                        words.iter().flat_map(|word| word.to_le_bytes()).collect(),
                    )
                }
                SegmentContents::Data {
                    initialized,
                    writable,
                    ..
                } => {
                    if initialized.len() > memory_size
                        || segment
                            .base
                            .checked_add(memory_size as u64)
                            .is_none_or(|end| end > profile.local_bytes())
                    {
                        return Err("invalid V1 local data segment size or range".into());
                    }
                    (
                        "data",
                        segment.base,
                        if *writable { 6 } else { 4 },
                        initialized.clone(),
                    )
                }
            };
            let mut full = file_bytes.clone();
            full.resize(memory_size, 0);
            regions.push(object([
                ("id", Json::Number(segment.id.into())),
                ("kind", Json::String(kind.into())),
                ("base", Json::Number(segment.base)),
                ("bytes", Json::Number(memory_size as u64)),
                ("sha256", hash(&full)),
                ("privilege", Json::Number(u64::from(segment.supervisor))),
            ]));
            loads.push(Load {
                address,
                flags,
                file_bytes,
                memory_size,
            });
        }
        let structure = ProgramStructure::analyze(&code, &roots, profile)?;
        proofs.validate_locations(&structure)?;
        let control = structure.control();
        let bitmap: Vec<_> = control
            .return_bitmap((profile.code_bytes() / 4) as usize)?
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect();
        let handlers = self
            .handlers
            .iter()
            .map(|h| {
                object([
                    ("pc", Json::Number(h.pc as u64)),
                    ("resume_contract_digest", digest(&h.claimed_resume_digest)),
                ])
            })
            .collect();
        let overlays = self
            .overlays
            .iter()
            .map(|o| {
                object([
                    ("region_id", Json::Number(o.region_id.into())),
                    ("global_source", Json::Number(o.global_source)),
                    ("byte_count", Json::Number(o.byte_count)),
                    ("sha256", digest(&o.digest)),
                    ("entry_targets", pcs(&o.entry_targets)),
                ])
            })
            .collect();
        let manifest = object([
            ("architecture", Json::String("strata64-v1".into())),
            ("abi", Json::String("strata64-baremetal-v1".into())),
            ("profile_digest", digest(&profile.hash())),
            ("entry", Json::Number(self.entry as u64)),
            ("regions", Json::Array(regions)),
            ("calls", pcs(&control.calls)),
            ("returns", pcs(&control.returns)),
            ("preparations", pcs(&control.preparations)),
            ("indirect_targets", pcs(&control.indirect)),
            ("handlers", Json::Array(handlers)),
            ("proofs_digest", digest(&proofs.hash())),
            ("deployment_digest", digest(&deployment.hash())),
            ("return_bitmap_digest", hash(&bitmap)),
            ("overlays", Json::Array(overlays)),
        ])
        .canonical();
        if manifest.len() > 1024 * 1024 {
            return Err("V1 manifest exceeds 1 MiB".into());
        }
        let mut note = Vec::new();
        note.extend(9u32.to_le_bytes());
        note.extend(((112 + manifest.len()) as u32).to_le_bytes());
        note.extend(1u32.to_le_bytes());
        note.extend(b"STRATA64\0\0\0\0");
        note.extend(b"STRATA04");
        note.extend(1u32.to_le_bytes());
        note.extend(0u32.to_le_bytes());
        note.extend(catalog::CATALOG_SHA256);
        note.extend(profile.hash());
        note.extend(sha256(&manifest));
        note.extend(manifest);
        note.resize(note.len().next_multiple_of(4), 0);

        let file = emit_elf(self.entry, &note, loads, proofs.bytes(), deployment.bytes())?;
        match self.core {
            Some(core) => InspectedImage::parse_for_core(&file, profile, core)?,
            None => InspectedImage::parse(&file, profile)?,
        };
        Ok(file)
    }
}

fn put<const N: usize>(b: &mut [u8], at: usize, value: [u8; N]) {
    b[at..at + N].copy_from_slice(&value);
}

fn append(file: &mut Vec<u8>, alignment: usize, payload: &[u8]) -> Result<usize> {
    let at = file.len().next_multiple_of(alignment);
    let end = at
        .checked_add(payload.len())
        .ok_or("ELF file size overflow")?;
    if end > MAX_FILE {
        return Err("ELF exceeds 16 MiB file limit".into());
    }
    file.resize(at, 0);
    file.extend_from_slice(payload);
    Ok(at)
}

fn program_header(file: &mut [u8], index: usize, kind: u32, offset: usize, load: &Load) {
    let at = 64 + index * 56;
    put(file, at, kind.to_le_bytes());
    put(file, at + 4, load.flags.to_le_bytes());
    put(file, at + 8, (offset as u64).to_le_bytes());
    put(file, at + 16, load.address.to_le_bytes());
    put(file, at + 24, load.address.to_le_bytes());
    put(file, at + 32, (load.file_bytes.len() as u64).to_le_bytes());
    put(file, at + 40, (load.memory_size as u64).to_le_bytes());
    let align = if kind == 4 { 4u64 } else { 4096u64 };
    put(file, at + 48, align.to_le_bytes());
}

fn emit_elf(
    entry: usize,
    note: &[u8],
    loads: Vec<Load>,
    proofs: &[u8],
    deployment: &[u8],
) -> Result<Vec<u8>> {
    let phnum = loads.len() + 1;
    let mut file = vec![0; 64 + phnum * 56];
    put(&mut file, 0, *b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0");
    put(&mut file, 16, 2u16.to_le_bytes());
    put(&mut file, 18, 0xff64u16.to_le_bytes());
    put(&mut file, 20, 1u32.to_le_bytes());
    put(
        &mut file,
        24,
        (CODE_WINDOW + entry as u64 * 4).to_le_bytes(),
    );
    put(&mut file, 32, 64u64.to_le_bytes());
    for (at, value) in [
        (52, 64),
        (54, 56),
        (56, phnum as u16),
        (58, 64),
        (60, 4),
        (62, 3),
    ] {
        put(&mut file, at, value.to_le_bytes());
    }
    let at = append(&mut file, 4, note)?;
    program_header(
        &mut file,
        0,
        4,
        at,
        &Load {
            address: 0,
            flags: 4,
            file_bytes: note.to_vec(),
            memory_size: note.len(),
        },
    );
    for (n, load) in loads.iter().enumerate() {
        let at = append(&mut file, 4096, &load.file_bytes)?;
        program_header(&mut file, n + 1, 1, at, load);
    }
    let strings = b"\0.strata.proofs\0.strata.deployment\0.shstrtab\0";
    let sections = [
        (1u32, 1u32, proofs),
        (16, 1, deployment),
        (35, 3, strings.as_slice()),
    ];
    let mut headers = [0u8; 256];
    for (index, (name, kind, bytes)) in sections.into_iter().enumerate() {
        let pos = append(&mut file, 1, bytes)?;
        let at = (index + 1) * 64;
        put(&mut headers, at, name.to_le_bytes());
        put(&mut headers, at + 4, kind.to_le_bytes());
        put(&mut headers, at + 24, (pos as u64).to_le_bytes());
        put(&mut headers, at + 32, (bytes.len() as u64).to_le_bytes());
        put(&mut headers, at + 48, 1u64.to_le_bytes());
    }
    let at = append(&mut file, 8, &headers)?;
    put(&mut file, 40, (at as u64).to_le_bytes());
    Ok(file)
}
