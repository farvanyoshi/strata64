//! Scalar lowering and explicit V1 builtins for the reference deployment.
use super::{
    Allocation, ControlFlow, TemporaryDirectory, V1Frontend, backend, check_outputs, checked,
    emit_c_ir, emit_rust_ir, v1_frontend, verify_tool,
};
use crate::{
    Result, asm,
    v1::{
        assembly,
        deployment::{Deployment, ProofInputs},
        image::InspectedImage,
        image_writer::{ImageSegment, ImageSpec, SegmentContents},
        metadata::parse_json,
        profile::MachineProfile,
        verify::{inputs::AnalysisInputs, verify_v1},
    },
};
use std::{
    fmt::Write,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

/// Translate the backend's private mixed assembly. Keep symbolic targets until
/// the V1 assembler knows the final lengths, including typed instruction words.
fn v1_words(source: &str, profile: &MachineProfile) -> Result<Vec<u32>> {
    let mut fields = String::new();
    for (line, text) in source.lines().enumerate() {
        let text = text.split("//").next().unwrap().trim();
        if text.is_empty() {
            continue;
        }
        if text.ends_with(':') {
            writeln!(fields, "{text}").unwrap();
            continue;
        }
        let body = text
            .strip_prefix('{')
            .and_then(|text| text.strip_suffix('}'))
            .ok_or_else(|| format!("backend line {}: expected braced bundle", line + 1))?;
        fields.push('{');
        for (index, op) in body.split(';').map(str::trim).enumerate() {
            if index != 0 {
                fields.push_str("; ");
            }
            if let Some(field) = op.strip_prefix("@v1 ") {
                fields.push_str(field);
                continue;
            }
            let (inst, target) =
                asm::parse(op).map_err(|err| format!("backend line {}: {err}", line + 1))?;
            if inst.qp != 0 {
                write!(fields, "(p{}) ", inst.qp).unwrap();
            }
            let (rd, ra, rb) = (inst.rd, inst.ra, inst.rb);
            let name = inst.op.name;
            match name {
                "br" | "br.call" | "br.cloop" => {
                    write!(fields, "{name} @{}", target.ok_or("missing branch target")?).unwrap();
                }
                "bprep" => {
                    write!(
                        fields,
                        "bprep {rd},@{}",
                        target.ok_or("missing preparation target")?
                    )
                    .unwrap();
                }
                "movi" | "addi" | "nop.n" => {
                    let value = inst.imm;
                    write!(fields, "{name} {rd},{ra},{}", value & 63).unwrap();
                    if !(-32..32).contains(&value) {
                        let low = (value >> 6) & 0x0fff_ffff;
                        if (-(1i64 << 33)..(1i64 << 33)).contains(&value) {
                            write!(fields, " [{low}]").unwrap();
                        } else {
                            let high = (value >> 34) & 0x0fff_ffff;
                            write!(fields, " [{low},{high}]").unwrap();
                        }
                    }
                }
                // The scalar backend uses a zero-extending word load.
                "ld.lsw" => write!(fields, "ld.lsw.u {rd},{ra},0").unwrap(),
                "ld.lsd" | "ld.lsb.u" | "st.lsd" | "st.lsw" | "st.lsb" | "add" | "sub" | "mul"
                | "and" | "or" | "xor" | "shl" | "shr" | "sra" | "mov" | "clz" | "ctz" | "popc"
                | "cmp.eq" | "cmp.lt" | "cmp.ltu" | "bget" | "bset" | "br.ret" | "br.reg"
                | "lc.get" | "lc.set" | "halt" => write!(fields, "{name} {rd},{ra},{rb}").unwrap(),
                _ => {
                    return Err(format!(
                        "unsupported V1 lowering for {name} on line {}",
                        line + 1
                    ));
                }
            }
        }
        fields.push_str("}\n");
    }
    assembly::assemble(&fields, profile.bundle_limits())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum V1Backend {
    Assembly,
    Mc,
    #[default]
    Machine,
}

impl V1Backend {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "assembly" => Ok(Self::Assembly),
            "mc" => Ok(Self::Mc),
            "machine" => Ok(Self::Machine),
            _ => Err("expected V1 backend assembly, mc or machine".into()),
        }
    }
}

