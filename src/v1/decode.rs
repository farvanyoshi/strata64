//! V1 encoding/decoding. No legacy decode or semantic evaluator is used here.
use super::{Format, Kind, Latency, Opcode, catalog};
use crate::Result;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneType {
    F64,
    F32,
    Bf16,
    I32,
    I16,
    I8,
    F16,
    U32,
    U16,
    U8,
}
impl LaneType {
    pub fn from_code(n: u8) -> Result<Self> {
        Ok(match n {
            0 => Self::F64,
            1 => Self::F32,
            2 => Self::Bf16,
            3 => Self::I32,
            4 => Self::I16,
            5 => Self::I8,
            6 => Self::F16,
            7 => Self::U32,
            8 => Self::U16,
            9 => Self::U8,
            _ => return Err("reserved lane type".into()),
        })
    }
    pub fn bits(self) -> u8 {
        match self {
            Self::F64 => 64,
            Self::F32 | Self::I32 | Self::U32 => 32,
            Self::Bf16 | Self::F16 | Self::I16 | Self::U16 => 16,
            Self::I8 | Self::U8 => 8,
        }
    }
    pub fn floating(self) -> bool {
        matches!(self, Self::F64 | Self::F32 | Self::Bf16 | Self::F16)
    }
    pub fn signed(self) -> bool {
        matches!(self, Self::I32 | Self::I16 | Self::I8)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryAddress {
    pub offset: i64,
    pub post: Option<i64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Descriptor {
    None,
    Immediate(i64),
    Memory(MemoryAddress),
    Compare(u8),
    BitField {
        start: u8,
        width: u8,
    },
    Predicate(u8),
    Dma {
        tag: u8,
        row_bytes: Option<u8>,
        stride: Option<u8>,
    },
    Expected(u8),
    Typed {
        ty: LaneType,
        aux: u8,
        acc: u8,
        mode: u8,
        explicit: bool,
    },
    Convert {
        source: LaneType,
        destination: LaneType,
    },
    Loop {
        epilogue: u16,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instruction {
    pub opcode: Opcode,
    pub guard: u8,
    pub rd: u8,
    pub ra: u8,
    pub rb: u8,
    /// Exact low-28-bit payloads, retained even for redundant sign extensions.
    pub extensions: Vec<u32>,
    pub descriptor: Descriptor,
    pub syllable: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub pc: usize,
    pub end: usize,
    pub instructions: Vec<Instruction>,
}

pub fn sext(value: u64, bits: u32) -> i64 {
    ((value << (64 - bits)) as i64) >> (64 - bits)
}
fn at_most(n: u8, limit: u8, field: &str) -> Result<()> {
    if n > limit {
        Err(format!("{field} outside 0..{limit}"))
    } else {
        Ok(())
    }
}
impl Instruction {
    /// Construct from encoded operand fields, applying the same validation as decode.
    pub fn new(
        opcode: Opcode,
        guard: u8,
        rd: u8,
        ra: u8,
        rb: u8,
        extensions: Vec<u32>,
    ) -> Result<Self> {
        let mut i = Self {
            opcode,
            guard,
            rd,
            ra,
            rb,
            extensions,
            descriptor: Descriptor::None,
            syllable: 0,
        };
        i.validate()?;
        Ok(i)
    }
    pub fn immediate(&self) -> Option<i64> {
        if let Descriptor::Immediate(n) = self.descriptor {
            Some(n)
        } else {
            None
        }
    }
    pub fn target(&self, end: usize) -> Result<usize> {
        let n = self
            .immediate()
            .ok_or("instruction has no relative target")?;
        let target = (end as i128) + (n as i128);
        usize::try_from(target).map_err(|_| "branch target overflow".into())
    }
    pub fn latency(&self) -> Option<u8> {
        match self.opcode.spec().latency {
            Latency::Fixed(n) => Some(n),
            Latency::Wait => None,
            Latency::FloatOrInteger(n) => Some(
                if matches!(self.descriptor,Descriptor::Typed{ty,..} if ty.floating()) {
                    4
                } else {
                    n
                },
            ),
        }
    }
    pub fn encode(&self, last: bool) -> Result<Vec<u32>> {
        let checked = Self::new(
            self.opcode,
            self.guard,
            self.rd,
            self.ra,
            self.rb,
            self.extensions.clone(),
        )?;
        if checked.descriptor != self.descriptor {
            return Err("descriptor disagrees with encoded fields".into());
        }
        let op = self.opcode.spec();
        let mut words = vec![
            (op.class as u32) << 28
                | (self.guard as u32) << 24
                | (op.code as u32) << 18
                | (self.rd as u32) << 12
                | (self.ra as u32) << 6
                | self.rb as u32,
        ];
        words.extend(self.extensions.iter().map(|n| 0x50000000 | n));
        if last {
            *words.last_mut().unwrap() |= 0x80000000;
        }
        Ok(words)
    }
    fn validate(&mut self) -> Result<()> {
        at_most(self.guard, 15, "guard")?;
        for n in [self.rd, self.ra, self.rb] {
            at_most(n, 63, "operand")?;
        }
        let op = self.opcode.spec();
        let operands = (self.rd as u32) << 12 | (self.ra as u32) << 6 | self.rb as u32;
        if operands & op.reserved != 0 {
            return Err(format!("{}: nonzero reserved operand bits", op.name));
        }
        if op.unguarded && self.guard != 0 {
            return Err(format!("{} must be unguarded", op.name));
        }
        if self.extensions.len() > 2 || op.extensions & (1 << self.extensions.len()) == 0 {
            return Err(format!("{}: invalid extension count", op.name));
        }
        if self.extensions.iter().any(|n| *n > 0xfffffff) {
            return Err("extension payload exceeds 28 bits".into());
        }
        let d = self.extensions.first().copied().unwrap_or(0);
        let check_mask = |mask: u32| -> Result<()> {
            if d & !mask != 0 {
                Err(format!("{}: reserved descriptor bits", op.name))
            } else {
                Ok(())
            }
        };
        self.descriptor = match op.format {
            Format::Ri | Format::Rri | Format::Count => {
                let mut value = self.rb as u64;
                for (n, e) in self.extensions.iter().enumerate() {
                    value |= (*e as u64) << (6 + 28 * n);
                }
                let n = sext(value, 6 + 28 * self.extensions.len() as u32);
                if op.format == Format::Count && n < 0 {
                    return Err("negative nop count".into());
                }
                Descriptor::Immediate(n)
            }
            Format::Branch | Format::Call | Format::Loopbranch => {
                Descriptor::Immediate(sext(operands as u64, 18))
            }
            Format::Check => Descriptor::Immediate(sext((operands & 0xfff) as u64, 12)),
            Format::Prep => {
                at_most(self.rd, 7, "branch register")?;
                Descriptor::Immediate(sext(
                    (operands & 0xfff) as u64 | ((d as u64) << 12),
                    if self.extensions.is_empty() { 12 } else { 40 },
                ))
            }
            Format::Mem | Format::Vmem => {
                if op.format == Format::Vmem {
                    at_most(self.rd, 31, "vector register")?;
                }
                let m = if self.extensions.is_empty() {
                    MemoryAddress {
                        offset: 0,
                        post: if self.rb == 0 {
                            None
                        } else {
                            Some(sext(self.rb as u64, 6) * (op.width as i64))
                        },
                    }
                } else {
                    if self.rb != 0 {
                        return Err("extended memory format reserves rb".into());
                    }
                    check_mask(0x1ffff)?;
                    let post = d & (1 << 16) != 0;
                    let increment = sext((d & 0xffff) as u64, 16);
                    if !post && increment != 0 {
                        return Err("nonpost descriptor has increment".into());
                    }
                    if self.extensions.len() == 2 && post {
                        return Err("offset and post forms cannot combine".into());
                    }
                    MemoryAddress {
                        offset: self
                            .extensions
                            .get(1)
                            .map(|v| sext(*v as u64, 28))
                            .unwrap_or(0),
                        post: if post { Some(increment) } else { None },
                    }
                };
                if m.post.is_some() {
                    if matches!(
                        self.opcode,
                        Opcode::LdS | Opcode::LdA | Opcode::LdC | Opcode::LdSa | Opcode::StS
                    ) {
                        return Err("speculative memory operation cannot post-increment".into());
                    }
                    if op.format == Format::Mem && op.name.starts_with("ld.") && self.rd == self.ra
                    {
                        return Err("load data and post base destinations overlap".into());
                    }
                }
                Descriptor::Memory(m)
            }
            Format::Cmp | Format::Tbit => {
                if self.rd < 2 || self.rd > 14 || !self.rd.is_multiple_of(2) {
                    return Err("invalid predicate pair".into());
                }
                check_mask(3)?;
                Descriptor::Compare(d as u8)
            }
            Format::Bget => {
                at_most(self.ra, 7, "branch register")?;
                Descriptor::None
            }
            Format::Bset | Format::Bbranch => {
                at_most(self.rd, 7, "branch register")?;
                Descriptor::None
            }
            Format::Gather => {
                at_most(self.rd, 31, "vector register")?;
                at_most(self.rb, 31, "vector register")?;
                Descriptor::None
            }
            Format::Async => {
                at_most(self.rd, 15, "async tag")?;
                Descriptor::None
            }
            Format::Wait => {
                at_most(self.ra, 15, "async tag")?;
                Descriptor::None
            }
            Format::Bitfield => {
                check_mask(0xfff)?;
                let start = (d & 63) as u8;
                let width = ((d >> 6) & 63) as u8 + 1;
                if start as u16 + width as u16 > 64 {
                    return Err("bit field exceeds scalar width".into());
                }
                if (self.opcode == Opcode::Extr && self.rb != 0)
                    || (self.opcode == Opcode::Dep && self.ra != 0)
                {
                    return Err("reserved bitfield source".into());
                }
                Descriptor::BitField { start, width }
            }
            Format::Select => {
                check_mask(15)?;
                Descriptor::Predicate(d as u8)
            }
            Format::Plogic => {
                if self.rd == 0 {
                    return Err("predicate logic cannot write p0".into());
                }
                for n in [self.rd, self.ra, self.rb] {
                    at_most(n, 15, "predicate")?;
                }
                if self.opcode == Opcode::Pnot && self.rb != 0 {
                    return Err("pnot reserves rb".into());
                }
                Descriptor::None
            }
            Format::Srget => {
                at_most(self.ra, 42, "special register")?;
                Descriptor::None
            }
            Format::Srset => {
                at_most(self.rd, 42, "special register")?;
                Descriptor::None
            }
            Format::Dma | Format::Ifetch | Format::Scdma => {
                check_mask(7)?;
                if self.opcode == Opcode::ScFlush && self.ra != 0 {
                    return Err("sc.flush reserves ra".into());
                }
                Descriptor::Dma {
                    tag: d as u8,
                    row_bytes: None,
                    stride: None,
                }
            }
            Format::Dma2d => {
                check_mask(0x7fff)?;
                Descriptor::Dma {
                    tag: (d & 7) as u8,
                    row_bytes: Some(((d >> 3) & 63) as u8),
                    stride: Some(((d >> 9) & 63) as u8),
                }
            }
            Format::Dmalist => {
                check_mask(0x1ff)?;
                Descriptor::Dma {
                    tag: (d & 7) as u8,
                    row_bytes: Some(((d >> 3) & 63) as u8),
                    stride: None,
                }
            }
            Format::Dwait => {
                at_most(self.rd, 7, "DMA tag")?;
                Descriptor::None
            }
            Format::Tagwrite | Format::Send => {
                at_most(self.rd, 15, "async tag")?;
                Descriptor::None
            }
            Format::Cas => {
                at_most(self.rd, 15, "async tag")?;
                check_mask(63)?;
                Descriptor::Expected(d as u8)
            }
            Format::Scload | Format::Scstore => {
                if self.rb == 0 {
                    return Err("cache lookup cannot write p0".into());
                }
                at_most(self.rb, 15, "cache miss predicate")?;
                Descriptor::None
            }
            Format::Cancel => {
                at_most(self.ra, 1, "tag bank")?;
                at_most(self.rd, if self.ra == 0 { 15 } else { 7 }, "tag index")?;
                Descriptor::None
            }
            Format::Typed | Format::Vfma => {
                // Published no-L destructive VFMA is f32.
                let d = if self.extensions.is_empty() { 1 } else { d };
                let ty = LaneType::from_code((d & 15) as u8)?;
                if op.types & (1 << (ty as u8)) == 0 {
                    return Err("unsupported operation lane type".into());
                }
                let aux = ((d >> 4) & 63) as u8;
                let acc = ((d >> 10) & 63) as u8;
                let mode = ((d >> 16) & 15) as u8;
                let explicit = d & (1 << 20) != 0;
                if op.modes[ty as usize] & (1 << mode) == 0 {
                    return Err("unsupported operation mode/type".into());
                }
                let mask = match op.kind {
                    Kind::ScalarFma | Kind::VectorFma | Kind::Bf16Dot => 0x10fc0f,
                    Kind::Int8Dot => 0x1ffc0f,
                    Kind::VectorCompare => 0xf000f,
                    Kind::VectorSelect => 0xfc0f,
                    Kind::Extract => 0x3ff,
                    _ => 0xf,
                };
                if d & !mask != 0 {
                    return Err("reserved typed descriptor bits".into());
                }
                if matches!(
                    op.kind,
                    Kind::ScalarFma | Kind::VectorFma | Kind::Bf16Dot | Kind::Int8Dot
                ) && !explicit
                    && acc != 0
                {
                    return Err("implicit accumulator requires c=0".into());
                }
                match op.kind {
                    Kind::ScalarBinary | Kind::ScalarFma => {}
                    Kind::Extract | Kind::Reduction | Kind::VectorCompare => {
                        at_most(self.ra, 31, "vector source")?;
                    }
                    _ => {
                        at_most(self.rd, 31, "vector destination")?;
                    }
                }
                if !matches!(
                    op.kind,
                    Kind::ScalarBinary | Kind::ScalarFma | Kind::Broadcast
                ) {
                    at_most(self.ra, 31, "vector source")?;
                }
                if matches!(
                    op.kind,
                    Kind::VectorBinary
                        | Kind::VectorFma
                        | Kind::VectorCompare
                        | Kind::VectorSelect
                        | Kind::Bf16Dot
                        | Kind::Int8Dot
                ) {
                    at_most(self.rb, 31, "vector source")?;
                }
                if matches!(
                    op.kind,
                    Kind::VectorUnary | Kind::Broadcast | Kind::Extract | Kind::Reduction
                ) && self.rb != 0
                {
                    return Err("unary operation reserves rb".into());
                }
                if matches!(op.kind, Kind::VectorFma | Kind::Bf16Dot | Kind::Int8Dot) {
                    at_most(acc, 31, "vector accumulator")?;
                }
                if op.kind == Kind::Extract && (aux as u16) >= 256 / (ty.bits() as u16) {
                    return Err("lane index out of range".into());
                }
                Descriptor::Typed {
                    ty,
                    aux,
                    acc,
                    mode,
                    explicit,
                }
            }
            Format::Convert => {
                check_mask(255)?;
                at_most(self.rd, 31, "vector destination")?;
                at_most(self.ra, 31, "vector source")?;
                Descriptor::Convert {
                    source: LaneType::from_code((d & 15) as u8)?,
                    destination: LaneType::from_code(((d >> 4) & 15) as u8)?,
                }
            }
            Format::Vvv | Format::Vv | Format::Rvv | Format::Rvr => {
                if matches!(op.format, Format::Vvv | Format::Vv) {
                    at_most(self.rd, 31, "vector destination")?;
                }
                at_most(self.ra, 31, "vector source")?;
                if matches!(op.format, Format::Vvv | Format::Rvv) {
                    at_most(self.rb, 31, "vector source")?;
                }
                Descriptor::None
            }
            Format::Loopset => Descriptor::Loop {
                epilogue: ((self.rd as u16) << 6) | self.rb as u16,
            },
            _ => Descriptor::None,
        };
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeLimits {
    pub slots: [u8; 5],
    pub operations: u8,
    pub syllables: u8,
    pub extensions: u8,
}
impl Default for DecodeLimits {
    fn default() -> Self {
        Self {
            slots: [2, 2, 2, 1, 1],
            operations: 8,
            syllables: 12,
            extensions: 4,
        }
    }
}
pub fn decode(words: &[u32]) -> Result<Vec<Bundle>> {
    decode_with_limits(words, DecodeLimits::default())
}
pub fn decode_with_limits(words: &[u32], limits: DecodeLimits) -> Result<Vec<Bundle>> {
    if limits.operations == 0
        || limits.operations > 8
        || limits.syllables == 0
        || limits.syllables > 12
        || limits.extensions > 4
        || limits.slots.iter().any(|n| *n > 8)
        || limits.slots[4] > 1
    {
        return Err("invalid V1 decode limits".into());
    }
    let mut result = Vec::new();
    let mut pc = 0;
    while pc < words.len() {
        let start = pc;
        let mut instructions = Vec::new();
        let mut slots = [0u8; 5];
        let mut previous = 0;
        let mut extension_count = 0;
        loop {
            let w = *words.get(pc).ok_or("unterminated V1 bundle")?;
            let at = pc;
            pc += 1;
            let class = ((w >> 28) & 7) as u8;
            let code = ((w >> 18) & 63) as u8;
            let op = catalog::OPS
                .iter()
                .find(|o| o.class == class && o.code == code)
                .ok_or_else(|| format!("syllable {at}: reserved V1 class/opcode {class}/{code}"))?;
            if class < previous {
                return Err(format!("syllable {at}: class order"));
            }
            previous = class;
            slots[class as usize] += 1;
            if slots[class as usize] > limits.slots[class as usize] {
                return Err(format!("syllable {at}: slot capacity"));
            }
            let mut stop = w >> 31 != 0;
            let mut ext = Vec::new();
            while !stop && words.get(pc).is_some_and(|x| (x >> 28) & 7 == 5) {
                let e = words[pc];
                pc += 1;
                stop = e >> 31 != 0;
                ext.push(e & 0xfffffff);
                extension_count += 1;
                if ext.len() > 2 {
                    return Err(format!("syllable {at}: too many extensions"));
                }
            }
            if pc - start > limits.syllables as usize
                || extension_count > limits.extensions as usize
                || instructions.len() >= limits.operations as usize
            {
                return Err(format!("bundle {start}: syllable/extension capacity"));
            }
            let mut inst = Instruction::new(
                op.opcode,
                ((w >> 24) & 15) as u8,
                ((w >> 12) & 63) as u8,
                ((w >> 6) & 63) as u8,
                (w & 63) as u8,
                ext,
            )
            .map_err(|e| format!("syllable {at}: {e}"))?;
            inst.syllable = at;
            instructions.push(inst);
            if stop {
                break;
            }
        }
        result.push(Bundle {
            pc: start,
            end: pc,
            instructions,
        });
    }
    Ok(result)
}
