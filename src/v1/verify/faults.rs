//! Architectural issue faults and required checks. Static scheduling/resource
//! proofs are performed independently; a fault can never discharge them.
use super::{
    inputs::AnalysisInputs,
    memory::{DynamicCheckKind, Environment},
    model::*,
    state::ContextFacts,
};
use crate::v1::{Access, Bank, Bundle, Descriptor, Format, Instruction, Opcode, diagnostic::Cause};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Policy {
    None,
    Local,
    Suppressed,
    Global,
    Mail,
    Dma,
    Cache,
    PoisonWrite,
    ControlRead,
    ControlWrite,
    Indirect,
    Parsing,
    Wait,
    Trap,
}
pub(crate) fn policy(op: Opcode) -> Policy {
    use Opcode::*;
    match op {
        Sabort | TagCancel | Add | Sub | And | Or | Xor | Shl | Shr | Sra | Mul | Mulhu | Mulhs
        | Addi | Mov | Movi | CmpEq | CmpLt | CmpLtu | Popc | Clz | Ctz | Bswap | Bget | LcGet
        | CmpNe | CmpLe | CmpGt | CmpGe | CmpLeu | CmpGtu | CmpGeu | Shli | Shri | Srai | Roti
        | Rot | Andn | Min | Max | Minu | Maxu | Extr | Dep | Sel | Tbit | Pand | Por | Pnot
        | VarintLen | VarintElen | Fadd | Fsub | Fmul | Fma | Vadd | Vsub | Vmul | Vmin | Vmax
        | Vabs | Vcmp | Vsel | Vbcast | Vext | VredAdd | VredMax | Vfma | Vcvt | VdotbF32
        | Vdot8I32 | Vrcp | Vrsq | Vexp2 | Vand | Vor | Vxor | Vshl | Vshr | Vsra | Vperm
        | Vfindb | Vcmpeqb | Crc32c | Hmix | Clmul | Clmulh | Pext | Pdep | Aesenc | Aesenclast
        | Aesdec | Aesdeclast | Sha256r | Sha256msg | Vmatchlen | Br | NopN | Halt | ChkS
        | ChkA | BrCall | Bprep | BrCloop | BrCtop | Eret => Policy::None,
        LdLsd | StLsd | LdLsw | StLsw | LdLsbU | StLsb | LdA | LdC | StS | LdLsh | LdLshU
        | LdLswU | LdLsb | Vld | Vst | Vgather | StLsh => Policy::Local,
        LdS | LdSa => Policy::Suppressed,
        LdgAsync | Stg | AmoAdd | AmoCas | AmoSwap => Policy::Global,
        MboxSend => Policy::Mail,
        DmaGet | DmaGet2d | DmaPut | DmaCopy | DmaGather | DmaScatter | Ifetch => Policy::Dma,
        Scommit | ScCfg | ScLdw | ScLdd | ScStw | ScStd | ScFill | ScPin | ScUnpin | ScFlush
        | ScInv => Policy::Cache,
        Bset | LcSet | LoopSet => Policy::PoisonWrite,
        MovSr => Policy::ControlRead,
        MovRs => Policy::ControlWrite,
        BrRet | BrReg => Policy::Indirect,
        VarintD | VarintE => Policy::Parsing,
        LdgWait | Fence | DmaWait | MboxRecv => Policy::Wait,
        Trap => Policy::Trap,
    }
}
#[derive(Default)]
pub(crate) struct IssueFaults {
    pub candidates: Vec<(usize, Cause)>,
    pub definite: bool,
}
fn source_poison(i: &Instruction, b: &BankFacts) -> bool {
    i.accesses().iter().any(|a| match a {
        Access::Read(r) => {
            let r = r.physical(b.registers.rrb);
            match r.bank {
                Bank::Scalar => b.registers.scalar[r.index as usize].poison,
                Bank::Vector => b.registers.vector[r.index as usize].poison,
                _ => false,
            }
        }
        _ => false,
    })
}
fn invalid_control(i: &Instruction, c: &ContextFacts) -> bool {
    let b = &c.bank;
    let Some(v) = b.r(i.ra).range.singleton() else {
        return false;
    };
    match i.rd {
        1 => v & !7 != 0,
        4 => v >= 64,
        22 => v > 3,
        23 => v > 1,
        24..=27 => v == 0,
        28 | 29 => v > 65535,
        32 => {
            let bank = (v >> 6) & 3;
            let index = v & 63;
            v >= 1024
                || (bank != 1 && v >> 8 != 0)
                || match bank {
                    0 => false,
                    1 => index >= 32,
                    2 => index >= 16,
                    _ => index > 10,
                }
        }
        34 => v > 1,
        _ => false,
    }
}
fn parse_invalid(i: &Instruction, b: &BankFacts) -> Option<bool> {
    let a = b.r(i.ra).range.singleton()?;
    if i.opcode == Opcode::VarintE {
        return Some(a >= 1u64 << 56);
    }
    let high = b.r(i.rb).range.singleton()?;
    let bytes: [u8; 16] = std::array::from_fn(|n| {
        if n < 8 {
            (a >> (8 * n)) as u8
        } else {
            (high >> (8 * (n - 8))) as u8
        }
    });
    for (n, byte) in bytes.iter().enumerate().take(10) {
        if n == 9 {
            return Some(*byte > 1);
        }
        if byte & 128 == 0 {
            return Some(false);
        }
    }
    Some(true)
}
fn zero_dma(i: &Instruction, b: &BankFacts) -> bool {
    if b.r(i.rb).range.singleton() == Some(0) {
        return true;
    }
    matches!(i.descriptor,Descriptor::Dma{row_bytes:Some(r),..} if b.r(r).range.singleton()==Some(0))
}
/// Possible causes are an overapproximation when operands are abstract. A known
/// first fault stops later candidates; no inactive operation contributes a fault.
pub(crate) fn issue(
    b: &Bundle,
    c: &ContextFacts,
    input: &AnalysisInputs<'_>,
    env: &Environment<'_>,
) -> IssueFaults {
    let s = &c.bank;
    let mut result = IssueFaults::default();
    for i in &b.instructions {
        let guard = s.registers.predicates[s.p(i.guard) as usize].truth;
        if guard & 2 == 0 {
            continue;
        }
        let mut causes = vec![];
        let mut must = false;
        let p = policy(i.opcode);
        let rejects_poison = matches!(
            p,
            Policy::Local
                | Policy::Suppressed
                | Policy::Global
                | Policy::Mail
                | Policy::Dma
                | Policy::Cache
                | Policy::PoisonWrite
                | Policy::ControlWrite
        );
        if rejects_poison && source_poison(i, s) {
            causes.push(Cause::Poison);
        }
        match p {
            Policy::Local => {
                causes.push(Cause::Data);
                if matches!(i.opcode.spec().format, Format::Mem | Format::Vmem)
                    && let Descriptor::Memory(m) = i.descriptor
                {
                    must = env
                        .local(s.r(i.ra), m.offset, i.opcode.spec().width as u64, false)
                        .is_none();
                }
            }
            Policy::Global => {
                causes.push(Cause::Data);
            }
            Policy::Mail => {
                let route = s.r(i.ra).range;
                let limit = (input.profile().cores() as u64) * 4;
                if route.max() >= limit {
                    causes.push(Cause::Data);
                }
                must = route.min() >= limit;
            }
            Policy::Dma => {
                if !zero_dma(i, s) {
                    causes.push(Cause::Data);
                }
            }
            Policy::Cache => {
                causes.push(Cause::Data);
            }
            Policy::Indirect => {
                causes.push(Cause::Fetch);
                if i.opcode == Opcode::BrRet {
                    must = s.registers.branch[0].range.singleton().is_some_and(|t| {
                        usize::try_from(t)
                            .ok()
                            .is_none_or(|t| !input.program().control().returns.contains(&t))
                    });
                }
            }
            Policy::ControlRead => {
                if !s.supervisor && i.ra >= 16 && !matches!(i.ra, 23 | 30) {
                    causes = vec![Cause::Privilege];
                    must = true;
                } else if matches!(i.ra, 32..=34) && c.suspended.is_none() {
                    causes = vec![Cause::Illegal];
                    must = true;
                }
            }
            Policy::ControlWrite => {
                let readonly = !matches!(i.rd,1..=4|8..=17|22..=29|32..=34);
                if readonly || !s.supervisor && !matches!(i.rd,2..=4|8..=15) {
                    causes = vec![Cause::Privilege];
                    must = true;
                } else if (matches!(i.rd, 17 | 22 | 32..=34) && c.suspended.is_none())
                    || invalid_control(i, c)
                {
                    causes.push(Cause::Illegal);
                    must = true;
                }
            }
            Policy::Parsing => {
                let invalid = parse_invalid(i, s);
                if invalid != Some(false) {
                    causes.push(Cause::Varint);
                }
                must = invalid == Some(true) && !source_poison(i, s);
            }
            Policy::Trap => {
                causes.push(Cause::Trap);
                must = true;
            }
            Policy::None | Policy::Suppressed | Policy::PoisonWrite | Policy::Wait => {}
        }
        result
            .candidates
            .extend(causes.into_iter().map(|cause| (i.syllable, cause)));
        if must && guard == 2 {
            result.definite = true;
            break;
        }
    }
    result
}
pub(crate) fn check_kind(cause: Cause, op: Opcode) -> DynamicCheckKind {
    match cause {
        Cause::Poison => DynamicCheckKind::OperandPoison,
        Cause::Varint => DynamicCheckKind::ParsingValidity,
        Cause::Fetch if op == Opcode::BrReg => DynamicCheckKind::PreparedTargetMembership,
        Cause::Fetch => DynamicCheckKind::ReturnMembership,
        Cause::Privilege => DynamicCheckKind::SupervisorAccess,
        _ => DynamicCheckKind::IssueValueConstraints,
    }
}
