//! Nominal analysis identities are not hardware tag generations or wire values.
use super::{VerificationResult as Result, domain::WordRange, model::error};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RequestId(pub u128);
#[derive(Default)]
pub(crate) struct Names {
    next: u128,
}
impl Names {
    pub fn fresh(&mut self) -> Result<RequestId> {
        self.next = self.next.checked_add(1).ok_or_else(|| {
            error(
                "request identity",
                "nominal allocator exhausted",
                "stop analysis without approval",
            )
        })?;
        Ok(RequestId(self.next))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RequestStatus(u8);
impl RequestStatus {
    pub const PENDING: Self = Self(1);
    pub const SUCCESS: Self = Self(2);
    pub const ERROR: Self = Self(4);
    pub fn may_pending(self) -> bool {
        self.0 & 1 != 0
    }
    pub fn may_success(self) -> bool {
        self.0 & 2 != 0
    }
    pub fn may_error(self) -> bool {
        self.0 & 4 != 0
    }
    pub fn join(self, b: Self) -> Self {
        Self(self.0 | b.0)
    }
    pub fn entails(self, b: Self) -> bool {
        self.0 & !b.0 == 0
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Progress {
    pub confirmed: WordRange,
    pub blocks: bool,
    pub irreversible: bool,
}
impl Progress {
    pub fn initial(blocks: bool) -> Self {
        Self {
            confirmed: WordRange::constant(0),
            blocks,
            irreversible: false,
        }
    }
    pub fn join(&mut self, b: &Self) -> Result<()> {
        if self.blocks != b.blocks {
            return Err(error(
                "request progress",
                "progress units differ",
                "keep incompatible request shapes separate",
            ));
        }
        self.confirmed = self.confirmed.join(b.confirmed);
        self.irreversible |= b.irreversible;
        Ok(())
    }
    pub fn entails(&self, b: &Self) -> bool {
        self.blocks == b.blocks
            && (!self.irreversible || b.irreversible)
            && self.confirmed.entails(b.confirmed)
    }
}
