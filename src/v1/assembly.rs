//! Lossless low-level V1 field assembly for conformance fixtures and inspection.
//! The three numeric fields are encoded rd,ra,rb, not a source-language ABI.
//! This layer does not grant execution approval or emit STRATA04 containers.
use super::{
    Format, Instruction, Opcode,
    decode::{DecodeLimits, decode_with_limits},
};
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};
fn integer(s: &str) -> Result<u32> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x") {
        u32::from_str_radix(hex, 16).map_err(|_| "invalid hex field".into())
    } else {
        s.parse::<u32>()
            .map_err(|_| "invalid unsigned field".into())
    }
}
fn field(s: &str) -> Result<u8> {
    u8::try_from(integer(s)?).map_err(|_| "field exceeds u8".into())
}
fn label(s: &str) -> Result<&str> {
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.'))
    {
        Err("invalid V1 label".into())
    } else {
        Ok(s)
    }
}
struct Parsed {
    i: Instruction,
    target: Option<String>,
}
fn instruction(mut s: &str) -> Result<Parsed> {
    let mut guard = 0;
    if let Some(t) = s.strip_prefix('(') {
        let (p, rest) = t.split_once(')').ok_or("unterminated predicate guard")?;
        guard = field(p.strip_prefix('p').ok_or("guard requires p prefix")?)?;
        s = rest.trim();
    }
    let (name, rest) = s
        .split_once(char::is_whitespace)
        .ok_or("field assembly requires rd,ra,rb or symbolic target")?;
    let op = Opcode::named(name).ok_or_else(|| format!("unknown V1 opcode {name}"))?;
    let (args, extensions) = if let Some((args, ext)) = rest.split_once('[') {
        let ext = ext
            .trim()
            .strip_suffix(']')
            .ok_or("unterminated extension list")?;
        if ext.is_empty() {
            return Err("empty explicit extension list".into());
        }
        let ext = ext.split(',').map(integer).collect::<Result<Vec<_>>>()?;
        (args.trim(), ext)
    } else {
        (rest.trim(), vec![])
    };
    let args: Vec<_> = args.split(',').map(str::trim).collect();
    let mut target = None;
    let (rd, ra, rb, extensions) = if args.iter().any(|s| s.starts_with('@')) {
        if !extensions.is_empty() {
            return Err("symbolic operands reserve extensions automatically".into());
        }
        let (rd, symbol, ext) = match op.spec().format {
            Format::Branch | Format::Call | Format::Loopbranch if args.len() == 1 => {
                (0, args[0], vec![])
            }
            Format::Check if args.len() == 2 => (field(args[0])?, args[1], vec![]),
            Format::Prep if args.len() == 2 => (field(args[0])?, args[1], vec![0]),
            _ => return Err("invalid symbolic V1 operand form".into()),
        };
        target = Some(label(symbol.strip_prefix('@').ok_or("expected @label")?)?.to_owned());
        (rd, 0, 0, ext)
    } else {
        if args.len() != 3 {
            return Err("expected three encoded fields rd,ra,rb".into());
        }
        (
            field(args[0])?,
            field(args[1])?,
            field(args[2])?,
            extensions,
        )
    };
    Ok(Parsed {
        i: Instruction::new(op, guard, rd, ra, rb, extensions)?,
        target,
    })
}
struct Source {
    labels: BTreeMap<String, usize>,
    bundles: Vec<(usize, usize, Vec<Parsed>)>,
}

fn parse_source(text: &str) -> Result<Source> {
    if text.len() > 8 * 1024 * 1024 {
        return Err("V1 field source exceeds 8 MiB host budget".into());
    }
    let mut labels = BTreeMap::new();
    let mut bundles = vec![];
    let mut pc = 0usize;
    for (line, source) in text.lines().enumerate() {
        let s = source
            .split('#')
            .next()
            .unwrap()
            .split("//")
            .next()
            .unwrap()
            .trim();
        if s.is_empty() {
            continue;
        }
        if let Some(name) = s.strip_suffix(':') {
            let name = label(name)?;
            if labels.len() >= 65536 {
                return Err("V1 field symbol budget".into());
            }
            if labels.insert(name.to_owned(), pc).is_some() {
                return Err(format!("line {}: duplicate label", line + 1));
            }
            continue;
        }
        let body = s
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .ok_or_else(|| format!("line {}: expected braced bundle", line + 1))?;
        let mut instructions = vec![];
        for op in body.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            instructions.push(instruction(op).map_err(|e| format!("line {}: {e}", line + 1))?);
        }
        if instructions.is_empty() {
            return Err(format!("line {}: empty bundle", line + 1));
        }
        let end = pc
            .checked_add(instructions.iter().map(|i| 1 + i.i.extensions.len()).sum())
            .ok_or("assembly size overflow")?;
        bundles.push((pc, end, instructions));
        pc = end;
        if pc > 1_048_576 {
            return Err("field assembly exceeds host word budget".into());
        }
    }
    Ok(Source { labels, bundles })
}