/// Compile one freestanding C, Rust no_std or LLVM IR unit into an independently verified
/// STRATA04 reference image. Only a successful verification replaces output.
pub fn compile_v1(
    input: &Path,
    entry: &str,
    output: &Path,
    allocation: Allocation,
) -> Result<usize> {
    compile_v1_with_control(
        &[input],
        entry,
        output,
        allocation,
        false,
        ControlFlow::Baseline,
    )
}

pub fn compile_v1_native(
    inputs: &[&Path],
    entry: &str,
    output: &Path,
    allocation: Allocation,
) -> Result<usize> {
    compile_v1_with_control(
        inputs,
        entry,
        output,
        allocation,
        true,
        ControlFlow::Baseline,
    )
}

pub fn compile_v1_with_control(
    inputs: &[&Path],
    entry: &str,
    output: &Path,
    allocation: Allocation,
    native: bool,
    control: ControlFlow,
) -> Result<usize> {
    compile_v1_with_backend(
        inputs,
        entry,
        output,
        allocation,
        native,
        control,
        V1Backend::default(),
    )
}

pub fn compile_v1_with_backend(
    inputs: &[&Path],
    entry: &str,
    output: &Path,
    allocation: Allocation,
    native: bool,
    control: ControlFlow,
    emission: V1Backend,
) -> Result<usize> {
    compile_v1_with_options(
        inputs,
        entry,
        output,
        V1CompileOptions {
            allocation,
            native,
            control,
            emission,
            frontend: V1Frontend::Compatibility,
            loop_opt: V1LoopOpt::Off,
        },
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct V1CompileOptions {
    pub allocation: Allocation,
    pub native: bool,
    pub control: ControlFlow,
    pub emission: V1Backend,
    pub frontend: V1Frontend,
    pub loop_opt: V1LoopOpt,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum V1LoopOpt {
    #[default]
    Off,
    Vector,
    Dma,
    All,
}

impl V1LoopOpt {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "off" => Ok(Self::Off),
            "vector" => Ok(Self::Vector),
            "dma" => Ok(Self::Dma),
            "all" => Ok(Self::All),
            _ => Err("expected V1 loop optimization off, vector, dma, or all".into()),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Vector => "vector",
            Self::Dma => "dma",
            Self::All => "all",
        }
    }
}

fn emit_module(
    inputs: &[&Path],
    directory: &Path,
    options: V1CompileOptions,
    conservative: bool,
) -> Result<PathBuf> {
    let V1CompileOptions {
        native,
        control,
        frontend,
        ..
    } = options;
    let native_frontend = frontend == V1Frontend::Native;
    let mut modules = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        let input = input.canonicalize().map_err(|err| err.to_string())?;
        let ir = directory.join(format!("unit-{index}.ll"));
        let module = match (input.extension().and_then(|ext| ext.to_str()), frontend) {
            (Some("c"), V1Frontend::Freestanding | V1Frontend::Native) => {
                v1_frontend::emit_c(
                    &input,
                    &ir,
                    native_frontend,
                    conservative,
                    options.loop_opt != V1LoopOpt::Off,
                )?;
                ir
            }
            (Some("rs"), V1Frontend::Freestanding | V1Frontend::Native) => {
                v1_frontend::emit_rust(
                    &input,
                    &ir,
                    &format!("strata_v1_{index}"),
                    native_frontend,
                    conservative,
                    options.loop_opt != V1LoopOpt::Off,
                )?;
                ir
            }
            (Some("c"), V1Frontend::Compatibility) => {
                if native {
                    // This LP64 frontend keeps explicit extension intent for
                    // signed and unsigned 32-bit C scalar arguments/results.
                    emit_c_ir(&input, &ir, true, "powerpc64le-unknown-linux-gnu")?;
                } else {
                    emit_c_ir(&input, &ir, true, "riscv64-unknown-none-elf")?;
                }
                ir
            }
            (Some("rs"), V1Frontend::Compatibility) => {
                emit_rust_ir(
                    &input,
                    &ir,
                    &format!("strata_v1_{index}"),
                    matches!(control, ControlFlow::Counted | ControlFlow::All),
                )?;
                ir
            }
            (Some("ll"), _) => input,
            _ => return Err("V1 input must be freestanding .c, no_std .rs or .ll".into()),
        };
        modules.push(module);
    }
    if modules.len() == 1 {
        return Ok(modules.remove(0));
    }
    let linked = directory.join("linked.ll");
    checked(
        Command::new(backend())
            .arg(if native_frontend {
                "--link-v1-native-target"
            } else {
                "--link-v1-native"
            })
            .arg(&linked)
            .args(&modules),
        "V1 translation-unit linkage",
    )?;
    Ok(linked)
}

