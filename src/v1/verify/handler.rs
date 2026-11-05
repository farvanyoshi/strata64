//! Mandatory static admission for the drained trap bank. Dynamic faults cannot
//! discharge these restrictions; concrete repair authorization is separate.
use super::{
    VerificationResult as Result,
    analysis::Budget,
    checker::CheckedInvariants,
    inputs::{AnalysisIdentity, AnalysisInputs},
    model::{BankFacts, error},
    state::ContextFacts,
};
use crate::v1::{Bundle, Instruction, Opcode, deployment::ContextId};
use std::collections::{BTreeMap, BTreeSet};

pub const POLICY_REVISION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HandlerEffect {
    Arithmetic,
    LocalMemory,
    DirectControl,
    SpecialRead,
    SpecialWrite,
    SavedRequestDiscard,
    Resume,
}

/// Checked static subset evidence only. No public constructor or resume authority.
#[derive(Clone, Debug)]
pub struct HandlerPolicyEvidence {
    identity: AnalysisIdentity,
    handlers: Vec<HandlerPolicy>,
}
#[derive(Clone, Debug)]
pub struct HandlerPolicy {
    core: Option<u8>,
    pc: usize,
    sites: Vec<HandlerPolicySite>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerPolicySite {
    context: ContextId,
    pc: usize,
    effects: Vec<HandlerEffect>,
}
impl HandlerPolicyEvidence {
    pub fn identity(&self) -> AnalysisIdentity {
        self.identity
    }
    pub fn revision(&self) -> u32 {
        POLICY_REVISION
    }
    pub fn handlers(&self) -> &[HandlerPolicy] {
        &self.handlers
    }
}
impl HandlerPolicy {
    pub fn core(&self) -> Option<u8> {
        self.core
    }
    pub fn handler_pc(&self) -> usize {
        self.pc
    }
    pub fn sites(&self) -> &[HandlerPolicySite] {
        &self.sites
    }
}
impl HandlerPolicySite {
    pub fn context(&self) -> ContextId {
        self.context
    }
    pub fn pc(&self) -> usize {
        self.pc
    }
    pub fn effects(&self) -> &[HandlerEffect] {
        &self.effects
    }
}

/// Exhaustive closed-ISA classification. Adding an opcode requires a deliberate
/// handler policy, rather than inheriting permission from an issue class.
fn effect(i: &Instruction) -> Option<HandlerEffect> {
    use HandlerEffect::*;
    use Opcode::*;
    match i.opcode {
        LdLsd | StLsd | LdLsw | StLsw | LdLsbU | StLsb | LdLsh | LdLshU | LdLswU | LdLsb | Vld
        | Vst | Vgather | StLsh => Some(LocalMemory),
        Add | Sub | And | Or | Xor | Shl | Shr | Sra | Mul | Mulhu | Mulhs | Addi | Mov | Movi
        | CmpEq | CmpLt | CmpLtu | Popc | Clz | Ctz | Bswap | Bget | Bset | CmpNe | CmpLe
        | CmpGt | CmpGe | CmpLeu | CmpGtu | CmpGeu | Shli | Shri | Srai | Roti | Rot | Andn
        | Min | Max | Minu | Maxu | Extr | Dep | Sel | Tbit | Pand | Por | Pnot | VarintLen
        | VarintElen | Fadd | Fsub | Fmul | Fma | Vadd | Vsub | Vmul | Vmin | Vmax | Vabs
        | Vcmp | Vsel | Vbcast | Vext | VredAdd | VredMax | Vfma | Vcvt | VdotbF32 | Vdot8I32
        | Vrcp | Vrsq | Vexp2 | Vand | Vor | Vxor | Vshl | Vshr | Vsra | Vperm | Vfindb
        | Vcmpeqb | Crc32c | Hmix | Clmul | Clmulh | Pext | Pdep | VarintD | VarintE | Aesenc
        | Aesenclast | Aesdec | Aesdeclast | Sha256r | Sha256msg | Vmatchlen => Some(Arithmetic),
        Br | NopN | Halt | BrCall | BrRet => Some(DirectControl),
        MovSr => (!matches!(i.ra, 2..=4)).then_some(SpecialRead),
        MovRs => (!matches!(i.rd, 2..=4)).then_some(SpecialWrite),
        TagCancel => Some(SavedRequestDiscard),
        Eret => Some(Resume),
        LdS | LdA | LdC | StS | Scommit | Sabort | LdgAsync | LdgWait | Fence | LdSa | DmaGet
        | DmaGet2d | DmaPut | DmaCopy | DmaGather | DmaScatter | DmaWait | Stg | AmoAdd
        | AmoCas | AmoSwap | Ifetch | MboxSend | MboxRecv | ScCfg | ScLdw | ScLdd | ScStw
        | ScStd | ScFill | ScPin | ScUnpin | ScFlush | ScInv | LcGet | ChkS | ChkA | Bprep
        | LcSet | BrReg | BrCloop | LoopSet | BrCtop | Trap => None,
    }
}

fn active(i: &Instruction, bank: &BankFacts) -> bool {
    bank.registers.predicates[bank.p(i.guard) as usize].truth & 2 != 0
}

pub(super) fn check_bank(b: &Bundle, bank: &BankFacts) -> Result<()> {
    if !bank.handler {
        return Ok(());
    }
    if !bank.supervisor || bank.registers.rrb != 0 {
        return Err(error(
            "handler bank",
            "active trap bank must remain supervisor with RRB zero",
            "restore the suspended bank only through checked eret",
        ));
    }
    for i in &b.instructions {
        if !active(i, bank) {
            continue;
        }
        if effect(i).is_none() {
            return Err(error(
                "handler subset",
                &format!(
                    "{} at syllable {} is forbidden in the drained trap bank",
                    i.opcode.spec().name,
                    i.syllable
                ),
                "use ordinary local/arithmetic/direct control and explicit saved-state repair; move async, cache, speculation, loop and prepared control outside the handler",
            ));
        }
        if i.opcode == Opcode::MovRs && i.rd == 23 && bank.r(i.ra).range.contains(0) {
            return Err(error(
                "handler privilege",
                "PRIV write can drop privilege while the suspended bank remains active",
                "keep the trap bank supervisor; use checked eret to restore user execution",
            ));
        }
    }
    Ok(())
}

pub(super) fn check_issue(b: &Bundle, c: &ContextFacts) -> Result<()> {
    check_bank(b, &c.bank)?;
    if c.bank.handler && c.suspended.is_none() {
        return Err(error(
            "handler origin",
            "trap bank has no checked suspension predecessor",
            "derive handler entry after cancellation and fixed-effect drain",
        ));
    }
    Ok(())
}

pub(super) fn derive(
    checked: &CheckedInvariants<'_>,
    inputs: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<HandlerPolicyEvidence> {
    if checked.identity() != inputs.identity() {
        return Err(error(
            "handler binding",
            "checked facts belong to different exact inputs",
            "recheck this image and deployment before deriving policy evidence",
        ));
    }
    type Sites = BTreeMap<(ContextId, usize), BTreeSet<HandlerEffect>>;
    budget.charge(
        inputs
            .members()
            .iter()
            .map(|(_, i)| i.handlers().len())
            .sum(),
    )?;
    budget.replace_memory(
        0,
        inputs
            .members()
            .iter()
            .map(|(_, i)| i.handlers().len())
            .sum::<usize>()
            .saturating_mul(128),
    )?;
    let mut handlers: BTreeMap<(Option<u8>, usize), Sites> = inputs
        .members()
        .iter()
        .flat_map(|(scope, image)| {
            image
                .handlers()
                .iter()
                .map(move |h| ((*scope, h.pc), BTreeMap::new()))
        })
        .collect();
    for fact in checked.joint() {
        budget.charge(1)?;
        if !fact.contexts.values().any(|c| c.bank.handler) {
            continue;
        }
        let Some(id) = super::kernel::issuing_context(fact, inputs) else {
            continue;
        };
        let selected = inputs.for_core(id.core)?;
        let local = &selected;
        let c = &fact.contexts[&id];
        if !c.bank.handler {
            continue;
        }
        let b = &local.program().bundles()[&c.pc];
        budget.charge(1 + b.instructions.len())?;
        check_issue(b, c).map_err(|e| e.at(id, c.pc, None))?;
        let origin = c.suspended.as_ref().and_then(|u| u.handler_entry);
        let sites = origin
            .and_then(|pc| handlers.get_mut(&(inputs.handler_scope(id.core), pc)))
            .ok_or_else(|| {
                error(
                    "handler origin",
                    "issued trap operation has no declared original handler",
                    "derive a checked dispatch through declared supervisor metadata",
                )
                .at(id, c.pc, None)
            })?;
        if !sites.contains_key(&(id, c.pc)) {
            budget.replace_memory(0, 256)?;
        }
        let effects = sites.entry((id, c.pc)).or_default();
        for i in &b.instructions {
            if active(i, &c.bank)
                && let Some(effect) = effect(i)
                && effects.insert(effect)
            {
                budget.replace_memory(0, 32)?;
            }
        }
    }
    Ok(HandlerPolicyEvidence {
        identity: inputs.identity(),
        handlers: handlers
            .into_iter()
            .map(|((core, pc), sites)| HandlerPolicy {
                core,
                pc,
                sites: sites
                    .into_iter()
                    .map(|((context, pc), effects)| HandlerPolicySite {
                        context,
                        pc,
                        effects: effects.into_iter().collect(),
                    })
                    .collect(),
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::{analysis::infer, checker::check, request::Names, tests::fixture};
    use super::*;
    use crate::v1::{assembly, decode, profile::MachineProfile};

    #[test]
    fn trap_bank_state_and_indirect_tokens_cannot_bypass_admission() {
        let mut bank = BankFacts::reset(true);
        bank.handler = true;
        let indirect = decode(&assembly::assemble("{br.reg 1,0,0}", Default::default()).unwrap())
            .unwrap()
            .remove(0);
        bank.registers.preparations[1] = Some(super::super::model::Preparation {
            targets: BTreeSet::from([0]),
            age: 4,
        });
        assert_eq!(
            check_bank(&indirect, &bank).unwrap_err().obligation,
            "handler subset"
        );
        let ordinary = decode(&assembly::assemble("{add 8,0,0}", Default::default()).unwrap())
            .unwrap()
            .remove(0);
        for (supervisor, rrb) in [(false, 0), (true, 1)] {
            bank.supervisor = supervisor;
            bank.registers.rrb = rrb;
            assert_eq!(
                check_bank(&ordinary, &bank).unwrap_err().obligation,
                "handler bank"
            );
        }
        // The loop-alias restriction applies to the trap bank, not normal code.
        let alias = decode(&assembly::assemble("{mov.rs 2,0,0}", Default::default()).unwrap())
            .unwrap()
            .remove(0);
        bank.handler = false;
        check_bank(&alias, &bank).unwrap();
    }

    #[test]
    fn policy_derivation_requires_matching_checked_inputs_and_shared_budgets() {
        let source = "{movi 1,0,0 [0,0]}\n{mov.rs 16,1,0}\n{trap 0,0,0}\n{halt 0,0,0}\nhandler:\n{eret 0,0,0}";
        let image = fixture::state_model_image(source, 0, true, 5);
        let p = MachineProfile::reference();
        let inputs = AnalysisInputs::new(&image, &p).unwrap();
        let mut budget = Budget::new(&Default::default()).unwrap();
        let mut names = Names::default();
        let cert = infer(&inputs, &mut budget, &mut names).unwrap();
        let checked = check(&cert, &inputs, &mut budget, &mut names).unwrap();
        let evidence = derive(&checked, &inputs, &mut budget).unwrap();
        assert!(
            evidence.handlers()[0]
                .sites()
                .iter()
                .any(|s| s.effects().contains(&HandlerEffect::Resume))
        );
        let other =
            fixture::state_model_image(&source.replace("{eret 0,0,0}", "{halt 0,0,0}"), 0, true, 5);
        assert_eq!(
            derive(
                &checked,
                &AnalysisInputs::new(&other, &p).unwrap(),
                &mut budget
            )
            .unwrap_err()
            .obligation,
            "handler binding"
        );
        for options in [
            super::super::VerificationOptions {
                max_expansions: 1,
                ..Default::default()
            },
            super::super::VerificationOptions {
                max_retained_bytes: 1,
                ..Default::default()
            },
        ] {
            assert!(derive(&checked, &inputs, &mut Budget::new(&options).unwrap()).is_err());
        }
    }
}
