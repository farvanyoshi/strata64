use crate::{
    Result,
    isa::{self, Inst},
    object::{Binding, Object, Relocation, RelocationKind, Symbol},
    profile::Profile,
};
use std::collections::BTreeMap;
fn reg(s: &str, p: char, max: u8) -> Result<u8> {
    let x = s
        .trim()
        .strip_prefix(p)
        .ok_or_else(|| format!("expected {p} register, got {s}"))?
        .parse::<u8>()
        .map_err(|_| format!("bad register {s}"))?;
    if x > max {
        return Err(format!("register {s} out of range"));
    }
    Ok(x)
}
fn number(s: &str) -> Result<i64> {
    let s = s.trim();
    if let Some(x) = s.strip_prefix("0x") {
        i64::from_str_radix(x, 16).map_err(|_| format!("bad immediate {s}"))
    } else {
        s.parse().map_err(|_| format!("bad immediate {s}"))
    }
}
pub(crate) fn parse(s: &str) -> Result<(Inst, Option<String>)> {
    let mut s = s.trim();
    let mut qp = 0;
    if s.starts_with('(') {
        let k = s.find(')').ok_or("missing predicate closing parenthesis")?;
        qp = reg(&s[1..k], 'p', 15)?;
        s = s[k + 1..].trim();
    }
    let (name, args) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
    let mut i = Inst::new(name)?;
    i.qp = qp;
    let clean = args.replace(['=', ',', '[', ']'], " ");
    let a: Vec<_> = clean.split_whitespace().collect();
    let expected = match i.op.format {
        "rrr" | "rri" => 3,
        "cmp" => 4,
        "ri" | "rr" | "load" | "store" | "async" | "wait" | "check" | "bget" | "bset" | "call"
        | "prep" | "lcget" | "lcset" => 2,
        "branch" | "count" | "ret" | "bbranch" | "loopbranch" => 1,
        _ => 0,
    };
    if a.len() != expected {
        return Err(format!(
            "{name}: expected {expected} operands, got {}",
            a.len()
        ));
    }
    let mut label = None;
    match i.op.format {
        "rrr" => {
            let p = if i.op.class == 2 { 'v' } else { 'r' };
            i.rd = reg(a[0], p, 63)?;
            i.ra = reg(a[1], p, 63)?;
            i.rb = reg(a[2], p, 63)?;
        }
        "rri" => {
            i.rd = reg(a[0], 'r', 63)?;
            i.ra = reg(a[1], 'r', 63)?;
            i.imm = number(a[2])?;
        }
        "rr" => {
            i.rd = reg(a[0], 'r', 63)?;
            i.ra = reg(a[1], 'r', 63)?;
        }
        "ri" => {
            i.rd = reg(a[0], 'r', 63)?;
            i.imm = number(a[1])?;
        }
        "cmp" => {
            i.rd = reg(a[0], 'p', 14)?;
            if i.rd < 2 || i.rd % 2 != 0 || reg(a[1], 'p', 15)? != i.rd + 1 {
                return Err(
                    "compare requires even complementary pair p2/p3 through p14/p15".into(),
                );
            }
            i.ra = reg(a[2], 'r', 63)?;
            i.rb = reg(a[3], 'r', 63)?;
        }
        "load" => {
            i.rd = reg(a[0], 'r', 63)?;
            i.ra = reg(a[1], 'r', 63)?;
        }
        "store" => {
            i.ra = reg(a[0], 'r', 63)?;
            i.rd = reg(a[1], 'r', 63)?;
        }
        "async" => {
            i.rd = reg(a[0], 't', 15)?;
            i.ra = reg(a[1], 'r', 63)?;
        }
        "wait" => {
            i.rd = reg(a[0], 'r', 63)?;
            i.ra = reg(a[1], 't', 15)?;
        }
        "check" => {
            i.rd = reg(a[0], 'r', 63)?;
            label = Some(a[1].into());
        }
        "lcget" => {
            i.rd = reg(a[0], 'r', 63)?;
            if a[1] != "LC" {
                return Err("lc.get requires LC".into());
            }
        }
        "lcset" => {
            if a[0] != "LC" {
                return Err("lc.set requires LC".into());
            }
            i.ra = reg(a[1], 'r', 63)?;
        }
        "prep" => {
            i.rd = reg(a[0], 'b', 7)?;
            i.extended = true;
            label = Some(a[1].into());
        }
        "bbranch" => i.rd = reg(a[0], 'b', 7)?,
        "bget" => {
            i.rd = reg(a[0], 'r', 63)?;
            i.ra = reg(a[1], 'b', 7)?;
        }
        "bset" => {
            i.rd = reg(a[0], 'b', 7)?;
            i.ra = reg(a[1], 'r', 63)?;
        }
        "call" => {
            if reg(a[0], 'b', 7)? != 0 {
                return Err("native call requires b0".into());
            }
            label = Some(a[1].into());
        }
        "ret" => {
            if reg(a[0], 'b', 7)? != 0 {
                return Err("native return requires b0".into());
            }
        }
        "branch" | "loopbranch" => {
            label = Some(a[0].into());
        }
        "count" => {
            i.imm = number(a[0])?;
            if i.imm < 1 {
                return Err("nop.n must idle at least one cycle".into());
            }
        }
        _ => {}
    }
    Ok((i, label))
}
type ParsedBundle = (usize, Vec<(Inst, Option<String>)>);
struct Source {
    labels: BTreeMap<String, usize>,
    globals: std::collections::BTreeSet<String>,
    externs: std::collections::BTreeSet<String>,
    bundles: Vec<ParsedBundle>,
}
fn source(src: &str) -> Result<Source> {
    let mut out = Source {
        labels: BTreeMap::new(),
        globals: Default::default(),
        externs: Default::default(),
        bundles: vec![],
    };
    let mut pc = 0;
    for (line_no, line) in src.lines().enumerate() {
        let mut line = line
            .split("//")
            .next()
            .unwrap()
            .split('#')
            .next()
            .unwrap()
            .trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('.') && !line.contains(':') {
            let (directive, name) = line
                .split_once(char::is_whitespace)
                .ok_or_else(|| format!("line {}: expected directive operand", line_no + 1))?;
            let name = name.trim();
            crate::object::validate_name(name)?;
            let set = match directive {
                ".global" | ".globl" => &mut out.globals,
                ".extern" => &mut out.externs,
                _ => {
                    return Err(format!(
                        "line {}: unknown directive {directive}",
                        line_no + 1
                    ));
                }
            };
            set.insert(name.to_string());
            continue;
        }
        if let Some((name, rest)) = line.split_once(':') {
            let name = name.trim();
            crate::object::validate_name(name)?;
            if out.labels.insert(name.to_string(), pc).is_some() {
                return Err(format!("line {}: duplicate label {name}", line_no + 1));
            }
            line = rest.trim();
        }
        if line.is_empty() {
            continue;
        }
        let body = line
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .ok_or_else(|| format!("line {}: expected one brace-delimited bundle", line_no + 1))?;
        let mut entries = vec![];
        for s in body.split(';').filter(|s| !s.trim().is_empty()) {
            let e = parse(s).map_err(|e| format!("line {}: {e}", line_no + 1))?;
            pc += e.0.encode()?.len();
            entries.push(e);
        }
        if entries.is_empty() {
            return Err("empty bundle".into());
        }
        out.bundles.push((pc, entries));
    }
    for name in &out.globals {
        if !out.labels.contains_key(name) {
            return Err(format!("exported symbol {name} is not defined"));
        }
    }
    for name in &out.externs {
        if out.labels.contains_key(name) || out.globals.contains(name) {
            return Err(format!("symbol {name} is both imported and defined"));
        }
    }
    Ok(out)
}
enum Target {
    Displacement(i64),
    Symbol(String, i64),
}
fn target_operand(s: &str, labels: &BTreeMap<String, usize>) -> Result<Target> {
    // LLVM's numeric block labels take precedence over numeric displacements.
    if labels.contains_key(s) {
        return Ok(Target::Symbol(s.into(), 0));
    }
    if let Ok(n) = number(s) {
        return Ok(Target::Displacement(n));
    }
    if let Some((at, sign)) = s
        .char_indices()
        .find(|(n, c)| *n > 0 && matches!(c, '+' | '-'))
    {
        let name = &s[..at];
        crate::object::validate_name(name)?;
        let n = number(&s[at + 1..])?;
        let addend = if sign == '-' {
            n.checked_neg().ok_or("symbol addend overflow")?
        } else {
            n
        };
        return Ok(Target::Symbol(name.into(), addend));
    }
    crate::object::validate_name(s)?;
    Ok(Target::Symbol(s.into(), 0))
}
fn emit(src: &Source, relocatable: bool) -> Result<(Vec<u32>, Vec<Relocation>)> {
    let mut words = vec![];
    let mut relocs = vec![];
    for (end, entries) in &src.bundles {
        let start = words.len();
        for (inst, label) in entries {
            let mut i = inst.clone();
            if let Some(label) = label {
                match target_operand(label, &src.labels)? {
                    Target::Displacement(n) => i.imm = n,
                    Target::Symbol(name, addend) => {
                        if relocatable {
                            if !src.labels.contains_key(&name) && !src.externs.contains(&name) {
                                return Err(format!(
                                    "unknown symbol {name}; declare an import with .extern"
                                ));
                            }
                            relocs.push(Relocation {
                                at: words.len(),
                                symbol: name,
                                addend,
                                kind: if i.op.format == "prep" {
                                    RelocationKind::Prep40
                                } else if i.op.format == "call" {
                                    RelocationKind::Call18
                                } else if matches!(i.op.format, "branch" | "loopbranch") {
                                    RelocationKind::Branch18
                                } else {
                                    RelocationKind::Check12
                                },
                            });
                            i.imm = 0;
                        } else {
                            let target = *src
                                .labels
                                .get(&name)
                                .ok_or_else(|| format!("unknown label {name}"))?
                                as i64;
                            i.imm = target
                                .checked_add(addend)
                                .and_then(|v| v.checked_sub(*end as i64))
                                .ok_or("symbol target overflow")?;
                        }
                    }
                }
            }
            words.extend(i.encode()?);
        }
        if words.len() - start > 12 {
            return Err("bundle exceeds 12 syllables".into());
        }
        *words.last_mut().unwrap() |= 1 << 31;
    }
    isa::decode(&words)?;
    Ok((words, relocs))
}
pub fn assemble(src: &str) -> Result<Vec<u32>> {
    Ok(emit(&source(src)?, false)?.0)
}
pub fn assemble_object(src: &str, profile: Profile) -> Result<Object> {
    let src = source(src)?;
    let (words, relocations) = emit(&src, true)?;
    let mut symbols = src
        .labels
        .iter()
        .map(|(name, &value)| Symbol {
            name: name.clone(),
            value: Some(value),
            binding: if src.globals.contains(name) {
                Binding::Global
            } else {
                Binding::Local
            },
        })
        .collect::<Vec<_>>();
    symbols.extend(src.externs.iter().map(|name| Symbol {
        name: name.clone(),
        value: None,
        binding: Binding::Global,
    }));
    symbols.sort_by(|a, b| (a.binding, &a.name).cmp(&(b.binding, &b.name)));
    let object = Object {
        words,
        symbols,
        relocations,
        profile,
    };
    object.validate()?;
    Ok(object)
}
pub fn disassemble(words: &[u32]) -> Result<String> {
    let mut out = String::new();
    for b in isa::decode(words)? {
        out.push_str(&format!("L{}:\n{{ ", b.pc));
        let mut a = vec![];
        for i in &b.insts {
            let operands = match i.op.format {
                "rrr" => {
                    let p = if i.op.class == 2 { 'v' } else { 'r' };
                    format!("{p}{} = {p}{}, {p}{}", i.rd, i.ra, i.rb)
                }
                "rri" => format!("r{} = r{}, {}", i.rd, i.ra, i.imm),
                "ri" => format!("r{} = {}", i.rd, i.imm),
                "rr" => format!("r{} = r{}", i.rd, i.ra),
                "cmp" => format!("p{}, p{} = r{}, r{}", i.rd, i.rd + 1, i.ra, i.rb),
                "load" => format!("r{} = [r{}]", i.rd, i.ra),
                "store" => format!("[r{}] = r{}", i.ra, i.rd),
                "async" => format!("t{} = [r{}]", i.rd, i.ra),
                "wait" => format!("r{} = t{}", i.rd, i.ra),
                "prep" => format!("b{} = L{}", i.rd, isa::target(&b, i)?),
                "lcget" => format!("r{} = LC", i.rd),
                "lcset" => format!("LC = r{}", i.ra),
                "bbranch" => format!("b{}", i.rd),
                "bget" => format!("r{} = b{}", i.rd, i.ra),
                "bset" => format!("b{} = r{}", i.rd, i.ra),
                "call" => format!("b0 = L{}", isa::target(&b, i)?),
                "ret" => "b0".into(),
                "branch" | "loopbranch" => format!("L{}", isa::target(&b, i)?),
                "check" => format!("r{}, L{}", i.rd, isa::target(&b, i)?),
                "count" => i.imm.to_string(),
                _ => String::new(),
            };
            a.push(
                format!(
                    "{}{} {}",
                    if i.qp == 0 {
                        String::new()
                    } else {
                        format!("(p{}) ", i.qp)
                    },
                    i.op.name,
                    operands
                )
                .trim()
                .to_string(),
            );
        }
        out.push_str(&a.join(" ; "));
        out.push_str(" }\n");
    }
    Ok(out)
}
