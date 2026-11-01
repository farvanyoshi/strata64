//! Local dependency/resource list scheduling for compiler-generated scalar regions.
//! Explicit user assembly is never rescheduled. Labels and branches delimit regions.
use crate::{
    Result, asm,
    isa::{self, Inst},
};
fn intersects(a: &[u8], b: &[u8]) -> bool {
    a.iter().any(|x| *x != 0 && b.contains(x))
}
fn flush(region: &mut Vec<Inst>, out: &mut String) -> Result<()> {
    if region.is_empty() {
        return Ok(());
    }
    let n = region.len();
    let mut deps: Vec<Vec<(usize, u64)>> = vec![vec![]; n];
    for i in 0..n {
        for j in 0..i {
            let a = &region[j];
            let b = &region[i];
            let raw = intersects(&a.writes(), &b.reads()) || a.predicates().contains(&b.qp);
            let waw = intersects(&a.writes(), &b.writes())
                || intersects(&a.predicates(), &b.predicates());
            let war = intersects(&a.reads(), &b.writes()) || b.predicates().contains(&a.qp);
            if raw || waw || war {
                deps[i].push((j, if raw || waw { a.op.latency } else { 0 }));
            }
        }
    }
    let mut done = vec![None; n];
    let mut remaining = n;
    let mut cycle = 0;
    let mut quiet = 0;
    while remaining > 0 {
        let mut selected = vec![];
        let mut slots = [0usize; 5];
        let mut syllables = 0;
        for i in 0..n {
            if done[i].is_some() {
                continue;
            }
            let class = region[i].op.class as usize;
            let size = region[i].encode()?.len();
            if slots[class] >= [2, 2, 2, 1, 1][class] || syllables + size > 12 {
                continue;
            }
            if deps[i]
                .iter()
                .any(|(j, d)| done[*j].is_none_or(|t| cycle < t + d))
            {
                continue;
            }
            // Results are read before any writes. Preserve the same-bundle
            // duplicate-destination prohibition even for zero-latency edges.
            if selected.iter().any(|j: &usize| {
                intersects(&region[*j].writes(), &region[i].writes())
                    || intersects(&region[*j].predicates(), &region[i].predicates())
            }) {
                continue;
            }
            done[i] = Some(cycle);
            remaining -= 1;
            quiet = quiet.max(cycle + region[i].op.latency);
            slots[class] += 1;
            syllables += size;
            selected.push(i);
        }
        if selected.is_empty() {
            out.push_str("{ nop.n 1 }\n");
        } else {
            selected.sort_by_key(|i| region[*i].op.class);
            let mut words = vec![];
            for i in selected {
                words.extend(region[i].encode()?)
            }
            *words.last_mut().unwrap() |= 1 << 31;
            let text = asm::disassemble(&words)?;
            out.push_str(text.split_once('\n').unwrap().1);
        }
        cycle += 1;
    }
    if quiet > cycle {
        out.push_str(&format!("{{ nop.n {} }}\n", quiet - cycle));
    }
    region.clear();
    Ok(())
}
pub fn compiler_regions(src: &str) -> Result<String> {
    let mut out = String::new();
    let mut region = vec![];
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.ends_with(':') {
            flush(&mut region, &mut out)?;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if line.contains("nop.n") {
            continue;
        }
        if line.contains("br ") || line.contains("halt") {
            flush(&mut region, &mut out)?;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let words = asm::assemble(line)?;
        let bundles = isa::decode(&words)?;
        for i in &bundles[0].insts {
            if i.op.class != 1 && i.op.class != 3 {
                return Err("scheduler only supports pure scalar regions".into());
            }
            region.push(i.clone());
        }
    }
    flush(&mut region, &mut out)?;
    Ok(out)
}
