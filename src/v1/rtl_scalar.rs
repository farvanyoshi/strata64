//! Trusted-host projection for the single-context V1 fetched core.
use super::{
    Descriptor, LaneType, Opcode,
    deployment::{ContextId, Entry, RangeKind},
    profile::MachineProfile,
    verify::VerifiedDeployment,
};
use crate::Result;

pub mod activation;
mod resume;
pub use resume::run_checked_vvp;

pub const PROFILE_NAME: &str = "rtl-v1-scalar-fetch";
pub const VECTOR_PROFILE_NAME: &str = "rtl-v1-vector-fetch";
pub const CRYPTO_PROFILE_NAME: &str = "rtl-v1-crypto-fetch";
pub const X_PROFILE_NAME: &str = "rtl-v1-x-fetch";
pub const TYPED_VECTOR_PROFILE_NAME: &str = "rtl-v1-typed-vector-fetch";
pub const IEEE_PROFILE_NAME: &str = "rtl-v1-ieee-fetch";
pub const FULL_F_PROFILE_NAME: &str = "rtl-v1-full-f-fetch";
pub const BASE_PROFILE_NAME: &str = "rtl-v1-base-fetch";
pub const ROTATING_PROFILE_NAME: &str = "rtl-v1-rotating-fetch";
pub const STORE_BUFFER_PROFILE_NAME: &str = "rtl-v1-store-buffer-fetch";
pub const POISON_PROFILE_NAME: &str = "rtl-v1-poison-fetch";
pub const ACT_PROFILE_NAME: &str = "rtl-v1-act-fetch";
pub const TRAP_RECORD_PROFILE_NAME: &str = "rtl-v1-trap-record-fetch";
pub const HANDLER_PROFILE_NAME: &str = "rtl-v1-handler-fetch";
pub const REPAIR_PROFILE_NAME: &str = "rtl-v1-repair-fetch";
pub const ERET_PROFILE_NAME: &str = "rtl-v1-eret-fetch";
pub const ASYNC_PROFILE_NAME: &str = "rtl-v1-async-fetch";
pub const DMA_GET_PROFILE_NAME: &str = "rtl-v1-dma-get-fetch";
pub const DMA_PUT_PROFILE_NAME: &str = "rtl-v1-dma-put-fetch";
pub const DMA_LIST_PROFILE_NAME: &str = "rtl-v1-dma-list-fetch";
pub const DMA_COPY_PROFILE_NAME: &str = "rtl-v1-dma-copy-fetch";
pub const IFETCH_PROFILE_NAME: &str = "rtl-v1-ifetch-fetch";
pub const CACHE_PROFILE_NAME: &str = "rtl-v1-cache-fetch";
pub const CODE_WORDS: usize = 32768;
pub const LOCAL_BYTES: u64 = 524288;

/// A projection selects a specific elaboration of the fetched core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchProfile {
    Scalar,
    Binary32,
    Crypto,
    CompleteX,
    TypedVectors,
    IeeeFormats,
    CompleteF,
    BaseInteger,
    Rotating,
    StoreBuffer,
    Poison,
    AliasCapture,
    TrapRecord,
    HandlerDispatch,
    RepairWindow,
    CheckedReturn,
    AsyncMemory,
    InboundDma,
    OutboundDma,
    ListDma,
    CopyDma,
    InstructionStaging,
    SoftwareCache,
}