pub fn compile_v1_with_options(
    inputs: &[&Path],
    entry: &str,
    output: &Path,
    options: V1CompileOptions,
) -> Result<usize> {
    let V1CompileOptions {
        allocation,
        native,
        control,
        emission,
        frontend,
        loop_opt,
    } = options;
    if inputs.is_empty() {
        return Err("V1 compilation requires at least one translation unit".into());
    }
    check_outputs(inputs, &[output])?;
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temp = TemporaryDirectory::new(parent)?;
    let native_frontend = frontend == V1Frontend::Native;
    let module = emit_module(inputs, &temp.0, options, false)?;
    let profile = MachineProfile::reference();
    let stack_top = profile.local_bytes - u64::from(profile.contexts) * profile.trap_stack_bytes;
    let stack_floor = (stack_top / 2).next_multiple_of(32);
    let trap_base = profile.local_bytes - profile.trap_stack_bytes;
    let manifest = format!(
        r#"{{"contexts":[{{"core":0,"entry":0,"thread":0}}],"mode":0,"ranges":[
          {{"base":{stack_floor},"bytes":{},"core":0,"kind":"stack","thread":0}},
          {{"base":0,"bytes":{stack_floor},"core":0,"kind":"arena","thread":0}},
          {{"base":{trap_base},"bytes":{},"core":0,"kind":"trap","thread":0}}],"wait_budgets":[64,64,64,64]}}"#,
        stack_top - stack_floor,
        profile.trap_stack_bytes
    );
    let deployment = Deployment::parse(&parse_json(manifest.as_bytes())?.canonical(), &profile)?;
    let attempt =
        |module: &Path, mode: ControlFlow, loops: V1LoopOpt| -> Result<(Vec<u8>, usize)> {
            let path = temp.0.join("lowered.s");
            let mut lower = Command::new(backend());
            lower
                .arg(module)
                .arg(entry)
                .arg(&path)
                .arg(stack_top.to_string())
                .args([
                    "--v1-scalar-abi",
                    "--v1-driver-verification",
                    "--control-flow",
                    mode.as_str(),
                    "--v1-loop-opt",
                    loops.as_str(),
                    "--regalloc",
                    allocation.as_str(),
                    "--verify-profile",
                    "rtl-scalar-core",
                    "--verify-tool",
                ])
                .arg(verify_tool());
            if native {
                lower.arg("--native-calls");
            }
            if native_frontend {
                lower.arg("--v1-native-target");
            }
            match emission {
                V1Backend::Assembly => {}
                V1Backend::Mc => {
                    lower.arg("--v1-mc-stream");
                }
                V1Backend::Machine => {
                    lower.arg("--v1-machine-stream");
                }
            }
            checked(
                &mut lower,
                "V1 scalar LLVM lowering (run make backend if unavailable)",
            )?;
            let mut contents = Vec::new();
            fs::File::open(&path)
                .and_then(|file| file.take(8 * 1024 * 1024 + 1).read_to_end(&mut contents))
                .map_err(|err| err.to_string())?;
            if contents.len() > 8 * 1024 * 1024 {
                return Err("V1 backend output exceeds 8 MiB host budget".into());
            }
            let proofs = ProofInputs::parse(b"[]", &profile)?;
            let mut spec = ImageSpec {
                entry: 0,
                core: None,
                segments: &[],
                handlers: &[],
                overlays: &[],
                deployment: &deployment,
                proofs: &proofs,
            };
            if emission != V1Backend::Assembly {
                use crate::v1::object::{LinkMember, link_verified};
                let object = assembly::mc_object(&contents, &profile)?;
                let SegmentContents::Code(words) = &object.sections[0].contents else {
                    return Err("V1 MC stream must produce a code section".into());
                };
                let members = [LinkMember {
                    object: &object,
                    bases: &[0],
                }];
                let (bytes, _) = link_verified(&members, &spec, &profile, &Default::default())
                    .map_err(|err| format!("V1 MC executable verification failed: {err}"))?;
                return Ok((bytes, words.len()));
            }
            let source = std::str::from_utf8(&contents).map_err(|err| err.to_string())?;
            for diagnostic in source
                .lines()
                .filter_map(|line| line.strip_prefix("// counted fallback "))
            {
                eprintln!("V1 counted fallback {diagnostic}");
            }
            let words = v1_words(source, &profile)?;
            let count = words.len();
            let segments = [ImageSegment {
                id: 0,
                base: 0,
                supervisor: false,
                contents: SegmentContents::Code(words),
            }];
            spec.segments = &segments;
            let bytes = spec.emit(&profile)?;
            let image = InspectedImage::parse(&bytes, &profile)?;
            let inputs = AnalysisInputs::new(&image, &profile).map_err(|err| err.to_string())?;
            verify_v1(&inputs, &Default::default())
                .map_err(|err| format!("V1 executable verification failed: {err}"))?;

            Ok((bytes, count))
        };
    let attempt_modes = |module: &Path, loops: V1LoopOpt| -> Result<(Vec<u8>, usize)> {
        match attempt(module, control, loops) {
            Err(reason) if control != ControlFlow::Baseline => {
                let baseline = attempt(module, ControlFlow::Baseline, loops)?;
                eprintln!(
                    "V1 control-flow fallback from {} to baseline: {reason}",
                    control.as_str()
                );
                Ok(baseline)
            }
            other => other,
        }
    };
    let attempt_loops = |module: &Path, loops: V1LoopOpt| -> Result<(Vec<u8>, usize)> {
        match attempt_modes(module, loops) {
            Err(reason) if loops != V1LoopOpt::Off => {
                let output = attempt_modes(module, V1LoopOpt::Off).map_err(|fallback| {
                    format!("{reason}\nV1 loop optimization fallback failed: {fallback}")
                })?;
                eprintln!("V1 loop optimization fallback to off: {reason}");
                Ok(output)
            }
            other => other,
        }
    };
    let (bytes, count) = match attempt_loops(&module, loop_opt) {
        Err(reason)
            if native_frontend
                && inputs.iter().any(|input| {
                    matches!(
                        input.extension().and_then(|ext| ext.to_str()),
                        Some("c" | "rs")
                    )
                }) =>
        {
            let fallback = emit_module(inputs, &temp.0, options, true)
                .and_then(|module| attempt_modes(&module, V1LoopOpt::Off))
                .map_err(|fallback| {
                    format!("{reason}\nV1 native frontend retry at -O1 failed: {fallback}")
                })?;
            eprintln!("V1 native frontend retried at -O1 with reduced loop unrolling: {reason}");
            fallback
        }
        other => other?,
    };

    let staged = temp.0.join("verified.elf");
    fs::write(&staged, bytes)
        .and_then(|()| fs::rename(&staged, output))
        .map_err(|err| err.to_string())?;
    Ok(count)
}
