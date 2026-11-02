//! Independently evaluated functional semantics for the entire reference-scalar
//! profile. Shares only binary decoding and load-time verification with sim.rs.
//! Registers commit at bundle boundaries (verified LEQ programs cannot observe
//! this simplification). A wall clock is retained for waits and SSB publication.
use crate::{Result, isa, verify};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct Options {
    pub timed: bool,
    pub wait_cycles: u64,
    pub external_latency: u64,
    pub max_cycles: u64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            timed: false,
            wait_cycles: 600,
            external_latency: 20,
            max_cycles: 1_000_000,
        }
    }
}
#[derive(Clone, Debug)]
struct Record {
    register: u8,
    address: usize,
    length: usize,
}
#[derive(Clone, Debug)]
struct Transfer {
    ready: u64,
    data: u64,
}
#[derive(Clone, Debug)]
enum Change {
    Counter(u64),
    Preparation(u8, usize, u64, Vec<u32>),
    Branch(u8, u64),
    Register(u8, u64, bool),
    Predicates(u8, bool, bool),
    Forget(u8),
    Record(u8, usize),
    Store(usize, Vec<u8>),
    Buffer(usize, Vec<u8>),
    Start(u8, Transfer),
    Finish(u8),
    Commit,
    Abort,
}
type Stores = Vec<(usize, Vec<u8>)>;