impl FetchProfile {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scalar => PROFILE_NAME,
            Self::Binary32 => VECTOR_PROFILE_NAME,
            Self::Crypto => CRYPTO_PROFILE_NAME,
            Self::CompleteX => X_PROFILE_NAME,
            Self::TypedVectors => TYPED_VECTOR_PROFILE_NAME,
            Self::IeeeFormats => IEEE_PROFILE_NAME,
            Self::CompleteF => FULL_F_PROFILE_NAME,
            Self::BaseInteger => BASE_PROFILE_NAME,
            Self::Rotating => ROTATING_PROFILE_NAME,
            Self::StoreBuffer => STORE_BUFFER_PROFILE_NAME,
            Self::Poison => POISON_PROFILE_NAME,
            Self::AliasCapture => ACT_PROFILE_NAME,
            Self::TrapRecord => TRAP_RECORD_PROFILE_NAME,
            Self::HandlerDispatch => HANDLER_PROFILE_NAME,
            Self::RepairWindow => REPAIR_PROFILE_NAME,
            Self::CheckedReturn => ERET_PROFILE_NAME,
            Self::AsyncMemory => ASYNC_PROFILE_NAME,
            Self::InboundDma => DMA_GET_PROFILE_NAME,
            Self::OutboundDma => DMA_PUT_PROFILE_NAME,
            Self::ListDma => DMA_LIST_PROFILE_NAME,
            Self::CopyDma => DMA_COPY_PROFILE_NAME,
            Self::InstructionStaging => IFETCH_PROFILE_NAME,
            Self::SoftwareCache => CACHE_PROFILE_NAME,
        }
    }
}

/// Validated machine words for one supervisor segment in the fetched profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandlerFetchLayout {
    pub user_words: u32,
    pub entry: u32,
    pub stack_floor: u64,
    pub stack_top: u64,
}

/// Installation-time wait configuration for the single-context fabric port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsyncWaitTiming {
    pub timed: bool,
    pub read_cycles: u64,
    pub dma_cycles: u64,
    pub fence_cycles: u64,
}

/// Reserved local backing range latched by the cache core at start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheFetchLayout {
    pub base: u64,
    pub bytes: u64,
}

/// A complete code image and return-permission map for the validated subset.
/// Code words retain their native V1 encodings and syllable addresses.
pub struct ScalarFetchImage {
    words: Vec<u32>,
    entry: usize,
    return_permissions: Vec<u32>,
    restart_permissions: Vec<u32>,
    image_identity: [u8; 32],
    profile: FetchProfile,
    handler: Option<HandlerFetchLayout>,
    async_timing: Option<AsyncWaitTiming>,
    cache_layout: Option<CacheFetchLayout>,
}

impl ScalarFetchImage {
    pub fn from_verified(approval: &VerifiedDeployment) -> Result<Self> {
        Self::from_verified_for(approval, FetchProfile::Scalar)
    }

    pub fn from_verified_for(approval: &VerifiedDeployment, profile: FetchProfile) -> Result<Self> {
        Self::project(approval, profile, None)
    }

    fn from_staged_suffix(
        approval: &VerifiedDeployment,
        resident_words: usize,
        resident_entry: usize,
    ) -> Result<Self> {
        Self::project(
            approval,
            FetchProfile::InstructionStaging,
            Some((resident_words, resident_entry)),
        )
    }