pub fn assemble(text: &str, limits: DecodeLimits) -> Result<Vec<u32>> {
    let Source { labels, bundles } = parse_source(text)?;
    let starts: BTreeSet<_> = bundles.iter().map(|(pc, _, _)| *pc).collect();
    let mut words = vec![];
    for (start, end, instructions) in bundles {
        let count = instructions.len();
        for (n, p) in instructions.into_iter().enumerate() {
            let last = n + 1 == count;
            if let Some(target) = &p.target {
                let target = *labels
                    .get(target)
                    .ok_or_else(|| format!("undefined label {target}"))?;
                if !starts.contains(&target) {
                    return Err("symbolic target is not a bundle start".into());
                }
                let bits = match p.i.opcode.spec().format {
                    Format::Prep => 40,
                    Format::Check => 12,
                    Format::Branch | Format::Call | Format::Loopbranch => 18,
                    _ => unreachable!(),
                };
                if p.i.opcode.spec().format == Format::Loopbranch && target > start {
                    return Err("loop target must be backward or self".into());
                }
                words.extend(super::object::relative_words(
                    &p.i,
                    bits,
                    target as i128 - end as i128,
                    last,
                )?);
            } else {
                words.extend(p.i.encode(last)?);
            }
        }
    }
    decode_with_limits(&words, limits)?;
    Ok(words)
}
/// Emit one relocatable code section. Local labels are private unless exported.
pub fn assemble_object(
    text: &str,
    exports: &BTreeSet<String>,
    supervisor: bool,
    profile: &super::profile::MachineProfile,
) -> Result<super::object::ObjectFile> {
    use super::{
        image_writer::SegmentContents,
        object::{ObjectFile, ObjectSection, Relocation, RelocationKind, Symbol},
    };
    let Source { labels, bundles } = parse_source(text)?;
    if let Some(name) = exports.iter().find(|name| !labels.contains_key(*name)) {
        return Err(format!("exported V1 symbol {name} is undefined"));
    }
    let symbols = labels
        .into_iter()
        .map(|(name, pc)| Symbol {
            exported: exports.contains(&name),
            name,
            section: 0,
            offset: (pc * 4) as u64,
        })
        .collect();
    let mut words = Vec::new();
    let mut relocations = Vec::new();
    for (_, _, instructions) in bundles {
        let count = instructions.len();
        for (n, p) in instructions.into_iter().enumerate() {
            if let Some(symbol) = p.target {
                let kind = match p.i.opcode.spec().format {
                    Format::Prep => RelocationKind::Prep40,
                    Format::Check => RelocationKind::Check12,
                    Format::Call => RelocationKind::Call18,
                    Format::Branch | Format::Loopbranch => RelocationKind::Branch18,
                    _ => unreachable!(),
                };
                relocations.push(Relocation {
                    section: 0,
                    offset: (words.len() * 4) as u64,
                    kind,
                    symbol,
                    addend: 0,
                });
            }
            words.extend(p.i.encode(n + 1 == count)?);
        }
    }
    ObjectFile::new(
        vec![ObjectSection {
            contents: SegmentContents::Code(words),
            supervisor,
        }],
        symbols,
        relocations,
        profile,
    )
}

pub fn disassemble(words: &[u32], limits: DecodeLimits) -> Result<String> {
    use std::fmt::Write;
    let bundles = decode_with_limits(words, limits)?;
    let mut out = String::from("# STRATA-64 v1 field assembly; execution approval is separate\n");
    for b in bundles {
        out.push_str("{ ");
        for (n, i) in b.instructions.iter().enumerate() {
            if n != 0 {
                out.push_str(" ; ");
            }
            if i.guard != 0 {
                write!(out, "(p{}) ", i.guard).unwrap();
            }
            write!(out, "{} {},{},{}", i.opcode.spec().name, i.rd, i.ra, i.rb).unwrap();
            if !i.extensions.is_empty() {
                out.push_str(" [");
                for (n, x) in i.extensions.iter().enumerate() {
                    if n != 0 {
                        out.push(',');
                    }
                    write!(out, "0x{x:07x}").unwrap();
                }
                out.push(']');
            }
        }
        writeln!(out, " }} // syllable {}", b.pc).unwrap();
    }
    Ok(out)
}