#[derive(Clone, Debug)]
pub struct Interpreter {
    pub r: [u64; 64],
    pub b: [u64; 8],
    pub lc: u64,
    loop_started: bool,
    loop_interval: Option<(usize, usize)>,
    loop_tags: [Option<usize>; 128],
    loop_words: [u32; 128],
    pub poison: [bool; 64],
    pub p: [bool; 16],
    pub ls: Vec<u8>,
    pub global: Vec<u8>,
    pub cycle: u64,
    pub issued: u64,
    pub operations: u64,
    pub memory_bytes: u64,
    pub fault: Option<crate::fault::Fault>,
    saved_program: Vec<u32>,
    prepared: [Option<(usize, u64, Vec<u32>)>; 8],
    pub fetch: crate::control::FetchCounters,
    ready_until: u64,
    pub issues: Vec<(u64, usize)>,
    options: Options,
    act: Vec<Record>,
    ssb: Vec<(usize, Vec<u8>)>,
    tags: [Option<Transfer>; 16],
    publication: Option<(u64, Stores)>,
}
fn checked_address(value: u64, width: usize, limit: usize, poison: bool) -> Result<usize> {
    if poison {
        return Err("poisoned address".into());
    }
    let index = usize::try_from(value).map_err(|_| "address overflow")?;
    if !index.is_multiple_of(width) || index.checked_add(width).is_none_or(|end| end > limit) {
        return Err("unaligned or out-of-bounds address".into());
    }
    Ok(index)
}
fn crc(mut value: u64, word: u64) -> u64 {
    // Algebraic 64-bit update; intentionally different from the byte loop in sim.
    value = (value as u32 as u64) ^ word;
    for _ in 0..64 {
        value = if value & 1 == 0 {
            value >> 1
        } else {
            (value >> 1) ^ 0x82f63b78
        };
    }
    value & 0xffff_ffff
}
fn polynomial(a: u64, b: u64, high: bool) -> u64 {
    let mut product = 0u128;
    let mut multiplier = b;
    let mut shifted = a as u128;
    while multiplier != 0 {
        if multiplier & 1 != 0 {
            product ^= shifted;
        }
        multiplier >>= 1;
        shifted <<= 1;
    }
    if high {
        (product >> 64) as u64
    } else {
        product as u64
    }
}
fn bits(data: u64, mut mask: u64, deposit: bool) -> u64 {
    let mut packed_bit = 1u64;
    let mut output = 0;
    while mask != 0 {
        let selected = mask.isolate_lowest_one();
        if deposit {
            if data & packed_bit != 0 {
                output |= selected;
            }
        } else if data & selected != 0 {
            output |= packed_bit;
        }
        mask &= mask - 1;
        packed_bit = packed_bit.wrapping_shl(1);
    }
    output
}
fn leb128(a: u64, b: u64) -> Result<u64> {
    let bytes = [a.to_le_bytes(), b.to_le_bytes()].concat();
    let end = bytes
        .iter()
        .take(10)
        .position(|byte| byte & 128 == 0)
        .ok_or("incomplete varint")?;
    if end == 9 && bytes[9] > 1 {
        return Err("varint overflow".into());
    }
    Ok(bytes[..=end]
        .iter()
        .enumerate()
        .fold(0, |value, (n, byte)| {
            value | ((byte & 127) as u64) << (7 * n)
        }))
}
impl Interpreter {
    pub fn new(options: Options) -> Self {
        let mut p = [false; 16];
        p[0] = true;
        Self {
            r: [0; 64],
            b: [0; 8],
            lc: 0,
            loop_started: false,
            loop_interval: None,
            loop_tags: [None; 128],
            loop_words: [0; 128],
            poison: [false; 64],
            p,
            ls: vec![0; 524288],
            global: vec![0; 32 * 1024 * 1024],
            cycle: 0,
            issued: 0,
            operations: 0,
            memory_bytes: 0,
            fault: None,
            saved_program: vec![],
            prepared: std::array::from_fn(|_| None),
            fetch: Default::default(),
            ready_until: 0,
            issues: vec![],
            options,
            act: vec![],
            ssb: vec![],
            tags: std::array::from_fn(|_| None),
            publication: None,
        }
    }
    fn store(&mut self, address: usize, data: &[u8]) {
        self.act.retain(|record| {
            address + data.len() <= record.address || record.address + record.length <= address
        });
        self.ls[address..address + data.len()].copy_from_slice(data);
    }
    fn read_local(&self, address: usize, width: usize) -> u64 {
        let mut value = 0u64;
        for byte in 0..width {
            let target = address + byte;
            let data = self
                .ssb
                .iter()
                .rev()
                .find_map(|(base, data)| target.checked_sub(*base).and_then(|n| data.get(n)))
                .copied()
                .unwrap_or(self.ls[target]);
            value |= (data as u64) << (8 * byte);
        }
        if width == 4 {
            (value as u32 as i32 as i64) as u64
        } else {
            value
        }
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
        self.loop_tags = [None; 128];
        self.loop_words = [0; 128];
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
        self.store(address, data);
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
            self.act.retain(|record| record.register != register);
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
        if self.fault.is_none() {
            return Err("counter repair requires drained fault".into());
        }
        self.lc = value;
        Ok(())
    }
    pub fn loop_snapshot(&self) -> crate::control::LoopSnapshot {
        crate::control::LoopSnapshot {
            started: self.loop_started,
            interval: self.loop_interval,
            tags: self.loop_tags,
            words: self.loop_words,
        }
    }
    pub fn prepared_snapshot(&self) -> [crate::control::PreparedSnapshot; 8] {
        std::array::from_fn(|k| {
            let Some((target, ready, words)) = &self.prepared[k] else {
                return Default::default();
            };
            let mut data = [0; 12];
            if self.cycle >= *ready {
                data[..words.len()].copy_from_slice(words);
            }
            crate::control::PreparedSnapshot {
                target: Some(*target),
                remaining: ready.saturating_sub(self.cycle).min(4) as u8,
                length: if self.cycle >= *ready {
                    words.len() as u8
                } else {
                    0
                },
                words: data,
            }
        })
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
            let pc = self.issues.last().map(|t| t.1).unwrap_or(entry);
            let issue_cycle = self.cycle;
            let ready = self
                .cycle
                .max(self.ready_until)
                .max(self.publication.as_ref().map(|p| p.0).unwrap_or(0));
            if ready > self.options.max_cycles {
                return Err("cycle limit exceeded".into());
            }
            self.cycle = ready;
            if let Some((at, stores)) = self.publication.take() {
                self.cycle = self.cycle.max(at);
                for (a, v) in stores {
                    self.store(a, &v);
                }
            }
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
        let program = verify::verify(words)?;
        let control = crate::program::ControlFlowMetadata::derive(&program)?;
        let indices: BTreeMap<_, _> = program.iter().enumerate().map(|(n, b)| (b.pc, n)).collect();
        self.r[0] = 0;
        self.poison[0] = false;
        let mut block = *indices.get(&entry).ok_or("invalid restart PC")?;
        loop {
            let bundle = &program[block];
            self.issues.push((self.cycle, bundle.pc));
            let mut changes = Vec::new();
            let mut accesses = Vec::new();
            let mut next = Some(block + 1);
            let mut duration = 1;
            let mut fast_fetch = false;
            let mut preparation = false;
            let mut begins_counting = false;
            let mut new_interval = None;
            let mut memory_bytes = 0;
            let mut ready = self.cycle;
            for inst in &bundle.insts {
                if !self.p[inst.qp as usize] {
                    continue;
                }
                let a = self.r[inst.ra as usize];
                let b = self.r[inst.rb as usize];
                let poisoned = self.poison[inst.ra as usize] || self.poison[inst.rb as usize];
                let mut result = None;
                if inst.op.name != "ld.c" {
                    for register in inst.writes() {
                        changes.push(Change::Forget(register));
                    }
                }
                match inst.op.name {
                    "add" => result = Some((a.wrapping_add(b), poisoned)),
                    "sub" => result = Some((a.wrapping_sub(b), poisoned)),
                    "and" => result = Some((a & b, poisoned)),
                    "or" => result = Some((a | b, poisoned)),
                    "xor" => result = Some((a ^ b, poisoned)),
                    "shl" => result = Some((a.wrapping_shl(b as u32), poisoned)),
                    "shr" => result = Some((a.wrapping_shr(b as u32), poisoned)),
                    "sra" => result = Some(((a as i64).wrapping_shr(b as u32) as u64, poisoned)),
                    "mul" => result = Some((((a as u128) * (b as u128)) as u64, poisoned)),
                    "mulhu" => {
                        result = Some(((((a as u128) * (b as u128)) >> 64) as u64, poisoned))
                    }
                    "mulhs" => {
                        let ua = a as u128;
                        let ub = b as u128;
                        let mut high = ((ua * ub) >> 64) as u64;
                        if a >> 63 != 0 {
                            high = high.wrapping_sub(b);
                        }
                        if b >> 63 != 0 {
                            high = high.wrapping_sub(a);
                        }
                        result = Some((high, poisoned));
                    }
                    "movi" => result = Some((inst.imm as u64, false)),
                    "addi" => {
                        result = Some((
                            a.wrapping_add_signed(inst.imm),
                            self.poison[inst.ra as usize],
                        ))
                    }
                    "mov" => result = Some((a, self.poison[inst.ra as usize])),
                    "popc" => result = Some((a.count_ones() as u64, self.poison[inst.ra as usize])),
                    "clz" => {
                        result = Some((
                            (0..64).rev().take_while(|bit| a >> bit & 1 == 0).count() as u64,
                            self.poison[inst.ra as usize],
                        ))
                    }
                    "ctz" => {
                        result = Some((
                            (0..64).take_while(|bit| a >> bit & 1 == 0).count() as u64,
                            self.poison[inst.ra as usize],
                        ))
                    }
                    "bswap" => {
                        result = Some((
                            u64::from_be_bytes(a.to_le_bytes()),
                            self.poison[inst.ra as usize],
                        ))
                    }
                    "cmp.eq" | "cmp.lt" | "cmp.ltu" => {
                        let condition = match inst.op.name {
                            "cmp.eq" => a == b,
                            "cmp.lt" => (a as i64) < (b as i64),
                            _ => a < b,
                        };
                        changes.push(Change::Predicates(
                            inst.rd,
                            condition && !poisoned,
                            !condition && !poisoned,
                        ));
                    }
                    "crc32c" => result = Some((crc(a, b), poisoned)),
                    "hmix" => {
                        let full = ((a ^ b) as u128) * 0x9e3779b97f4a7c15;
                        result = Some(((full >> 64) as u64 ^ full as u64, poisoned));
                    }
                    "clmul" | "clmulh" => {
                        result = Some((polynomial(a, b, inst.op.name == "clmulh"), poisoned))
                    }
                    "pext" | "pdep" => {
                        result = Some((bits(a, b, inst.op.name == "pdep"), poisoned))
                    }
                    "varint.d" => {
                        result = Some(if poisoned {
                            (0, true)
                        } else {
                            (leb128(a, b)?, false)
                        })
                    }
                    "ld.lsd" | "ld.lsw" | "ld.lsb.u" | "ld.s" | "ld.a" | "ld.c" => {
                        if self.poison[inst.ra as usize] {
                            return Err("poisoned address".into());
                        }
                        let width = match inst.op.name {
                            "ld.lsw" => 4,
                            "ld.lsb.u" => 1,
                            _ => 8,
                        };
                        match checked_address(a, width, self.ls.len(), false) {
                            Err(_) if inst.op.name == "ld.s" => result = Some((0, true)),
                            Err(error) => return Err(error),
                            Ok(address) => {
                                memory_bytes += width as u64;
                                accesses.push((address, width, false));
                                let survives = inst.op.name == "ld.c"
                                    && self.act.iter().any(|record| {
                                        record.register == inst.rd
                                            && record.address == address
                                            && record.length == width
                                    });
                                if !survives {
                                    result = Some((self.read_local(address, width), false));
                                }
                                if inst.op.name == "ld.a" {
                                    changes.push(Change::Record(inst.rd, address));
                                }
                            }
                        }
                    }
                    "st.lsd" | "st.lsw" | "st.lsb" | "st.s" => {
                        let width = match inst.op.name {
                            "st.lsw" => 4,
                            "st.lsb" => 1,
                            _ => 8,
                        };
                        let address = checked_address(
                            a,
                            width,
                            self.ls.len(),
                            self.poison[inst.ra as usize],
                        )?;
                        if self.poison[inst.rd as usize] {
                            return Err("store of poisoned value".into());
                        }
                        let bytes = self.r[inst.rd as usize].to_le_bytes()[..width].to_vec();
                        memory_bytes += width as u64;
                        accesses.push((address, width, true));
                        changes.push(if inst.op.name == "st.s" {
                            Change::Buffer(address, bytes)
                        } else {
                            Change::Store(address, bytes)
                        });
                    }
                    "scommit" => changes.push(Change::Commit),
                    "sabort" => changes.push(Change::Abort),
                    "ldg.async" => {
                        let address = checked_address(
                            a,
                            8,
                            self.global.len(),
                            self.poison[inst.ra as usize],
                        )?;
                        let data = self.global[address..address + 8]
                            .iter()
                            .enumerate()
                            .fold(0, |v, (n, b)| v | (*b as u64) << (n * 8));
                        changes.push(Change::Start(
                            inst.rd,
                            Transfer {
                                data,
                                ready: self
                                    .cycle
                                    .checked_add(self.options.external_latency)
                                    .ok_or("completion time overflow")?,
                            },
                        ));
                        memory_bytes += 8;
                    }
                    "ldg.wait" => {
                        let transfer = self.tags[inst.ra as usize]
                            .as_ref()
                            .ok_or("wait on unallocated tag")?;
                        duration = if self.options.timed {
                            let end = self
                                .cycle
                                .checked_add(self.options.wait_cycles.max(1))
                                .ok_or("deadline overflow")?;
                            if transfer.ready > end {
                                return Err("Mode T deadline miss".into());
                            }
                            self.options.wait_cycles.max(1)
                        } else {
                            transfer.ready.saturating_sub(self.cycle).max(1)
                        };
                        result = Some((transfer.data, false));
                        changes.push(Change::Finish(inst.ra));
                    }
                    "fence" => {
                        duration = if self.options.timed {
                            self.options.wait_cycles.max(1)
                        } else {
                            1
                        }
                    }
                    "lc.get" => result = Some((self.lc, false)),
                    "lc.set" => {
                        if self.poison[inst.ra as usize] {
                            return Err("poisoned counter source".into());
                        }
                        changes.push(Change::Counter(a));
                        ready = ready.max(self.cycle + 1);
                        begins_counting = true;
                    }
                    "br.cloop" => {
                        begins_counting = true;
                        if self.lc > 0 {
                            let destination = isa::target(bundle, inst)?;
                            next = Some(indices[&destination]);
                            changes.push(Change::Counter(self.lc - 1));
                            ready = ready.max(self.cycle + 1);
                            new_interval = Some((destination, bundle.end));
                        }
                    }
                    "bget" => result = Some((self.b[inst.ra as usize], false)),
                    "bset" => {
                        if self.poison[inst.ra as usize] {
                            return Err("poisoned branch-register source".into());
                        }
                        changes.push(Change::Branch(inst.rd, a));
                        ready = ready.max(self.cycle + 1);
                    }
                    "bprep" => {
                        let pc = isa::target(bundle, inst)?;
                        let dest = &program[indices[&pc]];
                        changes.push(Change::Preparation(
                            inst.rd,
                            pc,
                            self.cycle + 4,
                            words[dest.pc..dest.end].to_vec(),
                        ));
                        ready = ready.max(self.cycle + 1);
                        preparation = true;
                    }
                    "br.reg" => {
                        let Some((pc, at, _)) = &self.prepared[inst.rd as usize] else {
                            return Err("invalid prepared branch target".into());
                        };
                        if *pc as u64 != self.b[inst.rd as usize] {
                            return Err("invalid prepared branch target".into());
                        }
                        next = Some(indices[pc]);
                        fast_fetch = self.cycle >= *at;
                        duration = if fast_fetch { 1 } else { 3 };
                    }
                    "br.call" => {
                        changes.push(Change::Branch(0, bundle.end as u64));
                        ready = ready.max(self.cycle + 1);
                        next = Some(indices[&isa::target(bundle, inst)?]);
                        fast_fetch = self.prepared.iter().flatten().any(|(pc, at, _)| {
                            *pc == isa::target(bundle, inst).unwrap() && self.cycle >= *at
                        });
                        duration = if fast_fetch { 1 } else { 3 };
                    }
                    "br.ret" => {
                        if self.b[0] > usize::MAX as u64
                            || !control.continuations.contains(&(self.b[0] as usize))
                        {
                            return Err("invalid return target".into());
                        }
                        next = Some(indices[&(self.b[0] as usize)]);
                        fast_fetch = self
                            .prepared
                            .iter()
                            .flatten()
                            .any(|(pc, at, _)| *pc as u64 == self.b[0] && self.cycle >= *at);
                        duration = if fast_fetch { 1 } else { 3 };
                    }
                    "br" | "chk.s" | "chk.a" => {
                        let taken = match inst.op.name {
                            "br" => true,
                            "chk.s" => self.poison[inst.rd as usize],
                            _ => !self.act.iter().any(|record| record.register == inst.rd),
                        };
                        if taken {
                            next = Some(indices[&isa::target(bundle, inst)?]);
                            duration = 3;
                        }
                    }
                    "nop.n" => duration = inst.imm as u64,
                    "halt" => next = None,
                    name => return Err(format!("interpreter does not support {name}")),
                }
                if let Some((value, poison)) = result {
                    ready = ready.max(self.cycle + inst.op.latency);
                    changes.push(Change::Register(inst.rd, value, poison));
                }
            }
            for (index, (a, n, write)) in accesses.iter().enumerate() {
                for (b, m, other_write) in &accesses[index + 1..] {
                    if (write | other_write) && a + n > *b && b + m > *a {
                        return Err("overlapping local accesses in one bundle".into());
                    }
                }
            }
            let end = self
                .cycle
                .checked_add(duration)
                .filter(|end| *end <= self.options.max_cycles)
                .ok_or("cycle limit exceeded")?;
            self.ready_until = self.ready_until.max(ready);
            for change in changes {
                match change {
                    Change::Counter(value) => self.lc = value,
                    Change::Preparation(register, pc, at, data) => {
                        self.b[register as usize] = pc as u64;
                        self.prepared[register as usize] = Some((pc, at, data));
                    }
                    Change::Branch(register, value) => {
                        self.prepared[register as usize] = None;
                        self.b[register as usize] = value;
                    }
                    Change::Register(register, value, poison) if register != 0 => {
                        self.r[register as usize] = value;
                        self.poison[register as usize] = poison;
                    }
                    Change::Register(..) => {}
                    Change::Predicates(pair, a, b) => {
                        self.p[pair as usize] = a;
                        self.p[pair as usize + 1] = b;
                    }
                    Change::Forget(register) => {
                        self.act.retain(|record| record.register != register)
                    }
                    Change::Record(register, address) => {
                        self.act.retain(|record| record.register != register);
                        if self.act.len() == 32 {
                            self.act.remove(0);
                        }
                        self.act.push(Record {
                            register,
                            address,
                            length: 8,
                        });
                    }
                    Change::Store(address, bytes) => self.store(address, &bytes),
                    Change::Buffer(address, bytes) => {
                        self.act.retain(|record| {
                            address + bytes.len() <= record.address
                                || record.address + record.length <= address
                        });
                        self.ssb.push((address, bytes));
                    }
                    Change::Start(tag, transfer) => self.tags[tag as usize] = Some(transfer),
                    Change::Finish(tag) => self.tags[tag as usize] = None,
                    Change::Abort => self.ssb.clear(),
                    Change::Commit => {
                        self.publication = Some((self.cycle + 16, std::mem::take(&mut self.ssb)))
                    }
                }
            }
            self.loop_started |= begins_counting;
            if new_interval.is_some() {
                self.loop_interval = new_interval;
            }
            let mut buffered = false;
            if let (Some(next), Some((begin, end))) = (next, self.loop_interval) {
                let dest = &program[next];
                buffered = dest.pc >= begin && dest.end <= end;
                for pc in dest.pc..dest.end {
                    buffered &= self.loop_tags[pc % 128] == Some(pc);
                }
            }
            if self.loop_started {
                for (pc, word) in words.iter().enumerate().take(bundle.end).skip(bundle.pc) {
                    self.loop_tags[pc % 128] = Some(pc);
                    self.loop_words[pc % 128] = *word;
                }
            }
            if buffered && !fast_fetch {
                self.fetch.loop_hits += 1;
            }
            fast_fetch |= buffered;
            self.fetch.preparation += u64::from(preparation);
            self.fetch.primary += u64::from(next.is_some() && !fast_fetch);
            self.cycle = end;
            self.issued += 1;
            self.operations += bundle.insts.len() as u64;
            self.memory_bytes += memory_bytes;
            if self
                .publication
                .as_ref()
                .is_some_and(|(deadline, _)| *deadline <= end)
            {
                let (_, stores) = self.publication.take().unwrap();
                for (address, data) in stores {
                    self.store(address, &data);
                }
            }
            match next {
                Some(index) => block = index,
                None => return Ok(()),
            }
        }
    }
}
