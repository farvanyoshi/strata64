pub mod asm;
pub mod compiler;
pub mod control;
pub mod elf;
pub mod isa;
pub mod linker;
pub mod object;
pub mod sim;
pub mod verify;
pub type Result<T> = std::result::Result<T, String>;
pub mod interpreter;
pub mod profile;
pub mod program;
pub mod schedule;
pub mod toolchain;

pub mod fault;

pub mod v1;

#[cfg(test)]
extern crate self as strata64;
