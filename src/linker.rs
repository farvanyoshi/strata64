//! Strong code-symbol resolution and bundle-relative relocation, followed by
//! independent binary timing/resource verification. No scheduling/relaxation.
use crate::{
    Result, isa,
    object::{Binding, Object},
    profile::Profile,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub struct Linked {
    pub words: Vec<u32>,
    pub profile: Profile,
    pub bases: Vec<usize>,
    pub symbols: Vec<(usize, String, Binding, usize)>,
}
impl Linked {
    pub fn map(&self, names: &[String]) -> String {
        let hash = self
            .words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .fold(0xcbf29ce484222325u64, |h, b| {
                (h ^ b as u64).wrapping_mul(0x100000001b3)
            });
        let mut out = format!(
            "# STRATA map v1; addresses in syllables\n# profile {} {:016x}\n# code FNV-1a-64 {hash:016x}; {} words\n",
            self.profile.name(),
            self.profile.fingerprint(),
            self.words.len()
        );
        for (n, base) in self.bases.iter().enumerate() {
            out.push_str(&format!(
                "# object {n} base {base} {:?}\n",
                names.get(n).map_or("", String::as_str)
            ));
        }
        out.push_str("# address\tbinding\tobject\tsymbol\n");
        for (n, name, binding, value) in &self.symbols {
            out.push_str(&format!(
                "{value}\t{}\t{n}\t{name}\n",
                if *binding == Binding::Global {
                    "global"
                } else {
                    "local"
                }
            ));
        }
        out
    }
}
pub fn link(objects: &[Object], entry: Option<&str>) -> Result<Linked> {
    let profile = objects
        .first()
        .ok_or("link requires at least one object")?
        .profile;
    let mut words = if entry.is_some() { vec![0] } else { vec![] };
    let mut bases = vec![];
    let mut globals = BTreeMap::new();
    let mut symbols = vec![];
    for (n, o) in objects.iter().enumerate() {
        o.validate().map_err(|e| format!("object {n}: {e}"))?;
        if o.profile != profile {
            return Err(format!(
                "object {n}: profile {} differs from {}",
                o.profile.name(),
                profile.name()
            ));
        }
        if o.words.len() > profile.code_bytes() / 4 - words.len().min(profile.code_bytes() / 4) {
            return Err("linked code exceeds target instruction capacity".into());
        }
        let base = words.len();
        bases.push(base);
        for s in &o.symbols {
            if let Some(v) = s.value {
                if s.binding == Binding::Global
                    && globals.insert(s.name.clone(), base + v).is_some()
                {
                    return Err(format!(
                        "duplicate global definition {} in object {n}",
                        s.name
                    ));
                }
                symbols.push((n, s.name.clone(), s.binding, base + v));
            }
        }
        words.extend_from_slice(&o.words);
    }
    let bundles = isa::decode(&words[usize::from(entry.is_some())..])?;
    let prefix = usize::from(entry.is_some());
    let mut starts: BTreeSet<_> = bundles.iter().map(|b| b.pc + prefix).collect();
    if entry.is_some() {
        starts.insert(0);
    }
    for (n, o) in objects.iter().enumerate() {
        for s in &o.symbols {
            if s.value.is_none() && !globals.contains_key(&s.name) {
                return Err(format!("object {n}: unresolved import {}", s.name));
            }
        }
        let bundles = isa::decode(&o.words)?;
        let mut ends = BTreeMap::new();
        for b in bundles {
            for at in b.pc..b.end {
                ends.insert(at, b.end);
            }
        }
        let values: BTreeMap<_, _> = o
            .symbols
            .iter()
            .map(|s| (s.name.as_str(), s.value))
            .collect();
        for r in &o.relocations {
            let target = if let Some(v) = values[r.symbol.as_str()] {
                bases[n] + v
            } else {
                globals[&r.symbol]
            };
            let target = (target as i128) + i128::from(r.addend);
            if target < 0 || target > usize::MAX as i128 || !starts.contains(&(target as usize)) {
                return Err(format!(
                    "object {n} syllable {}: {}{:+} is not a bundle target",
                    r.at, r.symbol, r.addend
                ));
            }
            let offset = target - (bases[n] + ends[&r.at]) as i128;
            let bits = r.kind.bits();
            let limit = 1i128 << (bits - 1);
            if !(-limit..limit).contains(&offset) {
                return Err(format!(
                    "object {n} syllable {}: {} relocation exceeds signed {bits}-bit range",
                    r.at, r.symbol
                ));
            }
            if r.kind == crate::object::RelocationKind::Prep40 {
                let at = bases[n] + r.at;
                words[at] = (words[at] & !0xfff) | (offset as u32 & 0xfff);
                words[at + 1] =
                    (words[at + 1] & 0xf0000000) | ((offset as u64 >> 12) as u32 & 0x0fffffff);
            } else {
                let mask = (1u32 << bits) - 1;
                let site = &mut words[bases[n] + r.at];
                *site = (*site & !mask) | ((offset as u32) & mask);
            }
        }
    }
    if let Some(entry) = entry {
        let target = *globals
            .get(entry)
            .ok_or_else(|| format!("entry {entry} is not a defined global symbol"))?;
        let mut i = isa::Inst::new("br")?;
        i.imm = target as i64 - 1;
        words[0] = i.encode()?[0] | 1 << 31;
    }
    profile
        .verify(&words)
        .map_err(|e| format!("linked executable: {e}"))?;
    Ok(Linked {
        words,
        profile,
        bases,
        symbols,
    })
}
