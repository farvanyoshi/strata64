use crate::{
    Result,
    isa::{self, Inst},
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
fn parse(s: &str) -> Result<(Inst, Option<String>)> {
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
        "ri" | "rr" | "load" | "store" | "async" | "wait" | "check" => 2,
        "branch" | "count" => 1,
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
        "branch" => {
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
pub fn assemble(src: &str) -> Result<Vec<u32>> {
    let mut labels = BTreeMap::new();
    let mut bundles = vec![];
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
        if let Some((name, rest)) = line.split_once(':') {
            if name.trim().is_empty() || labels.insert(name.trim().to_string(), pc).is_some() {
                return Err(format!("line {}: duplicate/empty label", line_no + 1));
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
        bundles.push((pc, entries));
    }
    let mut words = vec![];
    for (end, entries) in bundles {
        let start = words.len();
        for (mut i, label) in entries {
            if let Some(label) = label {
                i.imm = if let Some(target) = labels.get(&label) {
                    *target as i64 - end as i64
                } else {
                    number(&label).map_err(|_| format!("unknown label {label}"))?
                };
            }
            words.extend(i.encode()?);
        }
        if words.len() - start > 12 {
            return Err("bundle exceeds 12 syllables".into());
        }
        *words.last_mut().unwrap() |= 1 << 31;
    }
    isa::decode(&words)?;
    Ok(words)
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
                "branch" => format!("L{}", isa::target(&b, i)?),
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
