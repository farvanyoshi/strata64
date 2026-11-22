//! Source-to-IR frontends for the freestanding V1 profile.
use crate::Result;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use super::checked;

const TARGET_FILE: &str = "strata64-v1.json";
const TARGET_SPEC: &[u8] = include_bytes!("../../runtime/targets/strata64-v1.json");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum V1Frontend {
    #[default]
    Compatibility,
    Freestanding,
}

impl V1Frontend {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "compatibility" => Ok(Self::Compatibility),
            "freestanding" => Ok(Self::Freestanding),
            _ => Err("expected V1 frontend compatibility or freestanding".into()),
        }
    }
}

pub(super) fn emit_c(input: &Path, output: &Path) -> Result<()> {
    // ELFv2 preserves the extension intent of signed and unsigned i32
    // signatures before the backend applies the checked V1 calling convention.
    checked(
        Command::new("clang")
            .args([
                "--target=powerpc64le-unknown-linux-gnu",
                "-mcpu=pwr8",
                "-S",
                "-emit-llvm",
                "-O3",
                "-ffreestanding",
                "-nostdlibinc",
                "-funsigned-char",
                "-ffp-contract=off",
                "-fno-vectorize",
                "-D__STRATA_V1__=1",
                "-mllvm",
                "-slp-min-reg-size=256",
                "-mllvm",
                "-slp-max-reg-size=256",
            ])
            .arg(input)
            .arg("-o")
            .arg(output),
        &format!("V1 freestanding C frontend {}", input.display()),
    )
}

pub(super) fn emit_rust(input: &Path, output: &Path, name: &str) -> Result<()> {
    let sysroot = std::env::var_os("STRATA_V1_RUST_SYSROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("build/v1-rust-sysroot"));
    let target = sysroot.join(TARGET_FILE);
    if fs::read(&target).ok().as_deref() != Some(TARGET_SPEC) {
        return Err(format!(
            "missing or mismatched V1 Rust sysroot at {}; run make v1-rust-sysroot",
            sysroot.display()
        ));
    }
    checked(
        Command::new("rustc")
            .env("RUSTC_BOOTSTRAP", "1")
            .args([
                "-Zunstable-options",
                "--crate-type",
                "lib",
                "--edition=2024",
                "--crate-name",
                name,
                "--cfg",
                "strata_v1",
                "-C",
                "opt-level=3",
                "-C",
                "overflow-checks=off",
                "-C",
                "panic=abort",
                "-C",
                "no-vectorize-loops",
                "-C",
                "llvm-args=-slp-min-reg-size=256",
                "-C",
                "llvm-args=-slp-max-reg-size=256",
                "--emit=llvm-ir",
            ])
            .arg("--target")
            .arg(target)
            .arg("--sysroot")
            .arg(sysroot)
            .arg(input)
            .arg("-o")
            .arg(output),
        &format!("V1 freestanding Rust frontend {}", input.display()),
    )
}
