//! Architectural issue faults and required checks. Static scheduling/resource
//! proofs are performed independently; a fault can never discharge them.
use super::{
    inputs::AnalysisInputs,
    memory::{DynamicCheckKind, Environment},
    model::*,
    state::ContextFacts,
};
use crate::v1::{Access, Bank, Bundle, Descriptor, Instruction, Opcode, diagnostic::Cause};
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
        Sabort | Scommit | ScFlush | TagCancel | Add | Sub | And | Or | Xor | Shl | Shr | Sra
        | Mul | Mulhu | Mulhs | Addi | Mov | Movi | CmpEq | CmpLt | CmpLtu | Popc | Clz | Ctz
        | Bswap | Bget | LcGet | CmpNe | CmpLe | CmpGt | CmpGe | CmpLeu | CmpGtu | CmpGeu
        | Shli | Shri | Srai | Roti | Rot | Andn | Min | Max | Minu | Maxu | Extr | Dep | Sel
        | Tbit | Pand | Por | Pnot | VarintLen | VarintElen | Fadd | Fsub | Fmul | Fma | Vadd
        | Vsub | Vmul | Vmin | Vmax | Vabs | Vcmp | Vsel | Vbcast | Vext | VredAdd | VredMax
        | Vfma | Vcvt | VdotbF32 | Vdot8I32 | Vrcp | Vrsq | Vexp2 | Vand | Vor | Vxor | Vshl
        | Vshr | Vsra | Vperm | Vfindb | Vcmpeqb | Crc32c | Hmix | Clmul | Clmulh | Pext | Pdep
        | Aesenc | Aesenclast | Aesdec | Aesdeclast | Sha256r | Sha256msg | Vmatchlen | Br
        | NopN | Halt | ChkS | ChkA | BrCall | Bprep | BrCloop | BrCtop | Eret => Policy::None,
        LdLsd | StLsd | LdLsw | StLsw | LdLsbU | StLsb | LdA | LdC | StS | LdLsh | LdLshU
        | LdLswU | LdLsb | Vld | Vst | Vgather | StLsh => Policy::Local,
        LdS | LdSa => Policy::Suppressed,
        LdgAsync | Stg | AmoAdd | AmoCas | AmoSwap => Policy::Global,
        MboxSend => Policy::Mail,
        DmaGet | DmaGet2d | DmaPut | DmaCopy | DmaGather | DmaScatter | Ifetch => Policy::Dma,
        ScCfg | ScLdw | ScLdd | ScStw | ScStd | ScFill | ScPin | ScUnpin | ScInv => Policy::Cache,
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
    pub candidates: Vec<(usize, Cause, DynamicCheckKind)>,
    pub definite: bool,
}
fn source_poison(i: &Instruction, b: &BankFacts) -> bool {
    if i.opcode == Opcode::LdC {
        // A poisoned old destination forces a reload. Only the address
        // operand can raise Poison for this instruction.
        return b.r(i.ra).poison;
    }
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
fn all_global_addresses(
    range: super::domain::WordRange,
    bytes: u64,
    alignment: u64,
    profile: &crate::v1::profile::MachineProfile,
) -> bool {
    if bytes == 0 {
        return true;
    }
    let aligned = range.min().is_multiple_of(alignment)
        && (range.singleton().is_some() || range.stride().is_multiple_of(alignment));
    let fits = |base: u64, size: u64| {
        range.min() >= base && range.max() as u128 + bytes as u128 <= base as u128 + size as u128
    };
    aligned
        && (fits(0, profile.dram_bytes)
            || fits(1u64 << 60, profile.shared_bytes)
            || (0..profile.cores()).any(|core| {
                (0..4).any(|thread| {
                    fits(
                        (2u64 << 60) | ((core as u64) << 48) | ((thread as u64) << 46),
                        profile.local_bytes,
                    )
                })
            }))
}
fn all_strided_dma_addresses(
    i: &Instruction,
    s: &BankFacts,
    p: &crate::v1::profile::MachineProfile,
) -> bool {
    let Descriptor::Dma {
        row_bytes: Some(width),
        stride: Some(stride),
        ..
    } = i.descriptor
    else {
        return false;
    };
    let rows = s.r(i.rb).range.max();
    let width = s.r(width).range.max();
    let Some(bytes) = rows.checked_mul(width) else {
        return false;
    };
    if bytes == 0 {
        return true;
    }
    if bytes > p.max_dma_bytes
        || s.r(i.rd).range.max() as u128 + bytes as u128 > p.local_bytes as u128
    {
        return false;
    }
    let Some(first) = s.r(i.ra).range.singleton() else {
        return false;
    };
    let Some((low, envelope)) =
        super::memory::strided_envelope(first, rows, width, s.r(stride).range)
    else {
        return false;
    };
    all_global_addresses(super::domain::WordRange::constant(low), envelope, 1, p)
}
fn all_dma_addresses(
    i: &Instruction,
    s: &BankFacts,
    p: &crate::v1::profile::MachineProfile,
) -> bool {
    if i.opcode == Opcode::DmaGet2d {
        return all_strided_dma_addresses(i, s, p);
    }
    let bytes = s.r(i.rb).range.max();
    if bytes > p.max_dma_bytes {
        return false;
    }
    if bytes == 0 {
        return true;
    }
    let local = |r| s.r(r).range.max() as u128 + bytes as u128 <= p.local_bytes as u128;
    let global = |r| all_global_addresses(s.r(r).range, bytes, 1, p);
    match i.opcode {
        Opcode::DmaGet => local(i.rd) && global(i.ra),
        Opcode::DmaPut => local(i.ra) && global(i.rd),
        Opcode::DmaCopy => global(i.rd) && global(i.ra),
        Opcode::Ifetch => {
            s.r(i.rd).range.singleton().is_some_and(|dst| {
                dst.is_multiple_of(4)
                    && s.r(i.rb).range.singleton().is_some_and(|n| {
                        n.is_multiple_of(4) && dst as u128 + n as u128 <= p.code_bytes() as u128
                    })
            }) && global(i.ra)
        }
        _ => false,
    }
}
fn all_cache_addresses(
    i: &Instruction,
    s: &BankFacts,
    p: &crate::v1::profile::MachineProfile,
) -> bool {
    if i.opcode == Opcode::ScCfg {
        let (Some(base), Some(cfg)) = (s.r(i.ra).range.singleton(), s.r(i.rb).range.singleton())
        else {
            return false;
        };
        if cfg == 0 {
            return base == 0;
        }
        if cfg >> 12 != 0
            || cfg & (1 << 11) == 0
            || !(6..=10).contains(&(cfg & 15))
            || ((cfg >> 4) & 15) > 11
        {
            return false;
        }
        let line = 1u64 << (cfg & 15);
        let entries = (1u64 << ((cfg >> 4) & 15)) * (((cfg >> 8) & 3) + 1);
        return entries <= p.cache_entries as u64
            && base.is_multiple_of(line)
            && base as u128 + line as u128 * entries as u128 <= p.local_bytes as u128;
    }
    let Some(cache) = &s.resources.cache else {
        return false;
    };
    let mut range = s.r(i.ra).range;
    let lookup = matches!(
        i.opcode,
        Opcode::ScLdw | Opcode::ScLdd | Opcode::ScStw | Opcode::ScStd
    );
    let bytes = if lookup {
        i.opcode.spec().width as u64
    } else if i.opcode == Opcode::ScFill {
        cache.line
    } else {
        1
    };
    if i.opcode == Opcode::ScFill {
        range = super::domain::WordRange::new(
            range.min() / cache.line * cache.line,
            range.max() / cache.line * cache.line,
            cache.line,
        )
        .unwrap();
    }
    all_global_addresses(range, bytes, if lookup { bytes } else { 1 }, p)
}
/// Use byte footprints from the pre-issue bank. Unknown guards or addresses
/// retain both the cancellation and the possible successful issue. The first
/// participating syllable owns the overlap fault in bundle fault order.
fn bundle_overlaps(
    b: &Bundle,
    s: &BankFacts,
    env: &Environment<'_>,
) -> super::VerificationResult<Vec<(usize, bool)>> {
    let accesses: Vec<_> = b
        .instructions
        .iter()
        .filter_map(|i| {
            let p = s.p(i.guard);
            let truth = s.registers.predicates[p as usize].truth;
            (truth & 2 != 0 && matches!(policy(i.opcode), Policy::Local | Policy::Suppressed))
                .then_some((i, p, truth))
        })
        .collect();
    if accesses.len() < 2 {
        return Ok(vec![]);
    }
    let mut evidence = super::memory::Evidence::default();
    let footprints: Vec<_> = accesses
        .iter()
        .map(|(i, _, _)| {
            // This helper derives only local bytes. Invalid footprints are handled
            // by the individual address policy; mandatory ownership/lease checks
            // still run for every possible issue through transfer::audit/issue.
            super::memory::footprints(i, s, env, &mut evidence, b.pc).map(Option::unwrap_or_default)
        })
        .collect::<super::VerificationResult<_>>()?;
    let mut result = vec![];
    for (n, (i, p, truth)) in accesses.iter().enumerate() {
        for (m, (j, q, other_truth)) in accesses.iter().enumerate().skip(n + 1) {
            if s.registers.exclusive.contains(&pair(*p, *q)) {
                continue;
            }
            for a in &footprints[n] {
                for c in &footprints[m] {
                    if a.conflicts(c) {
                        let must = *truth == 2
                            && *other_truth == 2
                            && super::memory::local_access(i, s, env).is_some_and(|a| a.all_valid)
                            && super::memory::local_access(j, s, env).is_some_and(|a| a.all_valid)
                            && a.definitely_overlaps(c);
                        result.push((i.syllable, must));
                    }
                }
            }
        }
    }
    Ok(result)
}

/// Possible causes are an overapproximation when operands are abstract. A known
/// first fault stops later candidates; no inactive operation contributes a fault.
pub(crate) fn issue(
    b: &Bundle,
    c: &ContextFacts,
    input: &AnalysisInputs<'_>,
    env: &Environment<'_>,
) -> super::VerificationResult<IssueFaults> {
    let s = &c.bank;
    let mut result = IssueFaults::default();
    let overlaps = bundle_overlaps(b, s, env)?;
    for i in &b.instructions {
        let guard = s.registers.predicates[s.p(i.guard) as usize].truth;
        if guard & 2 == 0 {
            continue;
        }
        let mut causes = vec![];
        let mut must = false;
        let p = policy(i.opcode);
        if i.opcode == Opcode::Ifetch && !s.supervisor {
            result.candidates.push((
                i.syllable,
                Cause::Privilege,
                DynamicCheckKind::SupervisorAccess,
            ));
            result.definite = guard == 2;
            break;
        }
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
                let access = super::memory::local_access(i, s, env).unwrap();
                must = access.footprint.is_none();
                if !access.all_valid {
                    causes.push(Cause::Data);
                }
            }
            Policy::Global => {
                if !all_global_addresses(s.r(i.ra).range, 8, 8, input.profile()) {
                    causes.push(Cause::Data);
                }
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
                if !zero_dma(i, s) && !all_dma_addresses(i, s, input.profile()) {
                    causes.push(Cause::Data);
                }
            }
            Policy::Cache => {
                if !all_cache_addresses(i, s, input.profile()) {
                    causes.push(Cause::Data);
                }
            }
            Policy::Indirect => {
                if i.opcode == Opcode::BrReg {
                    let k = i.rd as usize;
                    let token_matches = s.registers.branch[k]
                        .range
                        .singleton()
                        .and_then(|v| usize::try_from(v).ok())
                        .is_some_and(|pc| {
                            input.program().control().indirect.contains(&pc)
                                && s.registers.preparations[k].as_ref().is_some_and(|prep| {
                                    prep.targets.len() == 1 && prep.targets.contains(&pc)
                                })
                        });
                    if !token_matches {
                        causes.push(Cause::Fetch);
                    }
                } else {
                    let known = s.registers.branch[0].range.singleton();
                    let legal = known
                        .and_then(|t| usize::try_from(t).ok())
                        .is_some_and(|t| input.program().control().returns.contains(&t));
                    if !legal {
                        causes.push(Cause::Fetch);
                        must = known.is_some();
                    }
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
        let mut overlap = false;
        for (_, definite) in overlaps.iter().filter(|(site, _)| *site == i.syllable) {
            overlap = true;
            if !causes.contains(&Cause::Data) {
                causes.push(Cause::Data);
            }
            must |= definite;
        }
        result.candidates.extend(causes.into_iter().map(|cause| {
            let kind = if cause == Cause::Data && overlap {
                DynamicCheckKind::BundleMemoryOverlap
            } else {
                check_kind(cause, i.opcode)
            };
            (i.syllable, cause, kind)
        }));
        if must && guard == 2 {
            result.definite = true;
            break;
        }
    }
    Ok(result)
}
fn check_kind(cause: Cause, op: Opcode) -> DynamicCheckKind {
    match cause {
        Cause::Poison => DynamicCheckKind::OperandPoison,
        Cause::Varint => DynamicCheckKind::ParsingValidity,
        Cause::Fetch if op == Opcode::BrReg => DynamicCheckKind::PreparedTargetMembership,
        Cause::Fetch => DynamicCheckKind::ReturnMembership,
        Cause::Privilege => DynamicCheckKind::SupervisorAccess,
        _ => DynamicCheckKind::IssueValueConstraints,
    }
}

#[cfg(test)]
mod address_oracle {
    use super::super::{domain::WordRange, state::AnalysisState, tests::fixture};
    use super::*;
    use crate::v1::{deployment::ContextId, profile::MachineProfile};
    #[test]
    fn strided_dma_fault_elision_matches_a_reduced_row_oracle() {
        let p = MachineProfile::reference();
        let image =
            fixture::state_model_image("{dma.get2d 1,2,3 [0xa20]}\n{halt 0,0,0}", 0, false, 5);
        let input = AnalysisInputs::new(&image, &p).unwrap();
        let bundle = &input.program().bundles()[&0];
        let id = ContextId { core: 0, thread: 0 };
        let mut state = AnalysisState::bootstrap(&input).unwrap();
        let env = Environment {
            code_regions: None,
            local_words: None,
            context: id,
            deployment: input.deployment(),
            profile: &p,
            proofs: input.proofs(),
            ownership: None,
            control_reads: None,
        };
        for dst in [0, p.local_bytes - 16, p.local_bytes, u64::MAX] {
            for base in [
                0,
                4,
                31,
                p.dram_bytes - 8,
                p.dram_bytes,
                1u64 << 60,
                (1u64 << 60) + p.shared_bytes - 8,
                u64::MAX - 8,
            ] {
                for count in [0, 1, 2, 3] {
                    for width in [0, 1, 8, 32] {
                        for stride in [-32i64, -8, -1, 0, 8, 32, i64::MAX, i64::MIN] {
                            let c = state.contexts.get_mut(&id).unwrap();
                            for (index, value) in [dst, base, count, width, stride as u64]
                                .into_iter()
                                .enumerate()
                            {
                                c.bank.registers.scalar[index + 1].range =
                                    WordRange::constant(value);
                            }
                            let region = if base >> 60 == 1 {
                                (1i128 << 60, (1i128 << 60) + p.shared_bytes as i128)
                            } else {
                                (0, p.dram_bytes as i128)
                            };
                            let valid = count == 0
                                || width == 0
                                || (dst as u128 + (count * width) as u128 <= p.local_bytes as u128
                                    && (0..count).all(|row| {
                                        let first = base as i128 + row as i128 * stride as i128;
                                        first >= region.0 && first + width as i128 <= region.1
                                    }));
                            let actual = issue(bundle, c, &input, &env).unwrap();
                            assert_eq!(
                                actual
                                    .candidates
                                    .iter()
                                    .any(|(_, cause, _)| *cause == Cause::Data),
                                !valid,
                                "destination {dst} source {base} rows {count} width {width} stride {stride}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn exact_addresses_challenge_removed_impossible_fault_paths() {
        let p = MachineProfile::reference();
        let mut cases = 0;
        for name in ["ld.lsb.u", "ld.lsh.u", "ld.lsw.u", "ld.lsd", "vld"] {
            for offset in [-9i64, 0, 9] {
                let source = format!(
                    "{{{name} 8,1,0 [0,{}]}}\n{{halt 0,0,0}}",
                    (offset as u64) & 0xfffffff
                );
                let image = fixture::state_model_image(&source, 0, false, 5);
                let input = AnalysisInputs::new(&image, &p).unwrap();
                let bundle = &input.program().bundles()[&0];
                let width = bundle.instructions[0].opcode.spec().width as i128;
                let id = ContextId { core: 0, thread: 0 };
                let mut state = AnalysisState::bootstrap(&input).unwrap();
                let env = Environment {
                    code_regions: None,
                    local_words: None,
                    context: id,
                    deployment: input.deployment(),
                    profile: &p,
                    proofs: input.proofs(),
                    ownership: None,
                    control_reads: None,
                };
                for base in [
                    0,
                    1,
                    7,
                    8,
                    p.local_bytes - 40,
                    p.local_bytes - 1,
                    u64::MAX - 20,
                ] {
                    for stride in [1, 2, 8] {
                        let range = WordRange::new(base, base + 15, stride).unwrap();
                        state.contexts.get_mut(&id).unwrap().bank.registers.scalar[1].range = range;
                        let result = issue(bundle, &state.contexts[&id], &input, &env).unwrap();
                        let mut bad = false;
                        let mut good = false;
                        for x in (range.min()..=range.max()).step_by(stride as usize) {
                            let address = x as i128 + offset as i128;
                            let valid = address >= 0
                                && address + width <= p.local_bytes as i128
                                && address % width == 0;
                            good |= valid;
                            bad |= !valid;
                        }
                        assert_eq!(
                            result.candidates.iter().any(|(_, c, _)| *c == Cause::Data),
                            bad,
                            "{name} {range:?} offset {offset}"
                        );
                        assert!(!result.definite || !good);
                        cases += 1;
                    }
                }
            }
        }
        for base in [
            0,
            7,
            p.dram_bytes - 8,
            1u64 << 60,
            (1u64 << 60) + p.shared_bytes - 8,
            2u64 << 60,
            u64::MAX - 20,
        ] {
            let r = WordRange::new(base, base + 15, 1).unwrap();
            for bytes in [0, 1, 8, 64] {
                for alignment in [1, 8] {
                    let exact = (r.min()..=r.max()).all(|a| {
                        bytes == 0
                            || a % alignment == 0
                                && ((a as u128 + bytes as u128 <= p.dram_bytes as u128)
                                    || (a >= 1u64 << 60
                                        && a as u128 + bytes as u128
                                            <= (1u128 << 60) + p.shared_bytes as u128)
                                    || (a >> 60 == 2
                                        && ((a >> 48) & 0xfff) < p.cores() as u64
                                        && (a & 0x3fff_0000_0000) == 0
                                        && (a & 0xffff_ffff) as u128 + bytes as u128
                                            <= p.local_bytes as u128))
                    });
                    assert_eq!(all_global_addresses(r, bytes, alignment, &p), exact);
                    cases += 1;
                }
            }
        }
        println!("V1_ADDRESS_FAULT_ORACLE cases={cases}");
    }
}
