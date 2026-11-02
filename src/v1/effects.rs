//! Typed operand effects consumed by verification and inspection, never an evaluator.
use super::{Descriptor, Format, Instruction, Kind, Opcode};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bank {
    Scalar,
    Vector,
    Predicate,
    Branch,
    Lc,
    Ec,
    Rrb,
    Special,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Register {
    pub bank: Bank,
    pub index: u8,
}
impl Register {
    pub fn new(bank: Bank, index: u8) -> Self {
        Self { bank, index }
    }
    /// Verifier-only mapping; engine implementations resolve their own operands.
    pub fn physical(self, rrb: u8) -> Self {
        let (base, size) = match self.bank {
            Bank::Scalar if self.index >= 32 => (32, 32),
            Bank::Vector if self.index >= 16 => (16, 16),
            Bank::Predicate if self.index >= 8 => (8, 8),
            _ => return self,
        };
        Self {
            index: base + (self.index - base + rrb) % size,
            ..self
        }
    }
    pub fn constant(self) -> bool {
        matches!(self.bank, Bank::Scalar | Bank::Predicate) && self.index == 0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    Issue,
    Physical,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Fixed(u8),
    WaitCompletion,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Destination {
    pub register: Register,
    pub visibility: Visibility,
    pub binding: Binding,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read(Register),
    Write(Destination),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagBank {
    Async,
    Dma,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceEffect {
    Allocate(TagBank, u8),
    Consume(TagBank, u8),
    Cancel(TagBank, u8),
    ActRead(u8),
    ActReplace(u8),
    ActForget(Bank, u8),
    SsbAppend,
    SsbCommit,
    SsbAbort,
    Fence,
    /// None: native call/return searches all entries; Some(k): br.reg owns slot k.
    ReadPreparation(Option<u8>),
    Prepare(u8),
    InvalidatePreparation(u8),
    CacheLookup,
    CacheControl,
    MailboxReceive,
}
fn sr(n: u8) -> Register {
    match n {
        2 => Register::new(Bank::Lc, 0),
        3 => Register::new(Bank::Ec, 0),
        4 => Register::new(Bank::Rrb, 0),
        8..=15 => Register::new(Bank::Branch, n - 8),
        _ => Register::new(Bank::Special, n),
    }
}
impl Instruction {
    pub fn accesses(&self) -> Vec<Access> {
        use Bank::*;
        let spec = self.opcode.spec();
        let mut reads = vec![Register::new(Predicate, self.guard)];
        let mut writes = vec![];
        let mut read = |b, n| reads.push(Register::new(b, n));
        let mut write = |b, n, latency| {
            writes.push(Destination {
                register: Register::new(b, n),
                visibility: latency,
                binding: Binding::Issue,
            })
        };
        let latency = self
            .latency()
            .map(Visibility::Fixed)
            .unwrap_or(Visibility::WaitCompletion);
        match spec.format {
            Format::Rrr => {
                read(Scalar, self.ra);
                read(Scalar, self.rb);
                write(Scalar, self.rd, latency);
            }
            Format::Rr | Format::Rri => {
                read(Scalar, self.ra);
                write(Scalar, self.rd, latency);
            }
            Format::Ri => write(Scalar, self.rd, latency),
            Format::Mem | Format::Vmem => {
                let bank = if spec.format == Format::Vmem {
                    Vector
                } else {
                    Scalar
                };
                read(Scalar, self.ra);
                if spec.name.starts_with("st.") || self.opcode == Opcode::Vst {
                    read(bank, self.rd);
                } else {
                    write(bank, self.rd, latency);
                }
                if self.opcode == Opcode::LdC {
                    read(Scalar, self.rd);
                }
                if matches!(self.descriptor,Descriptor::Memory(m) if m.post.is_some()) {
                    write(Scalar, self.ra, Visibility::Fixed(1));
                }
            }
            Format::Gather => {
                read(Scalar, self.ra);
                read(Vector, self.rb);
                write(Vector, self.rd, latency);
            }
            Format::Async => read(Scalar, self.ra),
            Format::Wait => write(Scalar, self.rd, latency),
            Format::Cmp | Format::Tbit => {
                read(Scalar, self.ra);
                if spec.format == Format::Cmp {
                    read(Scalar, self.rb);
                }
                if matches!(self.descriptor,Descriptor::Compare(n) if n>=2) {
                    read(Predicate, self.rd);
                    read(Predicate, self.rd + 1);
                }
                write(Predicate, self.rd, latency);
                write(Predicate, self.rd + 1, latency);
            }
            Format::Check => read(Scalar, self.rd),
            Format::Bget => {
                read(Branch, self.ra);
                write(Scalar, self.rd, latency);
            }
            Format::Bset => {
                read(Scalar, self.ra);
                write(Branch, self.rd, latency);
            }
            Format::Bbranch => read(Branch, self.rd),
            Format::Call => write(Branch, 0, latency),
            Format::Ret => read(Branch, 0),
            Format::Prep => write(Branch, self.rd, latency),
            Format::Lcget => {
                read(Lc, 0);
                write(Scalar, self.rd, latency);
            }
            Format::Lcset => {
                read(Scalar, self.ra);
                write(Lc, 0, latency);
            }
            Format::Loopbranch => {
                read(Lc, 0);
                write(Lc, 0, latency);
                if self.opcode == Opcode::BrCtop {
                    read(Ec, 0);
                    read(Rrb, 0);
                    write(Ec, 0, latency);
                    write(Rrb, 0, latency);
                    for p in 8..16 {
                        read(Predicate, p);
                    }
                    // New logical p8 is old logical p15's physical location.
                    write(Predicate, 15, latency);
                }
            }
            Format::Loopset => {
                read(Scalar, self.ra);
                write(Lc, 0, latency);
                write(Ec, 0, latency);
                write(Rrb, 0, latency);
                for p in 8..16 {
                    writes.push(Destination {
                        register: Register::new(Predicate, p),
                        visibility: latency,
                        binding: Binding::Physical,
                    });
                }
            }
            Format::Bitfield => {
                if self.opcode == Opcode::Dep {
                    read(Scalar, self.rd);
                    read(Scalar, self.rb);
                } else {
                    read(Scalar, self.ra);
                }
                write(Scalar, self.rd, latency);
            }
            Format::Select => {
                read(Scalar, self.ra);
                read(Scalar, self.rb);
                if let Descriptor::Predicate(p) = self.descriptor {
                    read(Predicate, p);
                }
                write(Scalar, self.rd, latency);
            }
            Format::Plogic => {
                read(Predicate, self.ra);
                if self.opcode != Opcode::Pnot {
                    read(Predicate, self.rb);
                }
                write(Predicate, self.rd, latency);
            }
            Format::Srget => {
                reads.push(sr(self.ra));
                write(Scalar, self.rd, latency);
            }
            Format::Srset => {
                read(Scalar, self.ra);
                writes.push(Destination {
                    register: sr(self.rd),
                    visibility: latency,
                    binding: Binding::Issue,
                });
            }
            Format::Dma | Format::Dma2d | Format::Dmalist | Format::Ifetch => {
                read(Scalar, self.rd);
                read(Scalar, self.ra);
                read(Scalar, self.rb);
                if let Descriptor::Dma {
                    row_bytes, stride, ..
                } = self.descriptor
                {
                    if let Some(n) = row_bytes {
                        read(Scalar, n);
                    }
                    if let Some(n) = stride {
                        read(Scalar, n);
                    }
                }
            }
            Format::Tagwrite | Format::Cas | Format::Send => {
                read(Scalar, self.ra);
                read(Scalar, self.rb);
                if let Descriptor::Expected(n) = self.descriptor {
                    read(Scalar, n);
                }
            }
            Format::Recv => write(Scalar, self.rd, latency),
            Format::Scconfig => {
                read(Scalar, self.ra);
                read(Scalar, self.rb);
            }
            Format::Scload | Format::Scstore => {
                read(Scalar, self.ra);
                if spec.format == Format::Scstore {
                    read(Scalar, self.rd);
                } else {
                    write(Scalar, self.rd, latency);
                }
                write(Predicate, self.rb, latency);
            }
            Format::Scdma | Format::Scaddr => {
                if self.opcode != Opcode::ScFlush {
                    read(Scalar, self.ra);
                }
            }
            Format::Typed | Format::Vfma => {
                let scalar = matches!(spec.kind, Kind::ScalarBinary | Kind::ScalarFma);
                let source_bank = if scalar || spec.kind == Kind::Broadcast {
                    Scalar
                } else {
                    Vector
                };
                read(source_bank, self.ra);
                if matches!(
                    spec.kind,
                    Kind::ScalarBinary
                        | Kind::ScalarFma
                        | Kind::VectorBinary
                        | Kind::VectorCompare
                        | Kind::VectorSelect
                        | Kind::VectorFma
                        | Kind::Bf16Dot
                        | Kind::Int8Dot
                ) {
                    read(source_bank, self.rb);
                }
                if let Descriptor::Typed { acc, explicit, .. } = self.descriptor {
                    if matches!(
                        spec.kind,
                        Kind::ScalarFma | Kind::VectorFma | Kind::Bf16Dot | Kind::Int8Dot
                    ) {
                        read(source_bank, if explicit { acc } else { self.rd });
                    }
                    if spec.kind == Kind::VectorSelect {
                        read(Scalar, acc);
                    }
                }
                write(
                    if scalar
                        || matches!(
                            spec.kind,
                            Kind::Extract | Kind::Reduction | Kind::VectorCompare
                        )
                    {
                        Scalar
                    } else {
                        Vector
                    },
                    self.rd,
                    latency,
                );
            }
            Format::Convert => {
                read(Vector, self.ra);
                write(Vector, self.rd, latency);
            }
            Format::Vvv => {
                read(Vector, self.ra);
                read(Vector, self.rb);
                write(Vector, self.rd, latency);
            }
            Format::Vv => {
                read(Vector, self.rd);
                read(Vector, self.ra);
                write(Vector, self.rd, latency);
            }
            Format::Rvv => {
                read(Vector, self.ra);
                read(Vector, self.rb);
                write(Scalar, self.rd, latency);
            }
            Format::Rvr => {
                read(Vector, self.ra);
                read(Scalar, self.rb);
                write(Scalar, self.rd, latency);
            }
            _ => {}
        }
        if reads.iter().any(|r| {
            matches!(r.bank, Bank::Scalar) && r.index >= 32
                || matches!(r.bank, Bank::Vector) && r.index >= 16
                || matches!(r.bank, Bank::Predicate) && r.index >= 8
        }) || writes.iter().any(|d| {
            d.binding == Binding::Issue
                && (matches!(d.register.bank, Bank::Scalar) && d.register.index >= 32
                    || matches!(d.register.bank, Bank::Vector) && d.register.index >= 16
                    || matches!(d.register.bank, Bank::Predicate) && d.register.index >= 8)
        }) {
            reads.push(Register::new(Rrb, 0));
        }
        reads.sort();
        reads.dedup();
        let mut result: Vec<_> = reads.into_iter().map(Access::Read).collect();
        result.extend(writes.into_iter().map(Access::Write));
        result
    }
    pub fn resources(&self) -> Vec<ResourceEffect> {
        use ResourceEffect::*;
        use TagBank::*;
        let mut v = vec![];
        for a in self.accesses() {
            if let Access::Write(d) = a
                && matches!(d.register.bank, Bank::Scalar | Bank::Vector)
                && !d.register.constant()
                && self.opcode != Opcode::LdC
            {
                v.push(ActForget(d.register.bank, d.register.index));
            }
        }
        match self.opcode {
            Opcode::LdA | Opcode::LdSa => v.push(ActReplace(self.rd)),
            Opcode::LdC => {
                v.push(ActRead(self.rd));
                v.push(ActReplace(self.rd));
            }
            Opcode::ChkA => v.push(ActRead(self.rd)),
            Opcode::StS => v.push(SsbAppend),
            Opcode::Scommit => v.push(SsbCommit),
            Opcode::Sabort => v.push(SsbAbort),
            Opcode::LdgAsync
            | Opcode::Stg
            | Opcode::AmoAdd
            | Opcode::AmoCas
            | Opcode::AmoSwap
            | Opcode::MboxSend => v.push(Allocate(Async, self.rd)),
            Opcode::LdgWait => v.push(Consume(Async, self.ra)),
            Opcode::DmaWait => v.push(Consume(Dma, self.rd)),
            Opcode::Fence => v.push(Fence),
            Opcode::TagCancel => v.push(Cancel(if self.ra == 0 { Async } else { Dma }, self.rd)),
            Opcode::Bprep => v.push(Prepare(self.rd)),
            Opcode::Bset => v.push(InvalidatePreparation(self.rd)),
            Opcode::BrReg => v.push(ReadPreparation(Some(self.rd))),
            Opcode::BrCall => {
                v.push(ReadPreparation(None));
                v.push(InvalidatePreparation(0));
            }
            Opcode::BrRet => v.push(ReadPreparation(None)),
            Opcode::MovRs if (8..=15).contains(&self.rd) => {
                v.push(InvalidatePreparation(self.rd - 8))
            }
            Opcode::ScLdw | Opcode::ScLdd | Opcode::ScStw | Opcode::ScStd => v.push(CacheLookup),
            Opcode::MboxRecv => v.push(MailboxReceive),
            _ => {}
        }
        if let Descriptor::Dma { tag, .. } = self.descriptor {
            v.push(Allocate(Dma, tag));
        }
        if self.opcode.spec().name.starts_with("sc.")
            && self.opcode.spec().format != Format::Scload
            && self.opcode.spec().format != Format::Scstore
        {
            v.push(CacheControl);
        }
        v
    }
}
