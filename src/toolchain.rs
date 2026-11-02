//! Frontend/driver support. Intermediate files are private to an invocation.
use crate::{Result, asm, elf, linker, profile::Profile};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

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
            "c" => checked(
                Command::new("clang")
                    .args([
                        "--target=riscv64-unknown-none-elf",
                        "-S",
                        "-emit-llvm",
                        "-O1",
                        "-ffreestanding",
                        "-fno-vectorize",
                        "-fno-slp-vectorize",
                    ])
                    .arg(&input)
                    .arg("-o")
                    .arg(&out),
                &format!("C frontend {}", path.display()),
            )?,
            "rs" => checked(
                Command::new("rustc")
                    .args(["--crate-type", "lib", "--edition=2024", "--crate-name"])
                    .arg(format!("strata_unit_{n}"))
                    .args([
                        "-C",
                        "opt-level=1",
                        "-C",
                        "overflow-checks=off",
                        "-C",
                        "panic=abort",
                        "--emit=llvm-ir",
                    ])
                    .arg(&input)
                    .arg("-o")
                    .arg(&out),
                &format!("Rust frontend {}", path.display()),
            )?,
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
    let mut command = Command::new(backend());
    command
        .arg(&linked_ir)
        .arg(entry)
        .arg(&emitted)
        .arg(profile.local_bytes().to_string());
    if !inline {
        command.arg(if native { "--native-calls" } else { "--calls" });
    }
    command.args(["--regalloc", allocation.as_str()]);
    checked(&mut command, "STRATA LLVM code generation")?;
    let assembly = format!(
        ".global _start\n_start:\n{}",
        fs::read_to_string(emitted).map_err(|e| e.to_string())?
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
