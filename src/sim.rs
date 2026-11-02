use crate::{
    Result,
    isa::{self},
    verify,
};
use std::collections::BTreeMap;
#[derive(Clone, Debug)]
pub struct Config {
    pub timed: bool,
    pub wait_cycles: u64,
    pub external_latency: u64,
    pub max_cycles: u64,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            timed: false,
            wait_cycles: 600,
            external_latency: 20,
            max_cycles: 1000000,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    pub cycle: u64,
    pub pc: usize,
    pub writes: Vec<(u8, u64, bool)>,
}
#[derive(Clone, Debug)]
struct Alias {
    reg: u8,
    addr: usize,
    size: usize,
}
#[derive(Clone, Debug)]
struct Tag {
    ready: u64,
    value: u64,
}
#[derive(Clone, Debug)]
enum Effect {
    Counter(u64),
    Prepare(u8, usize, u64, [u32; 12], u8),
    Branch(u8, u64),
    Reg(u8, u64, bool),
    Pred(u8, bool, bool),
    Store(usize, Vec<u8>),
    Buffered(usize, Vec<u8>),
    Alias(u8, usize, usize),
    Commit(Vec<(usize, Vec<u8>)>),
    Forget(u8),
}
#[derive(Clone, Debug)]
struct Prepared {
    target: usize,
    ready: u64,
    words: [u32; 12],
    length: u8,
}
#[derive(Clone, Debug)]
struct Pending {
    at: u64,
    effect: Effect,
}
#[derive(Clone, Debug)]
pub struct Machine {
    pub r: [u64; 64],
    pub b: [u64; 8],
    pub lc: u64,
    loop_started: bool,
    loop_interval: Option<(usize, usize)>,
    loop_cache: [Option<(usize, u32)>; 128],
    pub poison: [bool; 64],
    pub p: [bool; 16],
    pub ls: Vec<u8>,
    pub global: Vec<u8>,
    pub cycle: u64,
    pub trace: Vec<Trace>,
    pub issued: u64,
    pub operations: u64,
    pub memory_bytes: u64,
    pub fault: Option<crate::fault::Fault>,
    saved_program: Vec<u32>,
    prepared: [Option<Prepared>; 8],
    pub fetch: crate::control::FetchCounters,
    pending: Vec<Pending>,
    tags: [Option<Tag>; 16],
    act: Vec<Alias>,
    ssb: Vec<(usize, Vec<u8>)>,
    pub config: Config,
}
impl Machine {
    pub fn new(config: Config) -> Self {
        let mut p = [false; 16];
        p[0] = true;
        Self {
            r: [0; 64],
            b: [0; 8],
            lc: 0,
            loop_started: false,
            loop_interval: None,
            loop_cache: [None; 128],
            poison: [false; 64],
            p,
            ls: vec![0; 524288],
            global: vec![0; 32 * 1024 * 1024],
            cycle: 0,
            trace: vec![],
            issued: 0,
            operations: 0,
            memory_bytes: 0,
            fault: None,
            saved_program: vec![],
            prepared: std::array::from_fn(|_| None),
            fetch: Default::default(),
            pending: vec![],
            tags: std::array::from_fn(|_| None),
            act: vec![],
            ssb: vec![],
            config,
        }
    }
    fn invalidate(&mut self, addr: usize, size: usize) {
        self.act
            .retain(|x| !(addr < x.addr + x.size && x.addr < addr + size))
    }
    fn complete(&mut self) -> Vec<(u8, u64, bool)> {
        let mut writes = vec![];
        let mut due = vec![];
        self.pending.retain(|p| {
            if p.at <= self.cycle {
                due.push(p.effect.clone());
                false
            } else {
                true
            }
        });
        for e in due {
            match e {
                Effect::Counter(v) => {
                    self.lc = v;
                    writes.push((72, v, false));
                }
                Effect::Prepare(r, target, ready, words, length) => {
                    self.b[r as usize] = target as u64;
                    self.prepared[r as usize] = Some(Prepared {
                        target,
                        ready,
                        words,
                        length,
                    });
                    writes.push((64 + r, target as u64, false));
                }
                Effect::Branch(r, v) => {
                    self.prepared[r as usize] = None;
                    self.b[r as usize] = v;
                    writes.push((64 + r, v, false));
                }
                Effect::Forget(r) => self.act.retain(|x| x.reg != r),
                Effect::Reg(r, v, p) => {
                    if r != 0 {
                        self.r[r as usize] = v;
                        self.poison[r as usize] = p;
                        writes.push((r, v, p));
                    }
                }
                Effect::Pred(p, a, b) => {
                    self.p[p as usize] = a;
                    self.p[p as usize + 1] = b
                }
                Effect::Store(a, v) => {
                    self.invalidate(a, v.len());
                    self.ls[a..a + v.len()].copy_from_slice(&v)
                }
                Effect::Buffered(a, v) => {
                    self.invalidate(a, v.len());
                    self.ssb.push((a, v));
                }
                Effect::Alias(r, a, size) => {
                    self.act.retain(|x| x.reg != r);
                    if self.act.len() == 32 {
                        self.act.remove(0);
                    }
                    self.act.push(Alias {
                        reg: r,
                        addr: a,
                        size,
                    });
                }
                Effect::Commit(stores) => {
                    for (a, v) in stores {
                        self.invalidate(a, v.len());
                        self.ls[a..a + v.len()].copy_from_slice(&v)
                    }
                }
            }
        }
        writes
    }
    fn advance(&mut self, n: u64, pc: usize) -> Result<()> {
        if self.cycle.saturating_add(n) > self.config.max_cycles {
            return Err("cycle limit exceeded".into());
        }
        for _ in 0..n {
            self.cycle += 1;
            let writes = self.complete();
            if !writes.is_empty() {
                self.trace.push(Trace {
                    cycle: self.cycle,
                    pc,
                    writes,
                });
            }
        }
        Ok(())
    }
    pub fn run(&mut self, words: &[u32]) -> Result<()> {
        if self.fault.is_some() {
            return Err("saved fault requires service and resume".into());
        }
        verify::verify(words)?;
        self.prepared = std::array::from_fn(|_| None);
        self.fetch = crate::control::FetchCounters {
            primary: 1,
            ..Default::default()
        };
        self.lc = 0;
        self.loop_started = false;
        self.loop_interval = None;
        self.loop_cache = [None; 128];
        self.saved_program = words.to_vec();
        self.drive(words, 0)
    }
    pub fn service_fault(&mut self, handler: impl FnOnce(&mut Self)) -> Result<()> {
        if self.fault.is_none() {
            return Err("no saved fault".into());
        }
        handler(self);
        Ok(())
    }
    pub fn repair_local(&mut self, address: usize, data: &[u8]) -> Result<()> {
        if self.fault.is_none() {
            return Err("repair requires a drained saved fault".into());
        }
        if address
            .checked_add(data.len())
            .is_none_or(|end| end > self.ls.len())
        {
            return Err("repair outside local store".into());
        }
        self.invalidate(address, data.len());
        self.ls[address..address + data.len()].copy_from_slice(data);
        Ok(())
    }
    pub fn repair_register(&mut self, register: u8, value: u64) -> Result<()> {
        if self.fault.is_none() {
            return Err("repair requires a drained saved fault".into());
        }
        if register > 63 {
            return Err("invalid repair register".into());
        }
        if register != 0 {
            self.r[register as usize] = value;
            self.poison[register as usize] = false;
            self.act.retain(|record| record.reg != register);
        }
        Ok(())
    }
    pub fn run_program(&mut self, program: &crate::program::VerifiedProgram) -> Result<()> {
        self.ls.resize(program.profile().local_bytes(), 0);
        self.run(program.words())
    }
    pub fn repair_branch_register(&mut self, register: u8, value: u64) -> Result<()> {
        if self.fault.is_none() {
            return Err("repair requires a drained saved fault".into());
        }
        if register > 7 {
            return Err("invalid branch register".into());
        }
        self.prepared[register as usize] = None;
        self.b[register as usize] = value;
        Ok(())
    }
    pub fn repair_counter(&mut self, value: u64) -> Result<()> {
        if self.fault.is_none() || !self.pending.is_empty() {
            return Err("counter repair requires drained fault".into());
        }
        self.lc = value;
        Ok(())
    }
    pub fn loop_snapshot(&self) -> crate::control::LoopSnapshot {
        let mut s = crate::control::LoopSnapshot {
            started: self.loop_started,
            interval: self.loop_interval,
            ..Default::default()
        };
        for (n, e) in self.loop_cache.iter().enumerate() {
            if let Some((pc, w)) = e {
                s.tags[n] = Some(*pc);
                s.words[n] = *w;
            }
        }
        s
    }
    pub fn prepared_snapshot(&self) -> [crate::control::PreparedSnapshot; 8] {
        std::array::from_fn(|k| {
            self.prepared[k]
                .as_ref()
                .map(|p| crate::control::PreparedSnapshot {
                    target: Some(p.target),
                    remaining: p.ready.saturating_sub(self.cycle).min(4) as u8,
                    length: if self.cycle >= p.ready { p.length } else { 0 },
                    words: if self.cycle >= p.ready {
                        p.words
                    } else {
                        [0; 12]
                    },
                })
                .unwrap_or_default()
        })
    }
    fn ready_target(&self, target: usize) -> bool {
        self.prepared
            .iter()
            .flatten()
            .any(|p| p.target == target && self.cycle >= p.ready)
    }
    pub fn resume(&mut self, words: &[u32]) -> Result<()> {
        if words != self.saved_program {
            return Err("restart requires identical verified executable".into());
        }
        verify::verify(words)?;
        let fault = self.fault.take().ok_or("no saved fault")?;
        self.fetch.primary += 1;
        self.drive(words, fault.pc)
    }
    fn drive(&mut self, words: &[u32], entry: usize) -> Result<()> {
        let result = self.execute(words, entry);
        if let Err(reason) = &result
            && crate::fault::architectural(reason)
        {
            let pc = self.trace.last().map(|t| t.pc).unwrap_or(entry);
            let issue_cycle = self.cycle;
            let at = self
                .pending
                .iter()
                .map(|p| p.at)
                .max()
                .unwrap_or(self.cycle);
            self.advance(at.saturating_sub(self.cycle), pc)?;
            self.fault = Some(crate::fault::Fault {
                cause: crate::fault::cause(reason),
                pc,
                reason: reason
                    .strip_prefix(&format!("pc {pc}: "))
                    .unwrap_or(reason)
                    .to_string(),
                issue_cycle,
                ready_cycle: self.cycle,
            });
        }
        result
    }
    fn execute(&mut self, words: &[u32], entry: usize) -> Result<()> {
        let bundles = verify::verify(words)?;
        let control = crate::program::ControlFlowMetadata::derive(&bundles)?;
        self.r[0] = 0;
        self.poison[0] = false;
        let map: BTreeMap<_, _> = bundles.iter().enumerate().map(|(n, b)| (b.pc, n)).collect();
        let mut n = *map.get(&entry).ok_or("invalid restart PC")?;
        loop {
            let b = &bundles[n];
            self.trace.push(Trace {
                cycle: self.cycle,
                pc: b.pc,
                writes: vec![],
            });
            let mut next = if n + 1 < bundles.len() {
                Some(n + 1)
            } else {
                None
            };
            let mut duration = 1;
            let mut fast_fetch = false;
            let mut preparation = false;
            let mut counted_start = false;
            let mut counted_interval = None;
            let mut effects = vec![];
            let mut tag_issue = vec![];
            let mut tag_wait = vec![];
            let mut abort = false;
            let mut commit = false;
            let mut accesses = vec![];
            let mut bytes = 0;
            // Prepare all operations against one snapshot. No changes until every
            // issue-time check succeeds: faults cancel the entire bundle.
            for i in &b.insts {
                if !self.p[i.qp as usize] {
                    continue;
                }
                if i.op.name != "ld.c" {
                    for r in i.writes() {
                        effects.push(Pending {
                            at: self.cycle + 1,
                            effect: Effect::Forget(r),
                        });
                    }
                }
                let a = self.r[i.ra as usize];
                let z = self.r[i.rb as usize];
                let poison = self.poison[i.ra as usize] || self.poison[i.rb as usize];
                let mut reg = None;
                let mut effect = None;
                match i.op.name {
                    "add" => reg = Some((a.wrapping_add(z), poison)),
                    "sub" => reg = Some((a.wrapping_sub(z), poison)),
                    "and" => reg = Some((a & z, poison)),
                    "or" => reg = Some((a | z, poison)),
                    "xor" => reg = Some((a ^ z, poison)),
                    "shl" => reg = Some((a << (z & 63), poison)),
                    "shr" => reg = Some((a >> (z & 63), poison)),
                    "sra" => reg = Some((((a as i64) >> (z & 63)) as u64, poison)),
                    "mul" => reg = Some((a.wrapping_mul(z), poison)),
                    "mulhu" => reg = Some((((a as u128 * z as u128) >> 64) as u64, poison)),
                    "mulhs" => {
                        reg = Some((
                            (((a as i64 as i128) * (z as i64 as i128)) >> 64) as u64,
                            poison,
                        ))
                    }
                    "addi" => {
                        reg = Some((a.wrapping_add(i.imm as u64), self.poison[i.ra as usize]))
                    }
                    "movi" => reg = Some((i.imm as u64, false)),
                    "mov" => reg = Some((a, self.poison[i.ra as usize])),
                    "popc" => reg = Some((a.count_ones() as u64, self.poison[i.ra as usize])),
                    "clz" => reg = Some((a.leading_zeros() as u64, self.poison[i.ra as usize])),
                    "ctz" => reg = Some((a.trailing_zeros() as u64, self.poison[i.ra as usize])),
                    "bswap" => reg = Some((a.swap_bytes(), self.poison[i.ra as usize])),
                    "cmp.eq" | "cmp.lt" | "cmp.ltu" => {
                        let v = match i.op.name {
                            "cmp.eq" => a == z,
                            "cmp.lt" => (a as i64) < z as i64,
                            _ => a < z,
                        };
                        effect = Some(Effect::Pred(i.rd, !poison && v, !poison && !v));
                    }
                    "crc32c" => {
                        let mut c = a as u32;
                        for byte in z.to_le_bytes() {
                            c ^= byte as u32;
                            for _ in 0..8 {
                                c = (c >> 1) ^ if c & 1 != 0 { 0x82f63b78 } else { 0 };
                            }
                        }
                        reg = Some((c as u64, poison));
                    }
                    "hmix" => {
                        let t = ((a ^ z) as u128) * 0x9e3779b97f4a7c15u128;
                        reg = Some(((t as u64) ^ (t >> 64) as u64, poison));
                    }
                    "clmul" | "clmulh" => {
                        let mut t = 0u128;
                        for k in 0..64 {
                            if z >> k & 1 != 0 {
                                t ^= (a as u128) << k
                            }
                        }
                        reg = Some((
                            (if i.op.name == "clmul" { t } else { t >> 64 }) as u64,
                            poison,
                        ));
                    }
                    "pext" | "pdep" => {
                        let mut out = 0;
                        let mut k = 0;
                        for bit in 0..64 {
                            if z >> bit & 1 != 0 {
                                if i.op.name == "pext" {
                                    out |= ((a >> bit) & 1) << k
                                } else {
                                    out |= ((a >> k) & 1) << bit
                                }
                                k += 1
                            }
                        }
                        reg = Some((out, poison));
                    }
                    "varint.d" => {
                        if poison {
                            reg = Some((0, true));
                        } else {
                            let mut v = 0;
                            let mut done = false;
                            let data = (a as u128) | ((z as u128) << 64);
                            for k in 0..10 {
                                let byte = (data >> (k * 8)) as u8;
                                if k == 9 && byte > 1 {
                                    return Err(format!("pc {}: varint overflow", b.pc));
                                }
                                v |= ((byte & 127) as u64) << (k * 7);
                                if byte & 128 == 0 {
                                    done = true;
                                    break;
                                }
                            }
                            if !done {
                                return Err("incomplete varint".into());
                            }
                            reg = Some((v, false));
                        }
                    }
                    "ld.lsd" | "ld.lsw" | "ld.lsb.u" | "ld.s" | "ld.a" | "ld.c" => {
                        let size = match i.op.name {
                            "ld.lsw" => 4,
                            "ld.lsb.u" => 1,
                            _ => 8,
                        };
                        if self.poison[i.ra as usize] {
                            return Err("poisoned address".into());
                        }
                        let address = self.address(a, size, self.ls.len(), false);
                        let addr = match address {
                            Ok(x) => x,
                            Err(e) => {
                                if i.op.name == "ld.s" {
                                    reg = Some((0, true));
                                    if let Some((v, p)) = reg {
                                        effects.push(Pending {
                                            at: self.cycle + i.op.latency,
                                            effect: Effect::Reg(i.rd, v, p),
                                        })
                                    }
                                    continue;
                                } else {
                                    return Err(format!("pc {}: {e}", b.pc));
                                }
                            }
                        };
                        accesses.push((addr, size, false));
                        bytes += size as u64;
                        if i.op.name == "ld.c"
                            && self
                                .act
                                .iter()
                                .any(|x| x.reg == i.rd && x.addr == addr && x.size == size)
                        { /* still reserve the fixed destination latency */
                        } else {
                            let mut v = [0u8; 8];
                            v[..size].copy_from_slice(&self.ls[addr..addr + size]);
                            for (a, data) in &self.ssb {
                                for (k, byte) in data.iter().enumerate() {
                                    if *a + k >= addr && *a + k < addr + size {
                                        v[*a + k - addr] = *byte
                                    }
                                }
                            }
                            let mut v = u64::from_le_bytes(v);
                            if size == 4 {
                                v = (v as u32 as i32 as i64) as u64
                            }
                            reg = Some((v, false));
                        }
                        if i.op.name == "ld.a" {
                            effects.push(Pending {
                                at: self.cycle + 1,
                                effect: Effect::Alias(i.rd, addr, size),
                            })
                        }
                    }
                    "st.lsd" | "st.lsw" | "st.lsb" | "st.s" => {
                        let size = match i.op.name {
                            "st.lsw" => 4,
                            "st.lsb" => 1,
                            _ => 8,
                        };
                        let addr =
                            self.address(a, size, self.ls.len(), self.poison[i.ra as usize])?;
                        if self.poison[i.rd as usize] {
                            return Err("store of poisoned value".into());
                        }
                        let data = self.r[i.rd as usize].to_le_bytes()[..size].to_vec();
                        accesses.push((addr, size, true));
                        bytes += size as u64;
                        effect = Some(if i.op.name == "st.s" {
                            Effect::Buffered(addr, data)
                        } else {
                            Effect::Store(addr, data)
                        });
                    }
                    "scommit" => {
                        effect = Some(Effect::Commit(self.ssb.clone()));
                        commit = true;
                    }
                    "sabort" => abort = true,
                    "ldg.async" => {
                        let addr =
                            self.address(a, 8, self.global.len(), self.poison[i.ra as usize])?;
                        let v = u64::from_le_bytes(self.global[addr..addr + 8].try_into().unwrap());
                        tag_issue.push((
                            i.rd,
                            Tag {
                                ready: self
                                    .cycle
                                    .checked_add(self.config.external_latency)
                                    .ok_or("completion time overflow")?,
                                value: v,
                            },
                        ));
                        bytes += 8;
                    }
                    "ldg.wait" => {
                        let t = self.tags[i.ra as usize]
                            .as_ref()
                            .ok_or("wait on missing tag")?;
                        duration = if self.config.timed {
                            if t.ready
                                > self
                                    .cycle
                                    .checked_add(self.config.wait_cycles.max(1))
                                    .ok_or("deadline overflow")?
                            {
                                return Err("Mode T deadline miss".into());
                            }
                            self.config.wait_cycles.max(1)
                        } else {
                            t.ready.saturating_sub(self.cycle).max(1)
                        };
                        effects.push(Pending {
                            at: self.cycle + duration,
                            effect: Effect::Reg(i.rd, t.value, false),
                        });
                        tag_wait.push(i.ra);
                    }
                    "fence" => {
                        duration = if self.config.timed {
                            self.config.wait_cycles.max(1)
                        } else {
                            1
                        }
                    }
                    "lc.get" => reg = Some((self.lc, false)),
                    "lc.set" => {
                        if self.poison[i.ra as usize] {
                            return Err("poisoned counter source".into());
                        }
                        effect = Some(Effect::Counter(a));
                        counted_start = true;
                    }
                    "br.cloop" => {
                        counted_start = true;
                        if self.lc != 0 {
                            let target = isa::target(b, i)?;
                            effect = Some(Effect::Counter(self.lc - 1));
                            next = Some(map[&target]);
                            counted_interval = Some((target, b.end));
                        }
                    }
                    "bget" => reg = Some((self.b[i.ra as usize], false)),
                    "bset" => {
                        if self.poison[i.ra as usize] {
                            return Err("poisoned branch-register source".into());
                        }
                        effect = Some(Effect::Branch(i.rd, a));
                    }
                    "bprep" => {
                        let target = isa::target(b, i)?;
                        let tb = &bundles[map[&target]];
                        let mut data = [0; 12];
                        data[..tb.end - tb.pc].copy_from_slice(&words[tb.pc..tb.end]);
                        effect = Some(Effect::Prepare(
                            i.rd,
                            target,
                            self.cycle + 4,
                            data,
                            (tb.end - tb.pc) as u8,
                        ));
                        preparation = true;
                    }
                    "br.reg" => {
                        let p = self.prepared[i.rd as usize]
                            .as_ref()
                            .filter(|p| p.target as u64 == self.b[i.rd as usize])
                            .ok_or("invalid prepared branch target")?;
                        next = Some(map[&p.target]);
                        fast_fetch = self.cycle >= p.ready;
                        duration = if fast_fetch { 1 } else { 3 };
                    }
                    "br.call" => {
                        effect = Some(Effect::Branch(0, b.end as u64));
                        next = Some(map[&isa::target(b, i)?]);
                        fast_fetch = self.ready_target(isa::target(b, i)?);
                        duration = if fast_fetch { 1 } else { 3 };
                    }
                    "br.ret" => {
                        let target = usize::try_from(self.b[0])
                            .ok()
                            .filter(|pc| control.continuations.contains(pc))
                            .ok_or("invalid return target")?;
                        next = Some(map[&target]);
                        fast_fetch = self.ready_target(target);
                        duration = if fast_fetch { 1 } else { 3 };
                    }
                    "br" => {
                        next = Some(map[&isa::target(b, i)?]);
                        duration = 3;
                    }
                    "chk.s" => {
                        if self.poison[i.rd as usize] {
                            next = Some(map[&isa::target(b, i)?]);
                            duration = 3;
                        }
                    }
                    "chk.a" => {
                        if !self.act.iter().any(|x| x.reg == i.rd) {
                            next = Some(map[&isa::target(b, i)?]);
                            duration = 3;
                        }
                    }
                    "nop.n" => duration = i.imm as u64,
                    "halt" => next = None,
                    _ => return Err(format!("unimplemented operation {}", i.op.name)),
                }
                if let Some((v, p)) = reg {
                    effect = Some(Effect::Reg(i.rd, v, p))
                }
                if let Some(effect) = effect {
                    effects.push(Pending {
                        at: self.cycle + i.op.latency,
                        effect,
                    })
                }
            }
            for (j, (a, s, w)) in accesses.iter().enumerate() {
                for (b, t, v) in &accesses[j + 1..] {
                    if (*w || *v) && *a < *b + *t && *b < *a + *s {
                        return Err("overlapping same-bundle memory accesses with a store".into());
                    }
                }
            }
            if commit || abort {
                self.ssb.clear()
            }
            for (t, v) in tag_issue {
                self.tags[t as usize] = Some(v)
            }
            for t in tag_wait {
                self.tags[t as usize] = None
            }
            if counted_start {
                self.loop_started = true;
            }
            if let Some(interval) = counted_interval {
                self.loop_interval = Some(interval);
            }
            let loop_hit = next.is_some_and(|n| {
                let dest = &bundles[n];
                self.loop_interval
                    .is_some_and(|(lo, hi)| dest.pc >= lo && dest.end <= hi)
                    && (dest.pc..dest.end)
                        .all(|pc| self.loop_cache[pc % 128].is_some_and(|(tag, _)| tag == pc))
            });
            // Next data is selected before accepted current-issue fills evict it.
            if self.loop_started {
                for (offset, w) in words[b.pc..b.end].iter().enumerate() {
                    let pc = b.pc + offset;
                    self.loop_cache[pc % 128] = Some((pc, *w));
                }
            }
            self.fetch.loop_hits += u64::from(loop_hit && !fast_fetch);
            fast_fetch |= loop_hit;
            self.fetch.preparation += u64::from(preparation);
            self.fetch.primary += u64::from(next.is_some() && !fast_fetch);
            self.pending.extend(effects);
            self.memory_bytes += bytes;
            self.issued += 1;
            self.operations += b.insts.len() as u64;
            self.advance(duration, b.pc)?;
            if let Some(k) = next {
                n = k
            } else {
                return Ok(());
            }
        }
    }
    fn address(&self, a: u64, size: usize, len: usize, poison: bool) -> Result<usize> {
        if poison {
            return Err("poisoned address".into());
        }
        let a = usize::try_from(a).map_err(|_| "address overflow")?;
        if a % size != 0 || a.checked_add(size).is_none_or(|x| x > len) {
            return Err("unaligned or out-of-bounds address".into());
        }
        Ok(a)
    }
}
