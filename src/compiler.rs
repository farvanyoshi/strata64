//! Experimental straight SSA-to-STRATA bridge, NOT an LLVM target backend.
//! Only the explicitly checked i64/i1, single-function subset is accepted.
use crate::{Result, asm, verify};
use std::collections::BTreeMap;
#[derive(Default)]
struct Lower {
    regs: BTreeMap<String, u8>,
    next: u8,
    out: String,
}
impl Lower {
    fn emit(&mut self, s: String) {
        self.out.push_str(&format!("{{ {s} }}\n"))
    }
    fn alloc(&mut self, s: &str) -> Result<u8> {
        if let Some(r) = self.regs.get(s) {
            return Ok(*r);
        }
        if self.next >= 60 {
            return Err(
                "SSA bridge exhausted registers; spilling requires the future LLVM backend".into(),
            );
        }
        let r = self.next;
        self.next += 1;
        self.regs.insert(s.into(), r);
        Ok(r)
    }
    fn constant(&mut self, r: u8, v: u64) {
        let x = v as i64;
        if (-(1i64 << 61)..(1i64 << 61)).contains(&x) {
            self.emit(format!("movi r{r} = {x}"))
        } else {
            self.emit(format!("movi r{r} = {}", v >> 32));
            self.emit("movi r63 = 32".into());
            self.emit(format!("shl r{r} = r{r}, r63"));
            self.emit(format!("movi r63 = {}", v & 0xffffffff));
            self.emit(format!("or r{r} = r{r}, r63"));
        }
    }
    fn value(&mut self, v: &str, scratch: u8) -> Result<u8> {
        let v = v.trim();
        if v.starts_with('%') {
            self.regs
                .get(v)
                .copied()
                .ok_or_else(|| format!("undefined SSA value {v}"))
        } else {
            let x = match v {
                "true" => 1,
                "false" => 0,
                _ => v
                    .parse::<i64>()
                    .map(|x| x as u64)
                    .or_else(|_| v.parse::<u64>())
                    .map_err(|_| format!("unsupported LLVM operand {v}"))?,
            };
            self.constant(scratch, x);
            Ok(scratch)
        }
    }
}
fn label(s: &str) -> String {
    s.trim().trim_start_matches('%').to_string()
}
fn operand(s: &str) -> &str {
    s.split_whitespace().last().unwrap_or("")
}
pub fn lower_llvm(src: &str, entry: &str) -> Result<String> {
    let lines: Vec<_> = src.lines().collect();
    let start = lines
        .iter()
        .position(|s| s.trim_start().starts_with("define ") && s.contains(&format!("@{entry}(")))
        .ok_or_else(|| format!("LLVM function {entry} not found"))?;
    let header = lines[start];
    let prefix = header.split('@').next().unwrap();
    if !prefix.split_whitespace().any(|x| x == "i64") {
        return Err("SSA bridge requires an i64 return value".into());
    }
    let args = header.split_once('(').unwrap().1.split(')').next().unwrap();
    let mut l = Lower {
        next: 16,
        ..Default::default()
    };
    for (n, arg) in args.split(',').filter(|s| !s.trim().is_empty()).enumerate() {
        if n >= 8 || !arg.split_whitespace().any(|x| x == "i64") {
            return Err("SSA bridge accepts at most eight i64 arguments".into());
        }
        l.regs.insert(operand(arg).into(), 8 + n as u8);
    }
    let implicit_entry = l
        .regs
        .keys()
        .filter_map(|v| v.strip_prefix('%').and_then(|x| x.parse::<usize>().ok()))
        .max()
        .map_or(0, |x| x + 1)
        .to_string();
    let mut blocks: Vec<(String, Vec<String>)> = vec![(implicit_entry, vec![])];
    for line in &lines[start + 1..] {
        let line = line.split(';').next().unwrap().trim();
        if line == "}" {
            break;
        }
        if line.is_empty() {
            continue;
        }
        if line.ends_with(':') {
            let name = line.trim_end_matches(':');
            if blocks.len() == 1 && blocks[0].1.is_empty() {
                blocks[0].0 = name.into()
            } else {
                blocks.push((name.into(), vec![]))
            }
        } else {
            blocks.last_mut().unwrap().1.push(line.into());
        }
    }
    for (_, body) in &blocks {
        for line in body {
            if let Some((dst, _)) = line.split_once(" = ") {
                if l.regs.contains_key(dst) {
                    return Err(format!("duplicate SSA definition {dst}"));
                }
                l.alloc(dst)?;
            }
        }
    }
    let mut phis: BTreeMap<String, Vec<(u8, String, String)>> = BTreeMap::new();
    for (name, body) in &blocks {
        for line in body {
            if let Some((dst, rhs)) = line.split_once(" = phi ") {
                if !rhs.starts_with("i64 ") {
                    return Err("only i64 PHIs supported".into());
                }
                let rd = l.regs[dst];
                for part in rhs.split('[').skip(1) {
                    let pair = part.split(']').next().ok_or("bad PHI")?;
                    let (v, pred) = pair.split_once(',').ok_or("bad PHI pair")?;
                    phis.entry(name.clone())
                        .or_default()
                        .push((rd, v.trim().into(), label(pred)));
                }
            }
        }
    }
    let mut edges: Vec<(String, String, String)> = vec![];
    for (name, body) in &blocks {
        l.out.push_str(&format!("{name}:\n"));
        for line in body {
            if line.contains(" = phi ") {
                continue;
            }
            if let Some(rhs) = line.strip_prefix("ret i64 ") {
                let r = l.value(operand(rhs), 60)?;
                l.emit(format!("mov r8 = r{r}"));
                l.emit("halt".into());
                continue;
            }
            if let Some(rhs) = line.strip_prefix("br ") {
                let edge = |dest: &str, edges: &mut Vec<(String, String, String)>| {
                    let dest = label(dest);
                    let edge = format!("edge_{}", edges.len());
                    edges.push((edge.clone(), name.clone(), dest));
                    edge
                };
                if let Some(dest) = rhs.strip_prefix("label ") {
                    let dest = edge(dest, &mut edges);
                    l.emit(format!("br {dest}"));
                } else if let Some(rest) = rhs.strip_prefix("i1 ") {
                    let p: Vec<_> = rest.split(',').collect();
                    if p.len() != 3 {
                        return Err("malformed LLVM branch".into());
                    }
                    let r = l.value(p[0], 60)?;
                    let yes = edge(operand(p[1]), &mut edges);
                    let no = edge(operand(p[2]), &mut edges);
                    l.emit(format!("cmp.eq p2, p3 = r{r}, r0"));
                    l.emit(format!("(p3) br {yes}"));
                    l.emit(format!("br {no}"));
                } else {
                    return Err("unsupported LLVM branch".into());
                }
                continue;
            }
            let (dst, rhs) = line
                .split_once(" = ")
                .ok_or_else(|| format!("unsupported LLVM statement: {line}"))?;
            let rd = l.regs[dst];
            if let Some(rest) = rhs.strip_prefix("icmp ") {
                let (cond, rest) = rest.split_once(' ').ok_or("bad icmp")?;
                let rest = rest
                    .strip_prefix("i64 ")
                    .ok_or("only i64 comparisons supported")?;
                let (a, b) = rest.split_once(',').ok_or("bad icmp operands")?;
                let ra = l.value(a, 60)?;
                let rb = l.value(b, 61)?;
                let (op, swap, invert) = match cond {
                    "eq" => ("cmp.eq", false, false),
                    "ne" => ("cmp.eq", false, true),
                    "slt" => ("cmp.lt", false, false),
                    "sgt" => ("cmp.lt", true, false),
                    "sle" => ("cmp.lt", true, true),
                    "sge" => ("cmp.lt", false, true),
                    "ult" => ("cmp.ltu", false, false),
                    "ugt" => ("cmp.ltu", true, false),
                    "ule" => ("cmp.ltu", true, true),
                    "uge" => ("cmp.ltu", false, true),
                    _ => return Err("unsupported icmp".into()),
                };
                let (a, b) = if swap { (rb, ra) } else { (ra, rb) };
                l.emit(format!("{op} p2, p3 = r{a}, r{b}"));
                l.emit(format!("movi r{rd} = 0"));
                l.emit(format!("(p{}) movi r{rd} = 1", if invert { 3 } else { 2 }));
                continue;
            }
            if let Some(rest) = rhs.strip_prefix("select i1 ") {
                let p: Vec<_> = rest.split(',').collect();
                if p.len() != 3
                    || !p[1].trim().starts_with("i64 ")
                    || !p[2].trim().starts_with("i64 ")
                {
                    return Err("only i64 select supported".into());
                }
                let c = l.value(p[0], 60)?;
                l.emit(format!("cmp.eq p2, p3 = r{c}, r0"));
                let a = l.value(operand(p[1]), 60)?;
                let b = l.value(operand(p[2]), 61)?;
                l.emit(format!("(p3) mov r{rd} = r{a} ; (p2) mov r{rd} = r{b}"));
                continue;
            }
            if let Some(rest) = rhs.strip_prefix("zext i1 ") {
                let v = rest.strip_suffix(" to i64").ok_or("unsupported zext")?;
                let r = l.value(v, 60)?;
                l.emit(format!("mov r{rd} = r{r}"));
                continue;
            }
            let (op, rest) = rhs.split_once(' ').ok_or("bad LLVM instruction")?;
            let mut rest = rest;
            while let Some(r) = rest
                .strip_prefix("nuw ")
                .or_else(|| rest.strip_prefix("nsw "))
                .or_else(|| rest.strip_prefix("exact "))
            {
                rest = r;
            }
            let rest = rest
                .strip_prefix("i64 ")
                .ok_or_else(|| format!("unsupported LLVM type/instruction: {rhs}"))?;
            let (a, b) = rest.split_once(',').ok_or("bad binary operands")?;
            let ra = l.value(a, 60)?;
            let rb = l.value(b, 61)?;
            let op = match op {
                "add" => "add",
                "sub" => "sub",
                "mul" => "mul",
                "and" => "and",
                "or" => "or",
                "xor" => "xor",
                "shl" => "shl",
                "lshr" => "shr",
                "ashr" => "sra",
                _ => return Err(format!("unsupported LLVM opcode {op}")),
            };
            l.emit(format!("{op} r{rd} = r{ra}, r{rb}"));
            if op == "mul" {
                l.emit("nop.n 2".into())
            }
        }
    }
    for (edge, pred, dest) in edges {
        if !blocks.iter().any(|(n, _)| n == &dest) {
            return Err(format!("unknown LLVM block {dest}"));
        }
        l.out.push_str(&format!("{edge}:\n"));
        let mut copies = vec![];
        if let Some(phi) = phis.get(&dest) {
            for (rd, v, p) in phi {
                if p == &pred {
                    copies.push((*rd, v.clone()))
                }
            }
        }
        if copies.len() > 7 {
            return Err("more than seven simultaneous PHI copies".into());
        }
        for (n, (_, v)) in copies.iter().enumerate() {
            let r = l.value(v, 60)?;
            l.emit(format!("mov r{} = r{r}", n + 1));
        }
        for (n, (rd, _)) in copies.iter().enumerate() {
            l.emit(format!("mov r{rd} = r{}", n + 1));
        }
        l.emit(format!("br {dest}"));
    }
    l.out = crate::schedule::compiler_regions(&l.out)?;
    let words = asm::assemble(&l.out)?;
    verify::verify(&words)?;
    Ok(l.out)
}
