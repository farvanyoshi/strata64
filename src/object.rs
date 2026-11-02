//! Canonical, code-only ELF64 relocatable objects. No verification certificate
//! is carried: relocation must be followed by verification of executable bytes.
use crate::{Result, isa, profile::Profile};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Binding {
    Local,
    Global,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub value: Option<usize>, // syllables, not ELF bytes
    pub binding: Binding,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelocationKind {
    Branch18 = 1,
    Check12 = 2,
    Call18 = 3,
    Prep40 = 4,
}
impl RelocationKind {
    pub fn bits(self) -> u32 {
        match self {
            Self::Branch18 | Self::Call18 => 18,
            Self::Check12 => 12,
            Self::Prep40 => 40,
        }
    }
    pub fn format(self) -> &'static str {
        match self {
            Self::Branch18 => "branch",
            Self::Call18 => "call",
            Self::Prep40 => "prep",
            Self::Check12 => "check",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relocation {
    pub at: usize,
    pub symbol: String,
    pub addend: i64, // syllables
    pub kind: RelocationKind,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub words: Vec<u32>,
    pub symbols: Vec<Symbol>, // local first, then global; names sorted per group
    pub relocations: Vec<Relocation>, // ascending instruction offsets
    pub profile: Profile,
}
pub(crate) fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 255
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.$".contains(&b))
    {
        return Err(format!("invalid symbol name {name:?}"));
    }
    Ok(())
}
impl Object {
    pub fn validate(&self) -> Result<()> {
        let bundles = self.profile.structure(&self.words)?;
        if self.symbols.len() > 65535 || self.relocations.len() > self.words.len() {
            return Err("object table capacity exceeded".into());
        }
        let starts: BTreeSet<_> = bundles.iter().map(|b| b.pc).collect();
        let mut names = BTreeSet::new();
        let mut previous = None;
        for s in &self.symbols {
            validate_name(&s.name)?;
            let key = (s.binding, &s.name);
            if !names.insert(&s.name) || previous.is_some_and(|p| p >= key) {
                return Err("duplicate or unsorted object symbols".into());
            }
            previous = Some(key);
            match s.value {
                Some(v) if !starts.contains(&v) => {
                    return Err(format!("symbol {} is not a bundle start", s.name));
                }
                None if s.binding == Binding::Local => {
                    return Err("undefined local symbol".into());
                }
                _ => {}
            }
        }
        let mut sites = BTreeMap::new();
        for b in &bundles {
            let positions = (b.pc..b.end).filter(|&p| (self.words[p] >> 28) & 7 != 5);
            for (at, i) in positions.zip(&b.insts) {
                sites.insert(at, (b, i));
            }
        }
        let mut relocated = BTreeSet::new();
        let mut previous = None;
        for r in &self.relocations {
            if previous.is_some_and(|p| p >= r.at) {
                return Err("duplicate or unsorted relocation offsets".into());
            }
            previous = Some(r.at);
            if !names.contains(&r.symbol) {
                return Err(format!(
                    "relocation refers to undeclared symbol {}",
                    r.symbol
                ));
            }
            let (_, i) = sites
                .get(&r.at)
                .ok_or("relocation is not at an instruction")?;
            if (i.op.format != r.kind.format()
                && !(r.kind == RelocationKind::Branch18 && i.op.format == "loopbranch"))
                || i.imm != 0
                || (r.kind == RelocationKind::Prep40 && !i.extended)
            {
                return Err(format!(
                    "relocation at {} has wrong opcode or nonzero placeholder",
                    r.at
                ));
            }
            r.addend
                .checked_mul(4)
                .ok_or("relocation byte addend overflow")?;
            relocated.insert(r.at);
        }
        for (at, (b, i)) in sites {
            if matches!(
                i.op.format,
                "branch" | "check" | "call" | "prep" | "loopbranch"
            ) && !relocated.contains(&at)
                && !starts.contains(&isa::target(b, i)?)
            {
                return Err(format!(
                    "syllable {at}: numeric branch leaves object or targets a non-bundle"
                ));
            }
        }
        Ok(())
    }
    pub fn pack(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut strings = vec![0];
        let mut symtab = vec![0; 24];
        let mut indices = BTreeMap::new();
        for (n, s) in self.symbols.iter().enumerate() {
            indices.insert(&s.name, n + 1);
            let mut entry = vec![0; 24];
            put32(&mut entry, 0, strings.len() as u32);
            strings.extend_from_slice(s.name.as_bytes());
            strings.push(0);
            entry[4] = if s.binding == Binding::Global {
                0x10
            } else {
                0
            };
            if let Some(v) = s.value {
                put16(&mut entry, 6, 1);
                put64(&mut entry, 8, (v * 4) as u64);
            }
            symtab.extend(entry);
        }
        let mut relas = vec![];
        for r in &self.relocations {
            let mut entry = vec![0; 24];
            put64(&mut entry, 0, (r.at * 4) as u64);
            put64(
                &mut entry,
                8,
                ((indices[&r.symbol] as u64) << 32) | r.kind as u64,
            );
            put64(&mut entry, 16, (r.addend * 4) as u64);
            relas.extend(entry);
        }
        let mut metadata = b"STRATAO1".to_vec();
        for v in [
            1,
            isa::fingerprint(),
            self.profile.id(),
            self.profile.fingerprint(),
        ] {
            metadata.extend(v.to_le_bytes());
        }
        let names = [
            "",
            ".text",
            ".symtab",
            ".strtab",
            ".rela.text",
            ".strata.profile",
            ".shstrtab",
        ];
        let mut shstrings = vec![0];
        let mut name_offsets = vec![0];
        for name in &names[1..] {
            name_offsets.push(shstrings.len() as u32);
            shstrings.extend_from_slice(name.as_bytes());
            shstrings.push(0);
        }
        let text = self.words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let contents = [vec![], text, symtab, strings, relas, metadata, shstrings];
        let mut out = vec![0; 64];
        out[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        put16(&mut out, 16, 1); // ET_REL
        put16(&mut out, 18, 0xff64);
        put32(&mut out, 20, 1);
        put16(&mut out, 52, 64);
        put16(&mut out, 58, 64);
        put16(&mut out, 60, 7);
        put16(&mut out, 62, 6);
        let mut headers = vec![0; 7 * 64];
        for n in 1..7 {
            let align = [0, 4, 8, 1, 8, 8, 1][n];
            out.resize(out.len().next_multiple_of(align), 0);
            let h = &mut headers[n * 64..(n + 1) * 64];
            put32(h, 0, name_offsets[n]);
            put32(h, 4, [0, 1, 2, 3, 4, 1, 3][n]);
            put64(h, 8, if n == 1 { 6 } else { 0 });
            put64(h, 24, out.len() as u64);
            put64(h, 32, contents[n].len() as u64);
            put64(h, 48, align as u64);
            if n == 2 {
                put32(h, 40, 3);
                put32(
                    h,
                    44,
                    (1 + self
                        .symbols
                        .iter()
                        .take_while(|s| s.binding == Binding::Local)
                        .count()) as u32,
                );
                put64(h, 56, 24);
            } else if n == 4 {
                put32(h, 40, 2);
                put32(h, 44, 1);
                put64(h, 56, 24);
            }
            out.extend_from_slice(&contents[n]);
        }
        out.resize(out.len().next_multiple_of(8), 0);
        let shoff = out.len() as u64;
        put64(&mut out, 40, shoff);
        out.extend(headers);
        Ok(out)
    }
    pub fn unpack(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 64 + 7 * 64
            || bytes.len() > 32 * 1024 * 1024
            || bytes.get(..7) != Some(b"\x7fELF\x02\x01\x01")
            || bytes.get(16..20) != Some(&[1, 0, 0x64, 0xff])
        {
            return Err("not a supported STRATA relocatable ELF64 object".into());
        }
        let shoff = usize::try_from(u64_at(bytes, 40)?).map_err(|_| "section offset overflow")?;
        if shoff < 64 || shoff != bytes.len() - 7 * 64 {
            return Err("invalid object section table".into());
        }
        let section = |n: usize| -> Result<&[u8]> {
            let h = shoff + n * 64;
            let at =
                usize::try_from(u64_at(bytes, h + 24)?).map_err(|_| "section offset overflow")?;
            let size =
                usize::try_from(u64_at(bytes, h + 32)?).map_err(|_| "section size overflow")?;
            let end = at.checked_add(size).ok_or("section range overflow")?;
            if at < 64 || end > shoff {
                return Err("object section outside content area".into());
            }
            bytes.get(at..end).ok_or_else(|| "truncated section".into())
        };
        let metadata = section(5)?;
        if metadata.len() != 40
            || metadata.get(..8) != Some(b"STRATAO1")
            || u64_at(metadata, 8)? != 1
            || u64_at(metadata, 16)? != isa::fingerprint()
        {
            return Err("object ABI/ISA mismatch: rebuild object".into());
        }
        let profile = Profile::from_id(u64_at(metadata, 24)?)?;
        if u64_at(metadata, 32)? != profile.fingerprint() {
            return Err("object target fingerprint mismatch: rebuild object".into());
        }
        let text = section(1)?;
        if text.is_empty() || text.len() % 4 != 0 || text.len() > profile.code_bytes() {
            return Err("invalid object code capacity/length".into());
        }
        let words = text
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect();
        let strings = section(3)?;
        let entries = section(2)?;
        if entries.len() < 24 || entries.len() % 24 != 0 || entries.len() / 24 > 65536 {
            return Err("invalid symbol table size".into());
        }
        let mut symbols = vec![];
        for e in entries[24..].as_chunks::<24>().0 {
            let at = u32_at(e, 0)? as usize;
            let name = strings
                .get(at..)
                .ok_or("symbol string offset outside table")?;
            let end = name
                .iter()
                .position(|&b| b == 0)
                .ok_or("unterminated symbol name")?;
            let name = std::str::from_utf8(&name[..end])
                .map_err(|_| "invalid symbol UTF-8")?
                .to_string();
            let binding = match e[4] {
                0 => Binding::Local,
                0x10 => Binding::Global,
                _ => return Err("unsupported symbol type/binding".into()),
            };
            let value = match u16::from_le_bytes(e[6..8].try_into().unwrap()) {
                0 => None,
                1 => Some(syllable(u64_at(e, 8)?)?),
                _ => return Err("invalid symbol section".into()),
            };
            symbols.push(Symbol {
                name,
                value,
                binding,
            });
        }
        let entries = section(4)?;
        if entries.len() % 24 != 0 || entries.len() / 24 > text.len() / 4 {
            return Err("invalid relocation table size".into());
        }
        let mut relocations = vec![];
        for e in entries.as_chunks::<24>().0 {
            let info = u64_at(e, 8)?;
            let symbol = symbols
                .get(
                    ((info >> 32) as usize)
                        .checked_sub(1)
                        .ok_or("null relocation symbol")?,
                )
                .ok_or("relocation symbol outside table")?
                .name
                .clone();
            let kind = match info as u32 {
                1 => RelocationKind::Branch18,
                2 => RelocationKind::Check12,
                3 => RelocationKind::Call18,
                4 => RelocationKind::Prep40,
                _ => return Err("unsupported relocation type".into()),
            };
            let addend = u64_at(e, 16)? as i64;
            if addend % 4 != 0 {
                return Err("unaligned relocation addend".into());
            }
            relocations.push(Relocation {
                at: syllable(u64_at(e, 0)?)?,
                symbol,
                addend: addend / 4,
                kind,
            });
        }
        let object = Self {
            words,
            symbols,
            relocations,
            profile,
        };
        // Rebuilding enforces the entire canonical header, tables, reserved
        // fields, padding, strings and nonoverlapping section layout.
        if object.pack()? != bytes {
            return Err("noncanonical or malformed object layout".into());
        }
        Ok(object)
    }
}
fn syllable(bytes: u64) -> Result<usize> {
    if !bytes.is_multiple_of(4) {
        return Err("unaligned object offset/value".into());
    }
    usize::try_from(bytes / 4).map_err(|_| "object offset overflow".into())
}
fn u64_at(b: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(
        b.get(at..at + 8)
            .ok_or("truncated object field")?
            .try_into()
            .unwrap(),
    ))
}
fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(at..at + 4)
            .ok_or("truncated object field")?
            .try_into()
            .unwrap(),
    ))
}
fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}
