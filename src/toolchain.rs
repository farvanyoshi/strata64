//! Frontend/driver support. Intermediate files are private to an invocation.
use crate::{Result, asm, elf, linker, profile::Profile};
mod v1;
mod v1_frontend;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
pub use v1::{
    V1Backend, V1CompileOptions, V1LoopOpt, compile_v1, compile_v1_native, compile_v1_with_backend,
    compile_v1_with_control, compile_v1_with_options,
};

pub use v1_frontend::V1Frontend;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Allocation {
    SpillAll,
    #[default]
    BlockLocal,
    Global,
}
impl Allocation {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "spill-all" => Ok(Self::SpillAll),
            "block-local" => Ok(Self::BlockLocal),
            "global" => Ok(Self::Global),
            _ => Err(format!("unknown register-allocation strategy {value}")),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SpillAll => "spill-all",
            Self::BlockLocal => "block-local",
            Self::Global => "global",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlFlow {
    Baseline,
    Prepared,
    Counted,
    #[default]
    All,
}
impl ControlFlow {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "baseline" => Ok(Self::Baseline),
            "prepared" => Ok(Self::Prepared),
            "counted" => Ok(Self::Counted),
            "all" => Ok(Self::All),
            _ => Err(format!("unknown control-flow strategy {value}")),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Prepared => "prepared",
            Self::Counted => "counted",
            Self::All => "all",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopExits {
    Staged,
    #[default]
    Split,
}
impl LoopExits {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "staged" => Ok(Self::Staged),
            "split" => Ok(Self::Split),
            _ => Err(format!("unknown loop-exit strategy {value}")),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Staged => "staged",
            Self::Split => "split",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallAbi {
    Inline,
    Dispatch,
    Native,
}
#[derive(Clone, Copy, Debug)]
pub struct TypedOptions {
    pub profile: Profile,
    pub allocation: Allocation,
    pub control: ControlFlow,
    pub loop_exits: LoopExits,
    pub abi: CallAbi,
}
/// Re-emit from the original IR after any optimized lowering/encoding/verification
/// failure. Verification always decodes final bytes; no schedule annotation can
/// waive it. A failing baseline remains an error.
pub fn emit_typed(
    input: &Path,
    entry: &str,
    output: &Path,
    options: TypedOptions,
) -> Result<String> {
    let attempt = |control: ControlFlow| -> Result<String> {
        let mut command = Command::new(backend());
        command
            .arg(input)
            .arg(entry)
            .arg(output)
            .arg(options.profile.local_bytes().to_string());
        match options.abi {
            CallAbi::Inline => {}
            CallAbi::Dispatch => {
                command.arg("--calls");
            }
            CallAbi::Native => {
                command.arg("--native-calls");
            }
        }
        command.args([
            "--regalloc",
            options.allocation.as_str(),
            "--control-flow",
            control.as_str(),
            "--loop-exits",
            options.loop_exits.as_str(),
        ]);
        command
            .arg("--verify-profile")
            .arg(options.profile.name())
            .arg("--verify-tool")
            .arg(verify_tool());
        checked(&mut command, "STRATA LLVM code generation")?;
        let assembly = fs::read_to_string(output).map_err(|e| e.to_string())?;
        options.profile.verify(&asm::assemble(&assembly)?)?;
        if let Some(note) = assembly
            .lines()
            .find(|line| line.starts_with("// control-flow fallback"))
        {
            eprintln!("{}", note.trim_start_matches("// "));
        }
        Ok(assembly)
    };
    match attempt(options.control) {
        Ok(assembly) => Ok(assembly),
        Err(reason) if options.control != ControlFlow::Baseline => {
            let reason = reason.lines().collect::<Vec<_>>().join(" ");
            let fallback = attempt(ControlFlow::Baseline)?;
            eprintln!("control-flow fallback to baseline: {reason}");
            Ok(format!(
                "// control-flow fallback from {} to baseline: {reason}\n{fallback}",
                options.control.as_str()
            ))
        }
        Err(reason) => Err(reason),
    }
}
fn resolved(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        return path.canonicalize().map_err(|e| e.to_string());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join(path.file_name().ok_or("output requires a file name")?))
}
pub fn check_outputs(inputs: &[&Path], outputs: &[&Path]) -> Result<()> {
    let inputs = inputs
        .iter()
        .map(|p| resolved(p))
        .collect::<Result<BTreeSet<_>>>()?;
    let mut seen = BTreeSet::new();
    for path in outputs {
        let path = resolved(path)?;
        if inputs.contains(&path) || !seen.insert(path) {
            return Err("output would overwrite an input or another output".into());
        }
    }
    Ok(())
}

struct TemporaryDirectory(PathBuf);
impl TemporaryDirectory {
    fn new(parent: &Path) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..100 {
            let path = parent.join(format!(
                ".strata-tmp-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("cannot create compiler temporary directory: {e}")),
            }
        }
        Err("could not allocate a unique compiler temporary directory".into())
    }
}
impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn checked(command: &mut Command, description: &str) -> Result<()> {
    let result = command
        .output()
        .map_err(|e| format!("{description}: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "{description}: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    if !result.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&result.stderr));
    }
    Ok(())
}
fn emit_c_ir(input: &Path, output: &Path, signed_char: bool, target: &str) -> Result<()> {
    let mut clang = Command::new("clang");
    clang.args([
        &format!("--target={target}"),
        "-S",
        "-emit-llvm",
        "-O1",
        "-ffreestanding",
        "-fno-vectorize",
        "-fno-slp-vectorize",
    ]);
    if signed_char {
        clang.arg("-fsigned-char");
    }
    clang.arg(input).arg("-o").arg(output);
    checked(&mut clang, &format!("C frontend {}", input.display()))
}

fn emit_rust_ir(input: &Path, output: &Path, name: &str, preserve_loops: bool) -> Result<()> {
    let mut rustc = Command::new("rustc");
    rustc
        .args([
            "--crate-type",
            "lib",
            "--edition=2024",
            "--crate-name",
            name,
        ])
        .args([
            "-C",
            "opt-level=1",
            "-C",
            "overflow-checks=off",
            "-C",
            "panic=abort",
            "--emit=llvm-ir",
        ]);
    if preserve_loops {
        // Expose unit-stride loops to V1 scheduling rather than unrolling them
        // for the host CPU before LLVM IR reaches the STRATA backend.
        rustc.args([
            "-C",
            "llvm-args=-unroll-threshold=0",
            "-C",
            "llvm-args=-unroll-runtime=false",
        ]);
    }
    rustc.arg(input).arg("-o").arg(output);
    checked(&mut rustc, &format!("Rust frontend {}", input.display()))
}

fn verify_tool() -> PathBuf {
    std::env::var_os("STRATA_VERIFY_TOOL")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .filter(|path| path.file_stem().is_some_and(|name| name == "strata"))
                .unwrap_or_else(|| {
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/strata")
                })
        })
}
pub fn backend() -> PathBuf {
    std::env::var_os("STRATA_LLC")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("build/strata-llc"))
}
pub fn compile_units(
    inputs: &[PathBuf],
    entry: &str,
    output: &Path,
    profile: Profile,
    inline: bool,
    native: bool,
    allocation: Allocation,
) -> Result<usize> {
    if native && inline {
        return Err("native calls and inlining cannot be combined".into());
    }
    compile_units_with_options(
        inputs,
        entry,
        output,
        TypedOptions {
            profile,
            allocation,
            control: ControlFlow::default(),
            loop_exits: LoopExits::default(),
            abi: if native {
                CallAbi::Native
            } else if inline {
                CallAbi::Inline
            } else {
                CallAbi::Dispatch
            },
        },
    )
}
pub fn compile_units_with_options(
    inputs: &[PathBuf],
    entry: &str,
    output: &Path,
    options: TypedOptions,
) -> Result<usize> {
    let profile = options.profile;
    if inputs.is_empty() {
        return Err("compile-units requires at least one translation unit".into());
    }
    if profile.local_bytes() == 0 {
        return Err("LLVM backend requires a local-memory profile".into());
    }
    let assembly_path = output.with_extension("s");
    let object_path = output.with_extension("o");
    let map_path = output.with_extension("map");
    check_outputs(
        &inputs.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
        &[output, &assembly_path, &object_path, &map_path],
    )?;
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = TemporaryDirectory::new(parent)?;
    let mut modules = vec![];
    for (n, path) in inputs.iter().enumerate() {
        let input = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let out = temp.0.join(format!("unit-{n}.ll"));
        match path.extension().and_then(|x| x.to_str()).unwrap_or("") {
            "ll" => {
                fs::copy(&input, &out).map_err(|e| e.to_string())?;
            }
            "c" => emit_c_ir(&input, &out, false, "riscv64-unknown-none-elf")?,
            "rs" => emit_rust_ir(&input, &out, &format!("strata_unit_{n}"), false)?,
            _ => return Err(format!("{}: input must be .c, .rs or .ll", path.display())),
        }
        modules.push(out);
    }
    let linked_ir = temp.0.join("linked.ll");
    checked(
        Command::new(backend())
            .arg("--link")
            .arg(&linked_ir)
            .args(&modules),
        "LLVM translation-unit linkage (run make backend if unavailable)",
    )?;
    let emitted = temp.0.join("program.s");
    let assembly = format!(
        ".global _start\n_start:\n{}",
        emit_typed(&linked_ir, entry, &emitted, options)?
    );
    let object = asm::assemble_object(&assembly, profile)?;
    let object_bytes = object.pack()?;
    let linked = linker::link(&[object], None)?;
    let bytes = elf::pack_for(&linked.words, profile);
    // Exercise the same strict executable loader used by run before publishing
    // any outputs. The map/object are artifacts, never authority to bypass it.
    elf::inspect(&bytes)?;
    fs::write(assembly_path, assembly).map_err(|e| e.to_string())?;
    fs::write(object_path, object_bytes).map_err(|e| e.to_string())?;
    fs::write(
        map_path,
        linked.map(&[inputs
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(" + ")]),
    )
    .map_err(|e| e.to_string())?;
    fs::write(output, bytes).map_err(|e| e.to_string())?;
    Ok(linked.words.len())
}
