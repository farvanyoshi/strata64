//! Source-to-IR frontends for the freestanding and native V1 profiles.
use crate::Result;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use super::checked;

const NATIVE_TRIPLE: &str = "strata64-unknown-none";
const TARGET_FILE: &str = "strata64-v1.json";
const TARGET_SPEC: &[u8] = include_bytes!("../../runtime/targets/strata64-v1.json");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum V1Frontend {
    #[default]
    Compatibility,
    Freestanding,
    Native,
}

impl V1Frontend {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "compatibility" => Ok(Self::Compatibility),
            "freestanding" => Ok(Self::Freestanding),
            "native" => Ok(Self::Native),
            _ => Err("expected V1 frontend compatibility, freestanding, or native".into()),
        }
    }
}

fn native_build() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("build/native-frontends")
}

fn native_tool(name: &str, variable: &str) -> Result<PathBuf> {
    let path = std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| native_build().join("bin").join(name));
    if !path.is_file() {
        return Err(format!(
            "missing native STRATA {name} at {}; see docs/v1-native-frontends.md",
            path.display()
        ));
    }
    Ok(path)
}

pub(super) fn emit_c(
    input: &Path,
    output: &Path,
    native: bool,
    conservative: bool,
    loops: bool,
) -> Result<()> {
    let mut command = if native {
        let mut command = Command::new(native_tool("clang", "STRATA_V1_NATIVE_CLANG")?);
        command.arg(format!("--target={NATIVE_TRIPLE}"));
        if conservative || loops {
            command.arg("-fno-unroll-loops");
        }
        command
    } else {
        // ELFv2 keeps the extension intent of signed and unsigned i32
        // signatures for the V1 linker on the compatibility path.
        let mut command = Command::new("clang");
        command.args([
            "--target=powerpc64le-unknown-linux-gnu",
            "-mcpu=pwr8",
            "-funsigned-char",
            "-D__STRATA_V1__=1",
        ]);
        command
    };
    if loops {
        command.args(["-fno-unroll-loops", "-fno-slp-vectorize"]);
    }
    checked(
        command
            .args([
                "-S",
                "-emit-llvm",
                if conservative || loops { "-O1" } else { "-O3" },
                "-ffreestanding",
                "-nostdlibinc",
                "-ffp-contract=off",
                "-fno-vectorize",
                "-mllvm",
                "-slp-min-reg-size=256",
                "-mllvm",
                "-slp-max-reg-size=256",
            ])
            .arg(input)
            .arg("-o")
            .arg(output),
        &format!("V1 C frontend {}", input.display()),
    )
}

pub(super) fn emit_rust(
    input: &Path,
    output: &Path,
    name: &str,
    native: bool,
    conservative: bool,
    loops: bool,
) -> Result<()> {
    let mut command = if native {
        let mut command = Command::new(native_tool("rustc", "STRATA_V1_NATIVE_RUSTC")?);
        let sysroot = std::env::var_os("STRATA_V1_NATIVE_RUST_SYSROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| native_build().join("rust-sysroot"));
        let core = sysroot
            .join("lib/rustlib")
            .join(NATIVE_TRIPLE)
            .join("lib/libcore.rmeta");
        if !core.is_file() {
            return Err(format!(
                "missing native STRATA Rust core at {}; see docs/v1-native-frontends.md",
                core.display()
            ));
        }
        command
            .args(["--target", NATIVE_TRIPLE])
            .arg("--sysroot")
            .arg(sysroot);
        if conservative {
            command.args(["-C", "llvm-args=-unroll-threshold=0"]);
        }
        command
    } else {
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
        let mut command = Command::new("rustc");
        command
            .env("RUSTC_BOOTSTRAP", "1")
            .args(["-Zunstable-options", "--target"])
            .arg(target)
            .arg("--sysroot")
            .arg(sysroot);
        command
    };
    if loops {
        command.args([
            "-C",
            "no-vectorize-slp",
            "-C",
            "llvm-args=-unroll-threshold=0",
        ]);
    }
    checked(
        command
            .args([
                "--crate-type",
                "lib",
                "--edition=2024",
                "--crate-name",
                name,
                "--cfg",
                "strata_v1",
                "-C",
                if conservative || loops {
                    "opt-level=1"
                } else {
                    "opt-level=3"
                },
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
            .arg(input)
            .arg("-o")
            .arg(output),
        &format!("V1 Rust frontend {}", input.display()),
    )
}
