//! Profile-bound V1 objects and relocation. Placements are chosen at link time.
use super::{
    Format, Instruction, catalog,
    decode::decode_with_limits,
    image::InspectedImage,
    image_writer::{ImageSegment, ImageSpec, SegmentContents, object},
    metadata::{Json, digest, hex, parse_canonical},
    profile::MachineProfile,
    verify::{VerificationOptions, VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
};
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RelocationKind {
    Branch18 = 1,
    Check12 = 2,
    Call18 = 3,
    Prep40 = 4,
    Abs64 = 5,
    Abs32 = 6,
}

impl RelocationKind {
    fn parse(n: u64) -> Result<Self> {
        match n {
            1 => Ok(Self::Branch18),
            2 => Ok(Self::Check12),
            3 => Ok(Self::Call18),
            4 => Ok(Self::Prep40),
            5 => Ok(Self::Abs64),
            6 => Ok(Self::Abs32),
            _ => Err("unknown V1 relocation type".into()),
        }
    }

    fn relative(self) -> Option<(u32, &'static [Format])> {
        match self {
            Self::Branch18 => Some((18, &[Format::Branch, Format::Loopbranch])),
            Self::Check12 => Some((12, &[Format::Check])),
            Self::Call18 => Some((18, &[Format::Call])),
            Self::Prep40 => Some((40, &[Format::Prep])),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub section: usize,
    /// Byte offset from the start of the typed section.
    pub offset: u64,
    pub exported: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relocation {
    pub section: usize,
    pub offset: u64,
    pub kind: RelocationKind,
    pub symbol: String,
    /// Signed ELF byte addend, including for code-pointer symbols.
    pub addend: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectSection {
    pub contents: SegmentContents,
    pub supervisor: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectFile {
    profile: [u8; 32],
    pub sections: Vec<ObjectSection>,
    pub symbols: Vec<Symbol>,
    pub relocations: Vec<Relocation>,
}

pub struct LinkMember<'a> {
    pub object: &'a ObjectFile,
    /// One address per section. Code placements are in syllables; data in bytes.
    pub bases: &'a [u64],
}

fn section_bytes(contents: &SegmentContents) -> u64 {
    match contents {
        SegmentContents::Code(words) => (words.len() as u64).saturating_mul(4),
        SegmentContents::Data { memory_size, .. } => *memory_size as u64,
    }
}

#[derive(Default)]
struct CodeSites {
    starts: BTreeSet<usize>,
    sites: BTreeMap<usize, (Instruction, usize, bool)>,
}

fn inspect_sections(file: &ObjectFile, profile: &MachineProfile) -> Result<Vec<CodeSites>> {
    let mut size = 0u64;
    let mut sections = Vec::new();
    for section in &file.sections {
        let bytes = section_bytes(&section.contents);
        size = size
            .checked_add(bytes)
            .ok_or("object section size overflow")?;
        if bytes == 0 || size > super::image::MAX_FILE as u64 {
            return Err("empty object section or total materialization limit exceeded".into());
        }
        let mut code = CodeSites::default();
        match &section.contents {
            SegmentContents::Code(words) => {
                if bytes > profile.code_bytes() {
                    return Err("object code section exceeds instruction store".into());
                }
                for b in decode_with_limits(words, profile.bundle_limits())? {
                    code.starts.insert(b.pc);
                    let last = b.instructions.last().unwrap().syllable;
                    for inst in b.instructions {
                        let at = inst.syllable;
                        code.sites.insert(at, (inst, b.end, at == last));
                    }
                }
            }
            SegmentContents::Data {
                initialized,
                memory_size,
                ..
            } => {
                if initialized.len() > *memory_size || bytes > profile.local_bytes() {
                    return Err("invalid object data section extent".into());
                }
            }
        }
        sections.push(code);
    }
    if sections.is_empty() {
        return Err("object has no sections".into());
    }
    Ok(sections)
}

fn check_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 255
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$'))
    {
        return Err("invalid V1 object symbol".into());
    }
    Ok(())
}

fn syllable(offset: u64) -> Result<usize> {
    if !offset.is_multiple_of(4) {
        return Err("V1 code offset or addend is not syllable aligned".into());
    }
    usize::try_from(offset / 4).map_err(|_| "V1 code offset exceeds host size".into())
}

fn checked_sites(file: &ObjectFile, profile: &MachineProfile) -> Result<Vec<CodeSites>> {
    if file.profile != profile.hash() {
        return Err("V1 object profile mismatch".into());
    }
    let sections = inspect_sections(file, profile)?;
    let mut names = BTreeSet::new();
    for s in &file.symbols {
        check_name(&s.name)?;
        if !names.insert(&s.name) {
            return Err(format!("duplicate object symbol {}", s.name));
        }
        let section = file
            .sections
            .get(s.section)
            .ok_or("symbol section is absent")?;
        if s.offset >= section_bytes(&section.contents) {
            return Err(format!("symbol {} is outside its section", s.name));
        }
        if matches!(section.contents, SegmentContents::Code(_))
            && !sections[s.section].starts.contains(&syllable(s.offset)?)
        {
            return Err(format!("code symbol {} is not a bundle start", s.name));
        }
    }
    let mut previous: Option<(usize, u64)> = None;
    let mut relative_sites = BTreeSet::new();
    for reloc in &file.relocations {
        check_name(&reloc.symbol)?;
        let section = file
            .sections
            .get(reloc.section)
            .ok_or("relocation section is absent")?;
        let size = if let Some((width, formats)) = reloc.kind.relative() {
            let at = syllable(reloc.offset)?;
            let (inst, _, _) = sections[reloc.section]
                .sites
                .get(&at)
                .ok_or("relative relocation must start at an instruction")?;
            if !formats.contains(&inst.opcode.spec().format)
                || inst.immediate() != Some(0)
                || inst.extensions.len() != usize::from(width == 40)
            {
                return Err(format!(
                    "relocation at byte {} has the wrong opcode, extension or placeholder",
                    reloc.offset
                ));
            }
            relative_sites.insert((reloc.section, at));
            4 * (1 + inst.extensions.len() as u64)
        } else {
            let SegmentContents::Data { initialized, .. } = &section.contents else {
                return Err("absolute relocation requires initialized data".into());
            };
            let width = if reloc.kind == RelocationKind::Abs32 {
                4
            } else {
                8
            };
            let at =
                usize::try_from(reloc.offset).map_err(|_| "absolute relocation offset overflow")?;
            if !at.is_multiple_of(width)
                || at
                    .checked_add(width)
                    .and_then(|end| initialized.get(at..end))
                    .is_none_or(|bytes| bytes.iter().any(|b| *b != 0))
            {
                return Err("absolute relocation needs aligned initialized zero bytes".into());
            }
            width as u64
        };
        if previous.is_some_and(|(section, end)| (section, end) > (reloc.section, reloc.offset)) {
            return Err("overlapping or unsorted V1 relocations".into());
        }
        previous = Some((
            reloc.section,
            reloc
                .offset
                .checked_add(size)
                .ok_or("relocation extent overflow")?,
        ));
    }
    for (n, section) in sections.iter().enumerate() {
        for (at, (inst, end, _)) in &section.sites {
            if inst.immediate().is_some()
                && matches!(
                    inst.opcode.spec().format,
                    Format::Branch
                        | Format::Loopbranch
                        | Format::Call
                        | Format::Check
                        | Format::Prep
                )
                && !relative_sites.contains(&(n, *at))
                && !section.starts.contains(&inst.target(*end)?)
            {
                return Err(format!(
                    "numeric target at section {n}, syllable {at} needs a bundle start in that section"
                ));
            }
        }
    }
    Ok(sections)
}

impl ObjectFile {
    pub fn new(
        sections: Vec<ObjectSection>,
        symbols: Vec<Symbol>,
        relocations: Vec<Relocation>,
        profile: &MachineProfile,
    ) -> Result<Self> {
        let file = Self {
            profile: profile.hash(),
            sections,
            symbols,
            relocations,
        };
        checked_sites(&file, profile)?;
        Ok(file)
    }

    /// Canonical, non-executable object interchange. Object offsets are bytes.
    pub fn encode(&self, profile: &MachineProfile) -> Result<Vec<u8>> {
        checked_sites(self, profile)?;
        let sections = self
            .sections
            .iter()
            .map(|section| {
                let (kind, bytes, writable) = match &section.contents {
                    SegmentContents::Code(words) => (
                        "code",
                        words.iter().flat_map(|w| w.to_le_bytes()).collect(),
                        false,
                    ),
                    SegmentContents::Data {
                        initialized,
                        writable,
                        ..
                    } => ("data", initialized.clone(), *writable),
                };
                object([
                    ("kind", Json::String(kind.into())),
                    ("payload", Json::String(hex(&bytes))),
                    ("bytes", Json::Number(section_bytes(&section.contents))),
                    ("supervisor", Json::Bool(section.supervisor)),
                    ("writable", Json::Bool(writable)),
                ])
            })
            .collect();
        let symbols = self
            .symbols
            .iter()
            .map(|s| {
                object([
                    ("name", Json::String(s.name.clone())),
                    ("section", Json::Number(s.section as u64)),
                    ("offset", Json::Number(s.offset)),
                    ("exported", Json::Bool(s.exported)),
                ])
            })
            .collect();
        let relocations = self
            .relocations
            .iter()
            .map(|r| {
                object([
                    ("section", Json::Number(r.section as u64)),
                    ("offset", Json::Number(r.offset)),
                    ("kind", Json::Number(r.kind as u64)),
                    ("symbol", Json::String(r.symbol.clone())),
                    ("addend", Json::String(r.addend.to_string())),
                ])
            })
            .collect();
        let bytes = object([
            ("format", Json::String("STRATA04-OBJECT-1".into())),
            ("catalog", Json::String(hex(&catalog::CATALOG_SHA256))),
            ("profile", Json::String(hex(&profile.hash()))),
            ("abi", Json::String("strata64-baremetal-v1".into())),
            ("sections", Json::Array(sections)),
            ("symbols", Json::Array(symbols)),
            ("relocations", Json::Array(relocations)),
        ])
        .canonical();
        // Check the same canonical parser's size and node budgets before returning.
        parse_canonical(&bytes)?;
        Ok(bytes)
    }

    pub fn parse(bytes: &[u8], profile: &MachineProfile) -> Result<Self> {
        let j = parse_canonical(bytes)?;
        j.exact_keys(&[
            "format",
            "catalog",
            "profile",
            "abi",
            "sections",
            "symbols",
            "relocations",
        ])?;
        if j.get("format")?.string()? != "STRATA04-OBJECT-1"
            || j.get("abi")?.string()? != "strata64-baremetal-v1"
            || digest(j.get("catalog")?.string()?)? != catalog::CATALOG_SHA256
            || digest(j.get("profile")?.string()?)? != profile.hash()
        {
            return Err("V1 object architecture/ABI/profile mismatch".into());
        }
        let mut sections = Vec::new();
        for s in j.get("sections")?.array()? {
            s.exact_keys(&["kind", "payload", "bytes", "supervisor", "writable"])?;
            let payload = parse_hex(s.get("payload")?.string()?)?;
            let writable = s.get("writable")?.boolean()?;
            let size = host_index(s.get("bytes")?)?;
            let contents = match s.get("kind")?.string()? {
                "code" if !writable && payload.len() == size && size.is_multiple_of(4) => {
                    SegmentContents::Code(
                        payload
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|w| u32::from_le_bytes(*w))
                            .collect(),
                    )
                }
                "data" => SegmentContents::Data {
                    initialized: payload,
                    memory_size: size,
                    writable,
                },
                _ => return Err("invalid V1 object section kind or permissions".into()),
            };
            sections.push(ObjectSection {
                contents,
                supervisor: s.get("supervisor")?.boolean()?,
            });
        }
        let mut symbols = Vec::new();
        for s in j.get("symbols")?.array()? {
            s.exact_keys(&["name", "section", "offset", "exported"])?;
            symbols.push(Symbol {
                name: s.get("name")?.string()?.to_owned(),
                section: host_index(s.get("section")?)?,
                offset: s.get("offset")?.number()?,
                exported: s.get("exported")?.boolean()?,
            });
        }
        let mut relocations = Vec::new();
        for r in j.get("relocations")?.array()? {
            r.exact_keys(&["section", "offset", "kind", "symbol", "addend"])?;
            let value = r.get("addend")?.string()?;
            let addend: i64 = value
                .parse()
                .map_err(|_| "invalid signed relocation addend")?;
            if addend.to_string() != value {
                return Err("noncanonical signed relocation addend".into());
            }
            relocations.push(Relocation {
                section: host_index(r.get("section")?)?,
                offset: r.get("offset")?.number()?,
                kind: RelocationKind::parse(r.get("kind")?.number()?)?,
                symbol: r.get("symbol")?.string()?.to_owned(),
                addend,
            });
        }
        Self::new(sections, symbols, relocations, profile)
    }
}

fn host_index(n: &Json) -> Result<usize> {
    usize::try_from(n.number()?).map_err(|_| "V1 object index exceeds host size".into())
}
fn parse_hex(s: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 2);
    for bytes in s.as_bytes().chunks(2) {
        let digit = |n| match n {
            b'0'..=b'9' => Ok(n - b'0'),
            b'a'..=b'f' => Ok(n - b'a' + 10),
            _ => Err("invalid lowercase hex object payload"),
        };
        if bytes.len() != 2 {
            return Err("odd V1 object payload length".into());
        }
        out.push((digit(bytes[0])? << 4) | digit(bytes[1])?);
    }
    Ok(out)
}

/// Lay out sections in member/section order and resolve typed relocations.
pub fn relocate(members: &[LinkMember<'_>], profile: &MachineProfile) -> Result<Vec<ImageSegment>> {
    let mut global = BTreeMap::new();
    let mut locals = Vec::new();
    let mut sites = Vec::new();
    let mut bases = Vec::new();
    let mut output = Vec::new();
    let mut materialized = 0u64;
    for (n, member) in members.iter().enumerate() {
        if member.bases.len() != member.object.sections.len() {
            return Err("linker needs one placement per object section".into());
        }
        sites.push(checked_sites(member.object, profile)?);
        let mut local = BTreeMap::new();
        for symbol in &member.object.symbols {
            local.insert(symbol.name.as_str(), symbol);
            if symbol.exported && global.insert(symbol.name.as_str(), (n, symbol)).is_some() {
                return Err(format!("duplicate exported symbol {}", symbol.name));
            }
        }
        locals.push(local);
        bases.push(output.len());
        for (section, base) in member.object.sections.iter().zip(member.bases) {
            materialized = materialized
                .checked_add(section_bytes(&section.contents))
                .ok_or("link size overflow")?;
            if materialized > super::image::MAX_FILE as u64 {
                return Err("total link materialization limit exceeded".into());
            }
            output.push(ImageSegment {
                id: u32::try_from(output.len()).map_err(|_| "too many output sections")?,
                base: *base,
                supervisor: section.supervisor,
                contents: section.contents.clone(),
            });
        }
    }
    for (n, member) in members.iter().enumerate() {
        for r in &member.object.relocations {
            let (owner, symbol) = locals[n]
                .get(r.symbol.as_str())
                .map(|s| (n, *s))
                .or_else(|| global.get(r.symbol.as_str()).copied())
                .ok_or_else(|| format!("unresolved V1 symbol {}", r.symbol))?;
            let target_section = &output[bases[owner] + symbol.section];
            let offset = symbol
                .offset
                .checked_add_signed(r.addend)
                .filter(|at| *at < section_bytes(&target_section.contents))
                .ok_or_else(|| format!("relocation addend leaves symbol {}'s section", r.symbol))?;
            let code = matches!(target_section.contents, SegmentContents::Code(_));
            let offset = if code {
                let pc = syllable(offset)?;
                if !sites[owner][symbol.section].starts.contains(&pc) {
                    return Err(format!(
                        "relocation to {} does not land on a bundle start",
                        r.symbol
                    ));
                }
                pc as u64
            } else {
                offset
            };
            let target = target_section
                .base
                .checked_add(offset)
                .ok_or("relocated address overflow")?;
            let section = &mut output[bases[n] + r.section];
            if let Some((bits, _)) = r.kind.relative() {
                if !code {
                    return Err("relative relocation requires a code symbol".into());
                }
                let at = syllable(r.offset)?;
                let (inst, end, last) = &sites[n][r.section].sites[&at];
                let disp = i128::from(target) - i128::from(section.base) - *end as i128;
                let words = relative_words(inst, bits, disp, *last)?;
                let SegmentContents::Code(code) = &mut section.contents else {
                    unreachable!()
                };
                code[at..at + words.len()].copy_from_slice(&words);
            } else {
                let SegmentContents::Data { initialized, .. } = &mut section.contents else {
                    unreachable!()
                };
                let at = host_index(&Json::Number(r.offset))?;
                if r.kind == RelocationKind::Abs32 {
                    let value = u32::try_from(target).map_err(|_| "ABS32 relocation overflow")?;
                    initialized[at..at + 4].copy_from_slice(&value.to_le_bytes());
                } else {
                    initialized[at..at + 8].copy_from_slice(&target.to_le_bytes());
                }
            }
        }
    }
    Ok(output)
}

pub(super) fn relative_words(
    inst: &Instruction,
    bits: u32,
    disp: i128,
    last: bool,
) -> Result<Vec<u32>> {
    let limit = 1i128 << (bits - 1);
    if !(-limit..limit).contains(&disp) {
        return Err(format!("relocation exceeds signed{bits}"));
    }
    let disp = disp as u64;
    let rd = if bits == 18 {
        ((disp >> 12) & 63) as u8
    } else {
        inst.rd
    };
    let extensions = if bits == 40 {
        vec![((disp >> 12) & 0xfffffff) as u32]
    } else {
        vec![]
    };
    Instruction::new(
        inst.opcode,
        inst.guard,
        rd,
        ((disp >> 6) & 63) as u8,
        (disp & 63) as u8,
        extensions,
    )?
    .encode(last)
}

/// Strict single/shared-image linking. Joint images use relocate + emit, then
/// joint final-byte verification with InspectedDeployment.
pub fn link_verified(
    members: &[LinkMember<'_>],
    spec: &ImageSpec<'_>,
    profile: &MachineProfile,
    options: &VerificationOptions,
) -> Result<(Vec<u8>, VerifiedDeployment)> {
    if spec.core.is_some() || !spec.segments.is_empty() {
        return Err(
            "link_verified requires shared deployment metadata without preassigned segments".into(),
        );
    }
    let segments = relocate(members, profile)?;
    let file = ImageSpec {
        segments: &segments,
        ..*spec
    }
    .emit(profile)?;
    let inspected = InspectedImage::parse(&file, profile)?;
    let inputs = AnalysisInputs::new(&inspected, profile).map_err(|e| e.to_string())?;
    let approval = verify_v1(&inputs, options).map_err(|e| e.to_string())?;
    Ok((file, approval))
}
