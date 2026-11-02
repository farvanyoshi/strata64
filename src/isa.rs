use crate::Result;
use std::sync::OnceLock;
#[derive(Clone, Debug)]
pub struct Op {
    pub name: &'static str,
    pub class: u8,
    pub code: u8,
    pub latency: u64,
    pub format: &'static str,
    pub feature: &'static str,
}
pub fn ops() -> &'static [Op] {
    static OPS: OnceLock<Vec<Op>> = OnceLock::new();
    OPS.get_or_init(|| {
        include_str!("../isa/scalar.tsv")
            .lines()
            .filter(|s| !s.starts_with('#') && !s.is_empty())
            .map(|s| {
                let p: Vec<_> = s.split_whitespace().collect();
                Op {
                    name: p[0],
                    class: p[1].parse().unwrap(),
                    code: p[2].parse().unwrap(),
                    latency: p[3].parse().unwrap(),
                    format: p[4],
                    feature: p[5],
                }
            })
            .collect()
    })
}
pub fn op(name: &str) -> Result<&'static Op> {
    ops()
        .iter()
        .find(|o| o.name == name)
        .ok_or_else(|| format!("unknown instruction {name}"))
}
#[derive(Clone, Debug)]
pub struct Inst {
    pub op: &'static Op,
    pub qp: u8,
    pub rd: u8,
    pub ra: u8,
    pub rb: u8,
    pub imm: i64,
    pub extended: bool,
}
impl Inst {
    pub fn new(name: &str) -> Result<Self> {
        Ok(Self {
            op: op(name)?,
            qp: 0,
            rd: 0,
            ra: 0,
            rb: 0,
            imm: 0,
            extended: false,
        })
    }
    pub fn encode(&self) -> Result<Vec<u32>> {
        if self.qp > 15 || self.rd > 63 || self.ra > 63 || self.rb > 63 {
            return Err("operand out of range".into());
        }
        match self.op.format {
            "lcget" if self.ra != 0 || self.rb != 0 => {
                return Err("invalid lc.get reserved bits".into());
            }
            "lcset" if self.rd != 0 || self.rb != 0 => {
                return Err("invalid lc.set reserved bits".into());
            }
            "bget" if self.ra > 7 || self.rb != 0 => return Err("invalid bget operands".into()),
            "prep" if self.rd > 7 => return Err("invalid preparation register".into()),
            "bbranch" if self.rd > 7 || self.ra != 0 || self.rb != 0 => {
                return Err("invalid register branch operands".into());
            }
            "bset" if self.rd > 7 || self.rb != 0 => return Err("invalid bset operands".into()),
            "ret" if self.rd != 0 || self.ra != 0 || self.rb != 0 => {
                return Err("br.ret requires b0 and zero reserved bits".into());
            }
            _ => {}
        }
        if matches!(
            self.op.format,
            "call" | "ret" | "prep" | "lcset" | "loopbranch"
        ) && self.qp != 0
        {
            return Err("native transfers must be unguarded".into());
        }
        let mut w = (self.op.class as u32) << 28
            | (self.qp as u32) << 24
            | (self.op.code as u32) << 18
            | (self.rd as u32) << 12
            | (self.ra as u32) << 6
            | self.rb as u32;
        let mut ext = vec![];
        if matches!(self.op.format, "rri" | "ri" | "count") {
            if !(-(1i64 << 61)..(1i64 << 61)).contains(&self.imm) {
                return Err(
                    "immediate exceeds signed 62-bit encoding; materialize in pieces".into(),
                );
            }
            w = (w & !63) | (self.imm as u32 & 63);
            if self.extended || !(-32..32).contains(&self.imm) {
                ext.push(0x50000000 | ((self.imm as u64 >> 6) as u32 & 0x0fffffff));
                if !(-(1i64 << 33)..(1i64 << 33)).contains(&self.imm) {
                    ext.push(0x50000000 | ((self.imm as u64 >> 34) as u32 & 0x0fffffff));
                }
            }
        } else if self.op.format == "prep" {
            if !(-(1i64 << 39)..(1i64 << 39)).contains(&self.imm) {
                return Err("preparation offset exceeds signed40".into());
            }
            w = (w & !0xfff) | (self.imm as u32 & 0xfff);
            if self.extended || !(-2048..2048).contains(&self.imm) {
                ext.push(0x50000000 | ((self.imm as u64 >> 12) as u32 & 0x0fffffff));
            }
        } else if matches!(self.op.format, "branch" | "call" | "loopbranch") {
            if !(-(1 << 17)..(1 << 17)).contains(&self.imm) {
                return Err("branch offset out of range".into());
            }
            w = (w & !0x3ffff) | (self.imm as u32 & 0x3ffff);
        } else if self.op.format == "check" {
            if !(-2048..2048).contains(&self.imm) {
                return Err("check offset exceeds signed 12 bits".into());
            }
            w = (w & !0xfff) | (self.imm as u32 & 0xfff);
        }
        let mut out = vec![w];
        out.extend(ext);
        Ok(out)
    }
    pub fn reads(&self) -> Vec<u8> {
        match self.op.format {
            "rrr" | "cmp" => vec![self.ra, self.rb],
            "rri" | "rr" | "load" | "async" | "bset" | "lcset" => vec![self.ra],
            "store" => vec![self.ra, self.rd],
            "check" => vec![self.rd],
            _ => vec![],
        }
    }
    pub fn writes(&self) -> Vec<u8> {
        if matches!(
            self.op.format,
            "rrr" | "rri" | "rr" | "ri" | "load" | "wait" | "bget" | "lcget"
        ) {
            vec![self.rd]
        } else {
            vec![]
        }
    }
    pub fn branch_reads(&self) -> Vec<u8> {
        match self.op.format {
            "bget" => vec![self.ra],
            "ret" => vec![0],
            "bbranch" => vec![self.rd],
            _ => vec![],
        }
    }
    pub fn branch_writes(&self) -> Vec<u8> {
        match self.op.format {
            "bset" | "prep" => vec![self.rd],
            "call" => vec![0],
            _ => vec![],
        }
    }
    pub fn counter_reads(&self) -> bool {
        matches!(self.op.format, "lcget" | "loopbranch")
    }
    pub fn counter_writes(&self) -> bool {
        matches!(self.op.format, "lcset" | "loopbranch")
    }
    pub fn predicates(&self) -> Vec<u8> {
        if self.op.format == "cmp" {
            vec![self.rd, self.rd + 1]
        } else {
            vec![]
        }
    }
}
#[derive(Clone, Debug)]
pub struct Bundle {
    pub pc: usize,
    pub end: usize,
    pub insts: Vec<Inst>,
}
fn sext(v: u64, bits: u32) -> i64 {
    ((v << (64 - bits)) as i64) >> (64 - bits)
}
pub fn decode(words: &[u32]) -> Result<Vec<Bundle>> {
    let mut bundles = vec![];
    let mut pc = 0;
    while pc < words.len() {
        let start = pc;
        let mut insts = vec![];
        let mut stop = false;
        while !stop {
            let w = *words.get(pc).ok_or("unterminated bundle")?;
            pc += 1;
            stop = w >> 31 != 0;
            let class = ((w >> 28) & 7) as u8;
            let code = ((w >> 18) & 63) as u8;
            let o = ops()
                .iter()
                .find(|o| o.class == class && o.code == code)
                .ok_or_else(|| {
                    format!("syllable {}: reserved class/opcode {class}/{code}", pc - 1)
                })?;
            let mut i = Inst {
                op: o,
                qp: ((w >> 24) & 15) as u8,
                rd: ((w >> 12) & 63) as u8,
                ra: ((w >> 6) & 63) as u8,
                rb: (w & 63) as u8,
                imm: sext((w & 63) as u64, 6),
                extended: false,
            };
            if matches!(o.format, "branch" | "call" | "loopbranch") {
                i.imm = sext((w & 0x3ffff) as u64, 18)
            }
            if matches!(o.format, "check" | "prep") {
                i.imm = sext((w & 0xfff) as u64, 12)
            }
            if matches!(
                o.format,
                "bget" | "bset" | "ret" | "bbranch" | "prep" | "lcget" | "lcset" | "loopbranch"
            ) {
                i.encode()?;
            }
            if o.format == "call" && i.qp != 0 {
                return Err("native transfers must be unguarded".into());
            }
            let mut n = 0;
            let base_bits = if o.format == "prep" { 12 } else { 6 };
            let mut value = (w & ((1 << base_bits) - 1)) as u64;
            while !stop && words.get(pc).is_some_and(|x| (x >> 28) & 7 == 5) {
                if !matches!(o.format, "rri" | "ri" | "count" | "prep")
                    || n == 2
                    || (o.format == "prep" && n == 1)
                {
                    return Err(format!("syllable {pc}: illegal extension"));
                }
                let x = words[pc];
                pc += 1;
                stop = x >> 31 != 0;
                value |= ((x & 0x0fffffff) as u64) << (base_bits + n * 28);
                n += 1;
            }
            if n > 0 {
                i.imm = sext(value, base_bits + n * 28);
                i.extended = true;
            }
            insts.push(i);
            if pc - start > 12 {
                return Err(format!("bundle at {start}: more than 12 syllables"));
            }
        }
        bundles.push(Bundle {
            pc: start,
            end: pc,
            insts,
        });
    }
    Ok(bundles)
}
pub fn fingerprint() -> u64 {
    include_bytes!("../isa/scalar.tsv")
        .iter()
        .chain(include_bytes!("../profiles/reference-scalar.json"))
        .fold(0xcbf29ce484222325, |h, b| {
            (h ^ *b as u64).wrapping_mul(0x100000001b3)
        })
}
pub fn target(b: &Bundle, i: &Inst) -> Result<usize> {
    let x = b.end as i64 + i.imm;
    if x < 0 {
        return Err("negative branch target".into());
    }
    Ok(x as usize)
}
