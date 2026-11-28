//! Full architecture namespace. Legacy scalar APIs retain their existing semantics.
//! Only structural decoding/verification and data formats may be shared by V1 engines.
pub mod catalog;
pub mod cycle;
pub mod decode;
pub mod effects;
pub mod execution;
mod fabric_pages;
pub mod functional;

pub use catalog::{Feature, Format, Kind, Opcode};
pub use decode::{Bundle, Descriptor, Instruction, LaneType, MemoryAddress, decode};
pub use effects::{Access, Bank, Destination, Register};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Latency {
    Fixed(u8),
    Wait,
    FloatOrInteger(u8),
}
#[derive(Clone, Copy, Debug)]
pub struct OpSpec {
    pub opcode: Opcode,
    pub name: &'static str,
    pub class: u8,
    pub code: u8,
    pub format: Format,
    pub kind: Kind,
    pub feature: Feature,
    pub latency: Latency,
    pub width: u8,
    pub extensions: u8,
    pub reserved: u32,
    pub unguarded: bool,
    pub types: u16,
    pub modes: [u16; 10],
}
impl Opcode {
    pub fn spec(self) -> &'static OpSpec {
        &catalog::OPS[self as usize]
    }
    pub fn named(name: &str) -> Option<Self> {
        catalog::OPS
            .iter()
            .find(|o| o.name == name)
            .map(|o| o.opcode)
    }
}
pub mod assembly;
pub mod deployment;
pub mod deployment_image;
pub mod diagnostic;
pub mod image;
pub mod image_writer;
pub mod install;
pub mod metadata;
pub mod object;
pub mod profile;
pub mod profiling;
pub mod rtl_scalar;
pub mod structure;
pub mod timing;
pub mod verify;