    fn project(
        approval: &VerifiedDeployment,
        profile: FetchProfile,
        resident: Option<(usize, usize)>,
    ) -> Result<Self> {
        use Opcode::*;
        let name = profile.name();
        let async_memory = profile == FetchProfile::AsyncMemory;
        let cache = profile == FetchProfile::SoftwareCache;
        let ifetch = cache || profile == FetchProfile::InstructionStaging;
        let dma_copy = ifetch || profile == FetchProfile::CopyDma;
        let dma_list = dma_copy || profile == FetchProfile::ListDma;
        let dma_put = dma_list || profile == FetchProfile::OutboundDma;
        let dma_get = dma_put || profile == FetchProfile::InboundDma;
        let eret = profile == FetchProfile::CheckedReturn;
        let repair = eret || profile == FetchProfile::RepairWindow;
        let dispatch = repair || profile == FetchProfile::HandlerDispatch;
        let trap_record = dispatch || profile == FetchProfile::TrapRecord;
        let act = trap_record || profile == FetchProfile::AliasCapture;
        let poison = act || profile == FetchProfile::Poison;
        let store_buffer = poison || profile == FetchProfile::StoreBuffer;
        let rotating = store_buffer || profile == FetchProfile::Rotating;
        let base = rotating || async_memory || dma_get || profile == FetchProfile::BaseInteger;
        let full_f = base || profile == FetchProfile::CompleteF;
        let ieee = full_f || profile == FetchProfile::IeeeFormats;
        let typed = ieee || profile == FetchProfile::TypedVectors;
        let complete_x = typed || profile == FetchProfile::CompleteX;
        let crypto = complete_x || profile == FetchProfile::Crypto;
        let vector = crypto || profile == FetchProfile::Binary32;

        let [entry] = approval.images() else {
            return Err(format!("{name} requires exactly one shared image"));
        };
        let image = entry.image();
        let entry_pc = image.entry();
        if approval.profile().hash() != MachineProfile::reference().hash()
            || image.deployment().mode() > u8::from(async_memory || dma_get)
            || image.deployment().entries()
                != [Entry {
                    context: ContextId { core: 0, thread: 0 },
                    pc: entry_pc,
                }]
        {
            return Err(format!(
                "{name} requires reference timing and one reset context"
            ));
        }
        if resident.is_none() && (entry_pc != 0 || !image.overlays().is_empty()) {
            return Err(format!(
                "{name} requires PC 0 and no overlays for fresh host loading"
            ));
        }
        if (async_memory || dma_get)
            && image
                .deployment()
                .ranges()
                .iter()
                .any(|r| r.kind == RangeKind::Owned)
        {
            return Err(format!(
                "{name} requires DRAM/shared service and no remote-local owned ranges"
            ));
        }
        let cache_layout = if cache {
            let mut ranges = image
                .deployment()
                .ranges()
                .iter()
                .filter(|r| r.kind == RangeKind::Cache && r.bytes != 0);
            let layout = ranges
                .next()
                .map_or_else(CacheFetchLayout::default, |range| CacheFetchLayout {
                    base: range.base,
                    bytes: range.bytes,
                });
            if ranges.next().is_some() {
                return Err(format!("{name} can latch only one cache backing range"));
            }
            Some(layout)
        } else {
            None
        };
        let async_timing = (async_memory || dma_get).then(|| {
            let [read_cycles, dma_cycles, _, fence_cycles] = image.deployment().waits();
            AsyncWaitTiming {
                timed: image.deployment().mode() == 1,
                read_cycles,
                dma_cycles,
                fence_cycles,
            }
        });
        let (regions, user_words) = if let Some((resident_words, resident_entry)) = resident {
            if entry.core().is_some() || !image.handlers().is_empty() {
                return Err(format!(
                    "{name} activation requires shared code without a handler"
                ));
            }
            let mut regions = image.regions().iter().collect::<Vec<_>>();
            regions.sort_by_key(|region| region.base);
            let mut end = 0;
            for region in &regions {
                if !region.executable || region.supervisor || region.base != end {
                    return Err(format!(
                        "{name} activation requires contiguous unrestricted code"
                    ));
                }
                end += (region.bytes.len() / 4) as u64;
            }
            let [overlay] = image.overlays() else {
                return Err(format!("{name} activation requires one verified overlay"));
            };
            let suffix = regions.last().ok_or("missing activation code")?;
            if resident_words == 0
                || suffix.base != resident_words as u64
                || end <= resident_words as u64
                || end > CODE_WORDS as u64
                || suffix.id != overlay.region_id
                || (entry_pc != resident_entry
                    && (entry_pc < resident_words || !overlay.entry_targets.contains(&entry_pc)))
            {
                return Err(format!(
                    "{name} requires one appended region with a declared reset entry"
                ));
            }
            (regions, end as u32)
        } else {
            let (user, supervisor) = match image.regions() {
                [code] if image.handlers().is_empty() => (code, None),
                [code, handler] if dispatch && image.handlers().len() == 1 => (code, Some(handler)),
                _ => {
                    return Err(format!(
                        "{name} requires user code and at most one declared supervisor code region"
                    ));
                }
            };
            if !user.executable
                || user.supervisor
                || user.base != 0
                || user.bytes.len() / 4 > CODE_WORDS
            {
                return Err(format!("{name} user code region does not fit"));
            }
            (
                [Some(user), supervisor]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>(),
                (user.bytes.len() / 4) as u32,
            )
        };
        let handler = if !image.handlers().is_empty() {
            let declared = &image.handlers()[0];
            let code = regions[1];
            if !code.executable
                || !code.supervisor
                || code.base < u64::from(user_words)
                || code
                    .base
                    .checked_add((code.bytes.len() / 4) as u64)
                    .is_none_or(|end| end > CODE_WORDS as u64)
                || code.base != declared.pc as u64
            {
                return Err(format!(
                    "{name} needs a supervisor region beginning at its handler entry"
                ));
            }
            let stack = image
                .deployment()
                .ranges()
                .iter()
                .find(|r| {
                    r.kind == RangeKind::Trap && r.context == (ContextId { core: 0, thread: 0 })
                })
                .ok_or_else(|| format!("{name} needs the verified trap-stack range"))?;
            Some(HandlerFetchLayout {
                user_words,
                entry: code.base as u32,
                stack_floor: stack.base,
                stack_top: stack.base + stack.bytes,
            })
        } else {
            None
        };
        for bundle in image.structure().bundles().values() {
            let mut slots = [0; 5];
            let mut dma_commands = 0;
            for inst in &bundle.instructions {
                slots[inst.opcode.spec().class as usize] += 1;
                let supported = match inst.opcode {
                    LdLsd | LdLsw | LdLswU | LdLsbU | StLsd | StLsw | StLsb => {
                        base || inst.extensions.is_empty() && inst.rb == 0
                    }
                    LdLsh | LdLshU | LdLsb | StLsh => base,
                    Vgather => base && !dma_get,
                    LoopSet | BrCtop => rotating,
                    StS | Scommit | Sabort => store_buffer,
                    LdS | ChkS => poison,
                    LdA | LdSa | LdC | ChkA => act,
                    Trap => trap_record,
                    LdgAsync | LdgWait | Fence | Stg | AmoAdd | AmoSwap => {
                        async_memory && inst.extensions.is_empty()
                    }
                    AmoCas => async_memory && inst.extensions.len() == 1,
                    DmaGet | DmaGet2d | DmaPut | DmaGather | DmaScatter | DmaCopy | Ifetch => {
                        dma_commands += 1;
                        dma_get
                            && dma_commands == 1
                            && (inst.opcode != Ifetch || ifetch)
                            && (inst.opcode != DmaPut || dma_put)
                            && (inst.opcode != DmaCopy || dma_copy)
                            && (!matches!(inst.opcode, DmaGather | DmaScatter) || dma_list)
                            && matches!(inst.descriptor, Descriptor::Dma { tag: 0..=1, .. })
                    }
                    ScCfg | ScLdw | ScLdd | ScStw | ScStd | ScPin | ScUnpin | ScInv => cache,
                    ScFill | ScFlush => {
                        dma_commands += 1;
                        cache
                            && dma_commands == 1
                            && matches!(inst.descriptor, Descriptor::Dma { tag: 0..=1, .. })
                    }
                    DmaWait => dma_get && inst.rd <= 1,
                    Eret => eret && inst.syllable >= handler.map_or(u32::MAX, |h| h.entry) as usize,
                    MovSr => {
                        (rotating && matches!(inst.ra, 0..=15 | 23 | 30))
                            || (dispatch && matches!(inst.ra, 16..=22))
                            || (repair && matches!(inst.ra, 32..=34))
                    }
                    MovRs => {
                        (rotating && matches!(inst.rd, 2..=4 | 8..=15))
                            || (dispatch && inst.rd == 16)
                            || (repair && matches!(inst.rd, 17 | 22 | 32..=34))
                    }
                    CmpEq | CmpLt | CmpLtu => {
                        (2..=14).contains(&inst.rd)
                            && inst.rd.is_multiple_of(2)
                            && (base || inst.extensions.is_empty())
                    }
                    CmpNe | CmpLe | CmpGt | CmpGe | CmpLeu | CmpGtu | CmpGeu | Shli | Shri
                    | Srai | Roti | Rot | Andn | Min | Max | Minu | Maxu | Extr | Dep | Sel
                    | Tbit | Pand | Por | Pnot => base,
                    Add | Sub | And | Or | Xor | Shl | Shr | Sra | Addi | Mov | Movi | Mul
                    | Mulhu | Mulhs | Popc | Clz | Ctz | Bswap | Bget | Bset | LcGet | LcSet
                    | Br | NopN | Halt | BrCall | BrRet | Bprep | BrReg | BrCloop => true,
                    Vld | Vst => vector,
                    Fadd | Fsub | Fmul | Fma => {
                        vector
                            && matches!(
                                inst.descriptor,
                                Descriptor::Typed { ty, .. }
                                    if ty == LaneType::F32 || ieee && ty.floating()
                            )
                    }
                    Vadd | Vsub | Vmul | Vfma | Vext | Vbcast => {
                        vector
                            && matches!(inst.descriptor, Descriptor::Typed { ty, .. }
                            if ty == LaneType::F32 || ieee || typed && !ty.floating())
                    }
                    Vmin | Vmax | Vabs | Vcmp | Vsel | VredAdd | VredMax => {
                        typed
                            && matches!(inst.descriptor, Descriptor::Typed { ty, .. }
                            if ty == LaneType::F32 || ieee || !ty.floating())
                    }
                    Vand | Vor | Vxor | Vshl | Vshr | Vsra | Vdot8I32 | Vperm | Vfindb
                    | Vcmpeqb => typed,
                    VdotbF32 => ieee,
                    Vrcp | Vrsq | Vexp2 => full_f,
                    Vcvt => {
                        typed
                            && matches!(inst.descriptor, Descriptor::Convert { source, destination }
                        if ieee || !source.floating() && !destination.floating())
                    }
                    Crc32c | Aesenc | Aesenclast | Aesdec | Aesdeclast => crypto,
                    Hmix | Clmul | Clmulh | Pext | Pdep | VarintD | VarintE | VarintLen
                    | VarintElen | Sha256r | Sha256msg | Vmatchlen => complete_x,
                    _ => false,
                };
                if !supported || eret && !resume::supported(inst) {
                    return Err(format!(
                        "{name} cannot issue {} at syllable {}",
                        inst.opcode.spec().name,
                        inst.syllable
                    ));
                }
            }
            if slots
                .iter()
                .zip([
                    2,
                    2,
                    u8::from(vector) + u8::from(typed),
                    u8::from(crypto),
                    1,
                ])
                .any(|(&actual, cap)| actual > cap)
            {
                return Err(format!("{name} slot capacity at PC {}", bundle.pc));
            }
        }

        let mut words = Vec::with_capacity(
            regions
                .last()
                .map_or(0, |region| region.base as usize + region.bytes.len() / 4),
        );
        for code in regions {
            words.resize(code.base as usize, 0);
            words.extend(
                code.bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
                    .map(u32::from_le_bytes),
            );
        }
        let mut restart_permissions = if repair {
            vec![0; CODE_WORDS / 32]
        } else {
            vec![]
        };
        if repair {
            for &pc in image.structure().bundles().keys() {
                restart_permissions[pc / 32] |= 1 << (pc % 32);
            }
        }
        Ok(Self {
            words,
            entry: entry_pc,
            return_permissions: image.structure().control().return_bitmap(CODE_WORDS)?,
            restart_permissions,
            image_identity: image.digest(),
            profile,
            handler,
            async_timing,
            cache_layout,
        })
    }

    pub fn profile(&self) -> FetchProfile {
        self.profile
    }

    pub fn handler(&self) -> Option<HandlerFetchLayout> {
        self.handler
    }

    pub fn async_timing(&self) -> Option<AsyncWaitTiming> {
        self.async_timing
    }

    pub fn cache_layout(&self) -> Option<CacheFetchLayout> {
        self.cache_layout
    }

    pub fn words(&self) -> &[u32] {
        &self.words
    }
    pub fn entry(&self) -> usize {
        self.entry
    }
    pub fn return_permissions(&self) -> &[u32] {
        &self.return_permissions
    }
    pub fn restart_permissions(&self) -> &[u32] {
        &self.restart_permissions
    }

    pub fn image_identity(&self) -> [u8; 32] {
        self.image_identity
    }
}
