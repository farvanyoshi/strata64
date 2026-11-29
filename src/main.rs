use std::{
    env, fs,
    path::Path,
    process::{self, Command},
};
use strata64::{
    Result, asm, compiler, elf, linker,
    object::{Binding, Object},
    profile::Profile,
    sim::{Config, Machine},
    toolchain::{
        Allocation, CallAbi, ControlFlow, LoopExits, TypedOptions, V1Backend, V1CompileOptions,
        V1Frontend, V1LoopOpt,
    },
};
fn read(path: &str) -> Result<Vec<u32>> {
    elf::unpack(&fs::read(path).map_err(|e| e.to_string())?)
}
fn read_bounded(path: &str, limit: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    let f = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    f.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("input exceeds V1 tool resource limit".into());
    }
    Ok(bytes)
}
fn usage() -> String {
    "usage: strata asm|object <input.s> <output.elf|o> [--profile name] | symbols <input.o> | dis <file.elf> | verify <file.elf> | run|profile|interpret <file.elf> [--timed] [--functional] [--wait N] [--external N] [--max-cycles N] [--arg N] [--trace file] [--dump-local file] [--dump-control file] | compile|compile-llvm|compile-calls|compile-native <input.c|input.rs|input.ll> <entry> <output.elf> [--profile name] | compile-v1 <input.c|input.rs|input.ll> <entry> <output.elf> [--native-calls] [--regalloc spill-all|block-local|global] [--control-flow baseline|prepared|counted|all] [--v1-backend assembly|mc|machine] [--v1-frontend compatibility|freestanding|native] [--v1-loop-opt off|vector|dma|all] | compile-units-v1 <entry> <output.elf> <input.c|rs|ll>... [--regalloc spill-all|block-local|global] [--control-flow baseline|prepared|counted|all] [--v1-backend assembly|mc|machine] [--v1-frontend compatibility|freestanding|native] [--v1-loop-opt off|vector|dma|all] | compile-units <entry> <output.elf> <input.c|rs|ll>... [--profile name] [--inline|--native-calls] [--regalloc spill-all|block-local|global] [--control-flow baseline|prepared|counted|all] [--loop-exits staged|split] | link <input.o>... -o <output.elf> [--entry symbol] [--profile name] | schedule <input.ll> <entry> <output.elf> | image <input.elf> <output.hex> --profile name | machine [profile] | asm-v1 <field.s> <fixture.bin> | object-v1 <input.s> <output.obj> [export ...] | link-v1 <output.elf> <deployment.json> <entry-pc> <input.obj> <base[,base...]> ... | interpret-v1|simulate-v1|profile-v1 <image.elf> [--max-cycles N] | dis-v1 <fixture.bin> | inspect-v1 <image.elf> [--profile <profile.json>] | verify-v1|resume-contracts-v1 <image.elf|deployment.json> [--profile <profile.json>] [--proof-solver builtin|external] [--max-expansions N] [--max-retained-bytes N] [--max-transition-bytes N] | machine-v1".into()
}
fn selected_profile(args: &[String], base: usize) -> Result<Profile> {
    if args.len() == base {
        return Ok(Profile::Reference);
    }
    if args.len() == base + 2 && args[base] == "--profile" {
        return Profile::parse(&args[base + 1]);
    }
    Err(usage())
}
type ParsedOptions = (
    Profile,
    Option<Allocation>,
    Option<ControlFlow>,
    Option<LoopExits>,
);
fn typed_options(args: &[String], base: usize) -> Result<ParsedOptions> {
    if args.len() < base {
        return Err(usage());
    }
    let mut profile = None;
    let mut allocation = None;
    let mut control = None;
    let mut exits = None;
    let mut n = base;
    while n < args.len() {
        match args[n].as_str() {
            "--profile" if profile.is_none() => {
                profile = Some(Profile::parse(args.get(n + 1).ok_or_else(usage)?)?);
                n += 2;
            }
            "--control-flow" if control.is_none() => {
                control = Some(ControlFlow::parse(args.get(n + 1).ok_or_else(usage)?)?);
                n += 2;
            }
            "--loop-exits" if exits.is_none() => {
                exits = Some(LoopExits::parse(args.get(n + 1).ok_or_else(usage)?)?);
                n += 2;
            }
            "--regalloc" if allocation.is_none() => {
                allocation = Some(Allocation::parse(args.get(n + 1).ok_or_else(usage)?)?);
                n += 2;
            }
            "--spill-all" if allocation.is_none() => {
                allocation = Some(Allocation::SpillAll);
                n += 1;
            }
            flag => {
                return Err(format!(
                    "unknown, conflicting or duplicate compiler option {flag}"
                ));
            }
        }
    }
    Ok((
        profile.unwrap_or(Profile::Reference),
        allocation,
        control,
        exits,
    ))
}
fn go() -> Result<()> {
    let a: Vec<_> = env::args().skip(1).collect();
    let cmd = a.first().ok_or_else(usage)?;
    match cmd.as_str() {
        "asm-v1" => {
            if a.len() != 3 {
                return Err(usage());
            }
            let input = read_bounded(&a[1], 8 * 1024 * 1024)?;
            let text = std::str::from_utf8(&input).map_err(|_| "V1 field source must be UTF-8")?;
            let words = strata64::v1::assembly::assemble(text, Default::default())?;
            let bytes: Vec<_> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            fs::write(&a[2], bytes).map_err(|e| e.to_string())?;
            println!(
                "assembled {} V1 syllables (unverified fixture binary)",
                words.len()
            );
        }
        "object-v1" => {
            if a.len() < 3 {
                return Err(usage());
            }
            let profile = strata64::v1::profile::MachineProfile::reference();
            let source = read_bounded(&a[1], 8 * 1024 * 1024)?;
            let source =
                std::str::from_utf8(&source).map_err(|_| "V1 field source must be UTF-8")?;
            let exports = a[3..].iter().cloned().collect();
            let object =
                strata64::v1::assembly::assemble_object(source, &exports, false, &profile)?;
            fs::write(&a[2], object.encode(&profile)?).map_err(|e| e.to_string())?;
        }
        "link-v1" => {
            use strata64::v1::{
                deployment::{Deployment, ProofInputs},
                image_writer::ImageSpec,
                object::{LinkMember, ObjectFile, link_verified},
                profile::MachineProfile,
            };
            if a.len() < 6 || !(a.len() - 4).is_multiple_of(2) {
                return Err(usage());
            }
            let profile = MachineProfile::reference();
            let deployment = Deployment::parse(&read_bounded(&a[2], 1024 * 1024)?, &profile)?;
            let entry = a[3].parse().map_err(|_| "invalid entry syllable PC")?;
            let proofs = ProofInputs::parse(b"[]", &profile)?;
            let mut objects = Vec::new();
            let mut bases = Vec::new();
            for pair in a[4..].as_chunks::<2>().0 {
                objects.push(ObjectFile::parse(
                    &read_bounded(&pair[0], 1024 * 1024)?,
                    &profile,
                )?);
                bases.push(
                    pair[1]
                        .split(',')
                        .map(|v| v.parse().map_err(|_| "invalid section base"))
                        .collect::<std::result::Result<Vec<u64>, _>>()?,
                );
            }
            let members: Vec<_> = objects
                .iter()
                .zip(&bases)
                .map(|(object, bases)| LinkMember { object, bases })
                .collect();
            let spec = ImageSpec {
                entry,
                core: None,
                segments: &[],
                handlers: &[],
                overlays: &[],
                deployment: &deployment,
                proofs: &proofs,
            };
            let (file, _) = link_verified(&members, &spec, &profile, &Default::default())?;
            fs::write(&a[1], file).map_err(|e| e.to_string())?;
        }
        "interpret-v1" | "simulate-v1" | "profile-v1" => {
            use strata64::v1::{
                cycle::CycleSimulator,
                execution::ExecutionStop,
                functional::Functional,
                image::InspectedImage,
                install::Installer,
                profile::MachineProfile,
                verify::{inputs::AnalysisInputs, verify_v1},
            };
            if a.len() != 2 && !(a.len() == 4 && a[2] == "--max-cycles") {
                return Err(usage());
            }
            let max_cycles: u64 = if a.len() == 4 {
                a[3].parse().map_err(|_| "invalid V1 cycle budget")?
            } else {
                100_000
            };
            let profile = MachineProfile::reference();
            let image = InspectedImage::parse(&read_bounded(&a[1], 16 * 1024 * 1024)?, &profile)?;
            let inputs = AnalysisInputs::new(&image, &profile).map_err(|e| e.to_string())?;
            let approval = verify_v1(&inputs, &Default::default()).map_err(|e| e.to_string())?;
            if cmd == "profile-v1" {
                use std::io::{self, Write};
                let evidence = strata64::v1::profiling::profile_replay(
                    approval,
                    Vec::new(),
                    Vec::new(),
                    max_cycles,
                )?;
                io::stdout()
                    .lock()
                    .write_all(&evidence.canonical_json())
                    .map_err(|e| e.to_string())?;
                return Ok(());
            }
            let state = if cmd == "simulate-v1" {
                let mut installer = Installer::new(CycleSimulator::default())?;
                let installed = installer.activate(approval)?;
                match installer
                    .backend_mut()
                    .run(&installed, max_cycles.into(), |_| {})?
                {
                    ExecutionStop::Halted => installer.backend().snapshot(&installed)?,
                    ExecutionStop::Architectural(fault) => {
                        return Err(format!(
                            "V1 cycle architectural fault {:?} at core {} context {} PC {} cycle {}: {}",
                            fault.cause,
                            fault.context.core,
                            fault.context.thread,
                            fault.pc,
                            fault.detected_cycle,
                            fault.message
                        ));
                    }
                    ExecutionStop::Host(stop) => {
                        return Err(format!("V1 cycle host stop: {stop:?}"));
                    }
                    ExecutionStop::Debugger => return Err("V1 cycle debugger stop".into()),
                }
            } else {
                let mut installer = Installer::new(Functional::default())?;
                let installed = installer.activate(approval)?;
                let stop = installer
                    .backend_mut()
                    .run(&installed, max_cycles, |_| {})?;
                if stop != ExecutionStop::Halted {
                    return Err(format!("V1 functional stop: {stop:?}"));
                }
                installer.backend().snapshot(&installed)?
            };
            for context in &state.contexts {
                println!(
                    "core {} context {} halted at PC {} after {} issues, r8={}",
                    context.context.core,
                    context.context.thread,
                    context.pc,
                    context.issue_count,
                    context.bank.registers.scalar[8]
                );
            }
            println!("{} core cycles including startup", state.cores[0].cycle);
        }
        "dis-v1" => {
            if a.len() != 2 {
                return Err(usage());
            }
            let bytes = read_bounded(&a[1], 4 * 1024 * 1024)?;
            if !bytes.len().is_multiple_of(4) {
                return Err("V1 fixture length is not whole syllables".into());
            }
            let words: Vec<_> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|w| u32::from_le_bytes(*w))
                .collect();
            print!(
                "{}",
                strata64::v1::assembly::disassemble(&words, Default::default())?
            );
        }
        "machine-v1" => {
            if a.len() != 1 {
                return Err(usage());
            }
            let p = strata64::v1::profile::MachineProfile::reference();
            println!("{}", std::str::from_utf8(p.bytes()).unwrap());
        }
        "verify-v1" | "resume-contracts-v1" => {
            if a.len() < 2 {
                return Err(usage());
            }
            let mut options = strata64::v1::verify::VerificationOptions::default();
            let mut solver = None;
            let mut expansions = None;
            let mut retained = None;
            let mut working = None;
            let mut profile = None;
            let mut n = 2;
            while n < a.len() {
                let value = a.get(n + 1).ok_or_else(usage)?;
                match a[n].as_str() {
                    "--proof-solver" if solver.is_none() => {
                        solver = Some(
                            strata64::v1::verify::ProofSolver::parse(value)
                                .map_err(|e| e.to_string())?,
                        )
                    }
                    "--max-expansions" if expansions.is_none() => {
                        expansions = Some(
                            value
                                .parse::<usize>()
                                .map_err(|_| "invalid analysis expansion budget")?,
                        )
                    }
                    "--max-retained-bytes" if retained.is_none() => {
                        retained = Some(
                            value
                                .parse::<usize>()
                                .map_err(|_| "invalid retained memory budget")?,
                        )
                    }
                    "--max-transition-bytes" if working.is_none() => {
                        working = Some(
                            value
                                .parse::<usize>()
                                .map_err(|_| "invalid transition memory budget")?,
                        )
                    }
                    "--profile" if profile.is_none() => profile = Some(value.clone()),
                    flag => {
                        return Err(format!(
                            "unknown or duplicate V1 verification option {flag}"
                        ));
                    }
                }
                n += 2;
            }
            if let Some(s) = solver {
                options.solver = s;
            }
            if let Some(n) = expansions {
                options.max_expansions = n;
            }
            if let Some(n) = retained {
                options.max_retained_bytes = n;
            }
            if let Some(n) = working {
                options.max_transition_bytes = n;
            }
            options.validate().map_err(|e| e.to_string())?;
            let p = if let Some(path) = profile {
                strata64::v1::profile::MachineProfile::parse(&read_bounded(&path, 1048576)?)?
            } else {
                strata64::v1::profile::MachineProfile::reference()
            };
            let source = read_bounded(&a[1], 16 * 1024 * 1024)?;
            let image;
            let joint;
            let inputs = if source.starts_with(b"\x7fELF") {
                image = strata64::v1::image::InspectedImage::parse(&source, &p)?;
                strata64::v1::verify::inputs::AnalysisInputs::new(&image, &p)
            } else {
                let parent = std::path::Path::new(&a[1])
                    .parent()
                    .unwrap_or(std::path::Path::new("."));
                joint = strata64::v1::deployment_image::InspectedDeployment::parse(
                    &source,
                    &p,
                    |name| {
                        let path = parent.join(name);
                        read_bounded(
                            path.to_str().ok_or("non-UTF8 deployment image path")?,
                            16 * 1024 * 1024,
                        )
                    },
                )?;
                strata64::v1::verify::inputs::AnalysisInputs::deployment_inputs(&joint, &p)
            }
            .map_err(|e| e.to_string())?;
            if a[0] == "resume-contracts-v1" {
                use strata64::v1::{
                    metadata::{Json, hex},
                    verify::{analyze_state_model, contracts::FORMAT_VERSION},
                };
                let report = analyze_state_model(&inputs, &options).map_err(|e| e.to_string())?;
                let contracts = &report.checked.resume_contracts;
                let output = Json::Object(std::collections::BTreeMap::from([
                    (
                        "contract_format_version".into(),
                        Json::Number(FORMAT_VERSION as u64),
                    ),
                    (
                        "execution_content_digest".into(),
                        Json::String(hex(&contracts.execution_identity().digest())),
                    ),
                    ("handlers".into(), contracts.metadata()),
                    (
                        "images".into(),
                        Json::Array(
                            inputs
                                .deployment()
                                .entries()
                                .iter()
                                .map(|e| e.context.core)
                                .collect::<std::collections::BTreeSet<_>>()
                                .into_iter()
                                .map(|core| {
                                    Json::Object(std::collections::BTreeMap::from([
                                        ("core".into(), Json::Number(core as u64)),
                                        (
                                            "handlers".into(),
                                            contracts.metadata_for_core(Some(core)),
                                        ),
                                    ]))
                                })
                                .collect(),
                        ),
                    ),
                    (
                        "host_retry_contracts".into(),
                        Json::Array(
                            contracts
                                .host_contracts()
                                .map(|(context, pc, digest, _)| {
                                    Json::Object(std::collections::BTreeMap::from([
                                        (
                                            "context".into(),
                                            Json::Array(vec![
                                                Json::Number(context.core as u64),
                                                Json::Number(context.thread as u64),
                                            ]),
                                        ),
                                        ("PC".into(), Json::Number(pc as u64)),
                                        ("digest".into(), Json::String(hex(&digest))),
                                    ]))
                                })
                                .collect(),
                        ),
                    ),
                    (
                        "fact_count".into(),
                        Json::Number(contracts.fact_count() as u64),
                    ),
                    (
                        "metadata_validated".into(),
                        Json::Bool(report.checked.resume_metadata_validated),
                    ),
                    ("execution_approval".into(), Json::Bool(false)),
                    (
                        "static_handler_policy_revision".into(),
                        Json::Number(report.checked.handler_policy.revision() as u64),
                    ),
                    (
                        "unresolved_obligations".into(),
                        Json::Array(
                            report
                                .unresolved_obligations
                                .into_iter()
                                .map(Json::String)
                                .collect(),
                        ),
                    ),
                ]));
                println!("{}", std::str::from_utf8(&output.canonical()).unwrap());
                return Ok(());
            }
            use strata64::v1::{
                metadata::{Json, hex},
                verify::approval,
            };
            if !approval::PRODUCTION_APPROVAL_ENABLED {
                let report = approval::check_v1(&inputs, &options).map_err(|e| e.to_string())?;
                let summary = approval::summary(&inputs, &report).canonical();
                println!("{}", std::str::from_utf8(&summary).unwrap());
                return Err("V1 full-verifier completion gate remains closed. No execution approval was generated.".into());
            }
            let verified = approval::verify_v1(&inputs, &options).map_err(|e| e.to_string())?;
            let Json::Object(mut summary) = approval::summary(&inputs, verified.evidence()) else {
                unreachable!("verification summary is an object");
            };
            summary.insert("verified".into(), Json::Bool(true));
            summary.insert(
                "approval_digest".into(),
                Json::String(hex(&verified.digest())),
            );
            let summary = Json::Object(summary).canonical();
            println!("{}", std::str::from_utf8(&summary).unwrap());
        }
        "inspect-v1" => {
            if a.len() != 2 && !(a.len() == 4 && a[2] == "--profile") {
                return Err(usage());
            }
            let p = if a.len() == 4 {
                strata64::v1::profile::MachineProfile::parse(&read_bounded(&a[3], 1048576)?)?
            } else {
                strata64::v1::profile::MachineProfile::reference()
            };
            let image = strata64::v1::image::InspectedImage::parse(
                &read_bounded(&a[1], 16 * 1024 * 1024)?,
                &p,
            )?;
            println!(
                "STRATA04 integrity/structure inspected: {} regions, {} bundles, {} calls, {} returns. Use verify-v1 for deployment verification.",
                image.regions().len(),
                image.structure().bundles().len(),
                image.structure().control().calls.len(),
                image.structure().control().returns.len()
            );
        }
        "compile-units" => {
            if a.len() < 4 {
                return Err(usage());
            }
            let mut inputs = vec![];
            let mut profile = None;
            let mut inline = false;
            let mut native = false;
            let mut allocation = None;
            let mut control = None;
            let mut exits = None;
            let mut n = 3;
            while n < a.len() {
                match a[n].as_str() {
                    "--profile" if profile.is_none() => {
                        profile = Some(Profile::parse(a.get(n + 1).ok_or_else(usage)?)?);
                        n += 2;
                    }
                    "--control-flow" if control.is_none() => {
                        control = Some(ControlFlow::parse(a.get(n + 1).ok_or_else(usage)?)?);
                        n += 2;
                    }
                    "--loop-exits" if exits.is_none() => {
                        exits = Some(LoopExits::parse(a.get(n + 1).ok_or_else(usage)?)?);
                        n += 2;
                    }
                    "--regalloc" if allocation.is_none() => {
                        allocation = Some(Allocation::parse(a.get(n + 1).ok_or_else(usage)?)?);
                        n += 2;
                    }
                    "--spill-all" if allocation.is_none() => {
                        allocation = Some(Allocation::SpillAll);
                        n += 1;
                    }
                    "--native-calls" if !native => {
                        native = true;
                        n += 1;
                    }
                    "--inline" if !inline => {
                        inline = true;
                        n += 1;
                    }
                    flag if flag.starts_with('-') => {
                        return Err(format!("unknown or duplicate compile-units option {flag}"));
                    }
                    _ => {
                        inputs.push(std::path::PathBuf::from(&a[n]));
                        n += 1;
                    }
                }
            }
            if native && inline {
                return Err("native calls and inlining cannot be combined".into());
            }
            let words = strata64::toolchain::compile_units_with_options(
                &inputs,
                &a[1],
                Path::new(&a[2]),
                TypedOptions {
                    profile: profile.unwrap_or(Profile::Reference),
                    allocation: allocation.unwrap_or_default(),
                    control: control.unwrap_or_default(),
                    loop_exits: exits.unwrap_or_default(),
                    abi: if native {
                        CallAbi::Native
                    } else if inline {
                        CallAbi::Inline
                    } else {
                        CallAbi::Dispatch
                    },
                },
            )?;
            println!(
                "compiled, linked and verified {} translation unit(s); {} code bytes",
                inputs.len(),
                words * 4
            );
        }
        "object" => {
            let profile = selected_profile(&a, 3)?;
            strata64::toolchain::check_outputs(&[a[1].as_ref()], &[a[2].as_ref()])?;
            let src = fs::read_to_string(&a[1]).map_err(|e| e.to_string())?;
            let object = asm::assemble_object(&src, profile)?;
            let bytes = object.pack()?;
            fs::write(&a[2], bytes).map_err(|e| e.to_string())?;
            println!(
                "assembled {} syllables, {} symbols, {} relocations for {}",
                object.words.len(),
                object.symbols.len(),
                object.relocations.len(),
                profile.name()
            );
        }
        "symbols" => {
            if a.len() != 2 {
                return Err(usage());
            }
            let object = Object::unpack(&fs::read(&a[1]).map_err(|e| e.to_string())?)?;
            println!(
                "object ABI 1; profile {} {:016x}; addresses in syllables",
                object.profile.name(),
                object.profile.fingerprint()
            );
            for s in &object.symbols {
                println!(
                    "{}\t{}\t{}",
                    s.value
                        .map_or_else(|| "undefined".into(), |v| v.to_string()),
                    if s.binding == Binding::Global {
                        "global"
                    } else {
                        "local"
                    },
                    s.name
                );
            }
            for r in &object.relocations {
                println!("reloc\t{}\t{:?}\t{}{:+}", r.at, r.kind, r.symbol, r.addend);
            }
        }
        "machine" => {
            if a.len() > 2 {
                return Err(usage());
            }
            let profile = if a.len() == 2 {
                Profile::parse(&a[1])?
            } else {
                Profile::Reference
            };
            println!("{}", profile.description());
        }
        "asm" => {
            let profile = selected_profile(&a, 3)?;
            let src = fs::read_to_string(&a[1]).map_err(|e| e.to_string())?;
            let words = asm::assemble(&src)?;
            profile.verify(&words)?;
            fs::write(&a[2], elf::pack_for(&words, profile)).map_err(|e| e.to_string())?;
            println!("assembled and verified {} syllables", words.len());
        }
        "dis" => {
            if a.len() != 2 {
                return Err(usage());
            }
            println!("{}", asm::disassemble(&read(&a[1])?)?);
        }
        "verify" => {
            if a.len() != 2 {
                return Err(usage());
            }
            let (words, profile) = elf::inspect(&fs::read(&a[1]).map_err(|e| e.to_string())?)?;
            let b = profile.verify(&words)?;
            println!(
                "verified {} bundles, {} bytes, profile {} {:016x}",
                b.len(),
                words.len() * 4,
                profile.name(),
                profile.fingerprint()
            );
        }
        "image" => {
            if a.len() != 5 || a[3] != "--profile" {
                return Err(usage());
            }
            if Path::new(&a[2]).extension().and_then(|x| x.to_str()) != Some("hex") {
                return Err("loader image output must use .hex extension".into());
            }
            let profile = Profile::parse(&a[4])?;
            if profile == Profile::Reference {
                return Err("select a hardware profile for a loader image".into());
            }
            strata64::toolchain::check_outputs(
                &[Path::new(&a[1])],
                &[
                    Path::new(&a[2]),
                    &Path::new(&a[2]).with_extension("json"),
                    &Path::new(&a[2]).with_extension("targets.hex"),
                ],
            )?;
            let words = read(&a[1])?;
            profile.verify(&words)?;
            let hex = words
                .iter()
                .map(|word| format!("{word:08x}\n"))
                .collect::<String>();
            fs::write(&a[2], hex).map_err(|e| e.to_string())?;
            let hash = words
                .iter()
                .flat_map(|word| word.to_le_bytes())
                .fold(0xcbf29ce484222325u64, |h, b| {
                    (h ^ b as u64).wrapping_mul(0x100000001b3)
                });
            let metadata =
                strata64::program::ControlFlowMetadata::derive(&strata64::isa::decode(&words)?)?;
            let metadata_hash = metadata.fingerprint();
            let bitmap = metadata.bitmap(profile.code_bytes() / 4);
            let bitmap_hash = bitmap
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .fold(0xcbf29ce484222325u64, |h, b| {
                    (h ^ b as u64).wrapping_mul(0x100000001b3)
                });
            fs::write(
                Path::new(&a[2]).with_extension("targets.hex"),
                bitmap
                    .iter()
                    .map(|w| format!("{w:08x}\n"))
                    .collect::<String>(),
            )
            .map_err(|e| e.to_string())?;
            let manifest = format!(
                "{{\n  \"profile\": \"{}\",\n  \"profile_fingerprint\": \"{:016x}\",\n  \"code_fingerprint\": \"{hash:016x}\",\n  \"program_words\": {},\n  \"entry_syllable\": 0,\n  \"control_metadata_fingerprint\": \"{metadata_hash:016x}\",\n  \"return_bitmap_fingerprint\": \"{bitmap_hash:016x}\",\n  \"return_bitmap_words\": {},\n  \"fingerprint_algorithm\": \"FNV-1a-64 (compatibility only)\"\n}}\n",
                profile.name(),
                profile.fingerprint(),
                words.len(),
                bitmap.len()
            );
            fs::write(Path::new(&a[2]).with_extension("json"), manifest)
                .map_err(|e| e.to_string())?;
            println!(
                "verified loader image: {} syllables for {}",
                words.len(),
                profile.name()
            );
        }
        "link" => {
            let mut inputs = vec![];
            let mut output = None;
            let mut entry = None;
            let mut profile = None;
            let mut n = 1;
            while n < a.len() {
                match a[n].as_str() {
                    "-o" | "--entry" | "--profile" => {
                        let value = a.get(n + 1).ok_or_else(usage)?;
                        match a[n].as_str() {
                            "-o" if output.is_none() => output = Some(value),
                            "--entry" if entry.is_none() => entry = Some(value.as_str()),
                            "--profile" if profile.is_none() => {
                                profile = Some(Profile::parse(value)?)
                            }
                            _ => return Err("duplicate linker option".into()),
                        }
                        n += 2;
                    }
                    flag if flag.starts_with('-') => {
                        return Err(format!("unknown linker option {flag}"));
                    }
                    _ => {
                        inputs.push(a[n].clone());
                        n += 1;
                    }
                }
            }
            let output = output.ok_or_else(usage)?;
            if inputs.is_empty() {
                return Err(usage());
            }
            let map = Path::new(output).with_extension("map");
            strata64::toolchain::check_outputs(
                &inputs.iter().map(Path::new).collect::<Vec<_>>(),
                &[Path::new(output), &map],
            )?;
            let contents = inputs
                .iter()
                .map(|p| fs::read(p).map_err(|e| format!("{p}: {e}")))
                .collect::<Result<Vec<_>>>()?;
            let elf_count = contents
                .iter()
                .filter(|b| b.starts_with(b"\x7fELF"))
                .count();
            let objects = if elf_count == contents.len() {
                contents
                    .iter()
                    .zip(&inputs)
                    .map(|(b, p)| Object::unpack(b).map_err(|e| format!("{p}: {e}")))
                    .collect::<Result<Vec<_>>>()?
            } else if elf_count == 0 {
                let text = contents
                    .iter()
                    .map(|b| {
                        std::str::from_utf8(b)
                            .map_err(|_| "assembly input is not UTF-8".to_string())
                    })
                    .collect::<Result<Vec<_>>>()?
                    .join("\n");
                vec![asm::assemble_object(
                    &text,
                    profile.unwrap_or(Profile::Reference),
                )?]
            } else {
                return Err("cannot mix assembly source and ELF object inputs".into());
            };
            if let Some(profile) = profile
                && objects.iter().any(|o| o.profile != profile)
            {
                return Err(
                    "requested profile differs from object profile; rebuild objects".into(),
                );
            }
            let linked = linker::link(&objects, entry)?;
            let names = if elf_count == 0 {
                vec![inputs.join(" + ")]
            } else {
                inputs
            };
            fs::write(map, linked.map(&names)).map_err(|e| e.to_string())?;
            fs::write(output, elf::pack_for(&linked.words, linked.profile))
                .map_err(|e| e.to_string())?;
            println!(
                "linked and verified {} syllables from {} object(s) for {}",
                linked.words.len(),
                objects.len(),
                linked.profile.name()
            );
        }
        "compile-v1" | "compile-units-v1" => {
            if a.len() < 4 {
                return Err(usage());
            }
            let units = cmd == "compile-units-v1";
            let (entry, output, mut inputs, mut n) = if units {
                (&a[1], Path::new(&a[2]), Vec::new(), 3)
            } else {
                (&a[2], Path::new(&a[3]), vec![Path::new(&a[1])], 4)
            };
            let mut native = units;
            let mut allocation = None;
            let mut control = None;
            let mut backend = None;
            let mut frontend = None;
            let mut loop_opt = None;
            while n < a.len() {
                match a[n].as_str() {
                    "--regalloc" if allocation.is_none() => {
                        allocation = Some(Allocation::parse(a.get(n + 1).ok_or_else(usage)?)?);
                        n += 2;
                    }
                    "--control-flow" if control.is_none() => {
                        control = Some(ControlFlow::parse(a.get(n + 1).ok_or_else(usage)?)?);
                        n += 2;
                    }
                    "--v1-backend" if backend.is_none() => {
                        backend = Some(V1Backend::parse(a.get(n + 1).ok_or_else(usage)?)?);
                        n += 2;
                    }
                    "--v1-frontend" if frontend.is_none() => {
                        frontend = Some(V1Frontend::parse(a.get(n + 1).ok_or_else(usage)?)?);
                        n += 2;
                    }
                    "--v1-loop-opt" if loop_opt.is_none() => {
                        loop_opt = Some(V1LoopOpt::parse(a.get(n + 1).ok_or_else(usage)?)?);
                        n += 2;
                    }
                    "--native-calls" if !native => {
                        native = true;
                        n += 1;
                    }
                    input if units && !input.starts_with("--") => {
                        inputs.push(Path::new(input));
                        n += 1;
                    }
                    _ => return Err(usage()),
                }
            }
            let count = strata64::toolchain::compile_v1_with_options(
                &inputs,
                entry,
                output,
                V1CompileOptions {
                    allocation: allocation.unwrap_or_default(),
                    native,
                    control: control.unwrap_or(ControlFlow::Baseline),
                    emission: backend.unwrap_or_default(),
                    frontend: frontend.unwrap_or_default(),
                    loop_opt: loop_opt.unwrap_or_default(),
                },
            )?;
            println!(
                "compiled and verified {count} V1 syllables from {} unit(s)",
                inputs.len()
            );
        }
        "compile" | "schedule" | "compile-llvm" | "compile-calls" | "compile-native" => {
            let typed = cmd == "compile-llvm" || cmd == "compile-calls" || cmd == "compile-native";
            let (profile, allocation, control, exits) = if typed {
                typed_options(&a, 4)?
            } else {
                (selected_profile(&a, 4)?, None, None, None)
            };
            let path = Path::new(&a[1]);
            let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
            let mut temp = None;
            let src = if ext == "ll" {
                fs::read_to_string(path).map_err(|e| e.to_string())?
            } else {
                let out = Path::new(&a[3]).with_extension(format!("{}.ll", process::id()));
                let status = match ext {
                    "c" => Command::new("clang")
                        .args(if typed {
                            vec!["--target=riscv64-unknown-none-elf"]
                        } else {
                            vec![]
                        })
                        .args([
                            "-S",
                            "-emit-llvm",
                            "-O1",
                            "-ffreestanding",
                            "-fno-vectorize",
                            "-fno-slp-vectorize",
                            &a[1],
                            "-o",
                        ])
                        .arg(&out)
                        .status(),
                    "rs" => Command::new("rustc")
                        .args([
                            "--crate-type",
                            "lib",
                            "--edition=2024",
                            "-C",
                            "opt-level=1",
                            "-C",
                            "overflow-checks=off",
                            "-C",
                            "panic=abort",
                            "--emit=llvm-ir",
                            &a[1],
                            "-o",
                        ])
                        .arg(&out)
                        .status(),
                    _ => return Err("input must be .c, .rs or .ll".into()),
                }
                .map_err(|e| e.to_string())?;
                if !status.success() {
                    return Err("host frontend failed".into());
                }
                let src = fs::read_to_string(&out).map_err(|e| e.to_string())?;
                temp = Some(out);
                src
            };
            let result = if typed {
                let input = temp
                    .clone()
                    .unwrap_or_else(|| Path::new(&a[1]).to_path_buf());
                let output = Path::new(&a[3]).with_extension(format!("{}.llvm.s", process::id()));
                let result = if profile.local_bytes() == 0 {
                    Err("LLVM backend requires a local-memory profile".into())
                } else {
                    strata64::toolchain::emit_typed(
                        &input,
                        &a[2],
                        &output,
                        TypedOptions {
                            profile,
                            allocation: allocation.unwrap_or_default(),
                            control: control.unwrap_or_default(),
                            loop_exits: exits.unwrap_or_default(),
                            abi: if cmd == "compile-native" {
                                CallAbi::Native
                            } else if cmd == "compile-calls" {
                                CallAbi::Dispatch
                            } else {
                                CallAbi::Inline
                            },
                        },
                    )
                };
                let _ = fs::remove_file(output);
                result
            } else {
                compiler::lower_llvm(&src, &a[2])
            };
            if let Some(t) = temp {
                let _ = fs::remove_file(t);
            }
            let assembly = result?;
            let words = asm::assemble(&assembly)?;
            profile.verify(&words)?;
            fs::write(&a[3], elf::pack_for(&words, profile)).map_err(|e| e.to_string())?;
            fs::write(Path::new(&a[3]).with_extension("s"), assembly).map_err(|e| e.to_string())?;
            println!(
                "compiled {} backend; {} bytes",
                if typed {
                    "typed LLVM TargetMachine"
                } else {
                    "restricted SSA bridge"
                },
                words.len() * 4
            );
        }
        "run" | "profile" | "interpret" => {
            if a.len() < 2 {
                return Err(usage());
            }
            let mut config = Config::default();
            let mut args = vec![];
            let mut trace = None;
            let mut dump_local = None;
            let mut dump_control = None;
            let mut functional = cmd == "interpret";
            let mut n = 2;
            while n < a.len() {
                match a[n].as_str() {
                    "--timed" => config.timed = true,
                    "--functional" => functional = true,
                    "--wait" | "--external" | "--max-cycles" | "--arg" | "--trace"
                    | "--dump-local" | "--dump-control" => {
                        let key = &a[n];
                        n += 1;
                        let v = a.get(n).ok_or("option needs a value")?;
                        if key == "--dump-control" {
                            dump_control = Some(v.clone())
                        } else if key == "--dump-local" {
                            dump_local = Some(v.clone())
                        } else if key == "--trace" {
                            trace = Some(v.clone())
                        } else {
                            let v = v.parse::<u64>().map_err(|_| "bad numeric option")?;
                            match key.as_str() {
                                "--wait" => config.wait_cycles = v,
                                "--external" => config.external_latency = v,
                                "--max-cycles" => config.max_cycles = v,
                                _ => args.push(v),
                            }
                        }
                    }
                    x => return Err(format!("unknown option {x}")),
                }
                n += 1;
            }
            if args.len() > 8 {
                return Err("at most eight arguments".into());
            }
            let (words, machine_profile) =
                elf::inspect(&fs::read(&a[1]).map_err(|e| e.to_string())?)?;
            let (r, ls, cycle, issued, operations, memory_bytes, events) = if functional {
                use strata64::interpreter::{Interpreter, Options};
                let mut m = Interpreter::new(Options {
                    timed: config.timed,
                    wait_cycles: config.wait_cycles,
                    external_latency: config.external_latency,
                    max_cycles: config.max_cycles,
                });
                m.ls.resize(machine_profile.local_bytes(), 0);
                for (n, v) in args.iter().enumerate() {
                    m.r[8 + n] = *v;
                }
                m.run(&words)?;
                if let Some(path) = &dump_control {
                    fs::write(
                        path,
                        control_dump(
                            &m.b,
                            &m.prepared_snapshot(),
                            m.fetch,
                            m.lc,
                            &m.loop_snapshot(),
                        ),
                    )
                    .map_err(|e| e.to_string())?;
                }
                let events = m
                    .issues
                    .iter()
                    .map(|(cycle, pc)| strata64::sim::Trace {
                        cycle: *cycle,
                        pc: *pc,
                        writes: vec![],
                    })
                    .collect();
                (
                    m.r,
                    m.ls,
                    m.cycle,
                    m.issued,
                    m.operations,
                    m.memory_bytes,
                    events,
                )
            } else {
                let mut m = Machine::new(config);
                m.ls.resize(machine_profile.local_bytes(), 0);
                for (n, v) in args.iter().enumerate() {
                    m.r[8 + n] = *v;
                }
                m.run(&words)?;
                if let Some(path) = &dump_control {
                    fs::write(
                        path,
                        control_dump(
                            &m.b,
                            &m.prepared_snapshot(),
                            m.fetch,
                            m.lc,
                            &m.loop_snapshot(),
                        ),
                    )
                    .map_err(|e| e.to_string())?;
                }
                (
                    m.r,
                    m.ls,
                    m.cycle,
                    m.issued,
                    m.operations,
                    m.memory_bytes,
                    m.trace,
                )
            };
            println!(
                "r8={} cycles={cycle} bundles={issued} operations={operations} memory_bytes={memory_bytes}",
                r[8]
            );
            if let Some(path) = dump_local {
                fs::write(path, ls).map_err(|e| e.to_string())?;
            }
            if let Some(path) = trace {
                let mut out = "cycle,pc,register,value,poison\n".to_string();
                for t in &events {
                    if t.writes.is_empty() {
                        out.push_str(&format!("{},{},,,\n", t.cycle, t.pc))
                    } else {
                        for (r, v, p) in &t.writes {
                            let register = if *r < 64 {
                                format!("r{r}")
                            } else if *r < 72 {
                                format!("b{}", r - 64)
                            } else {
                                "LC".into()
                            };
                            out.push_str(&format!("{},{},{register},{v},{p}\n", t.cycle, t.pc));
                        }
                    }
                }
                fs::write(path, out).map_err(|e| e.to_string())?;
            }
        }
        _ => return Err(usage()),
    }
    Ok(())
}
fn control_dump(
    b: &[u64; 8],
    prepared: &[strata64::control::PreparedSnapshot; 8],
    fetch: strata64::control::FetchCounters,
    lc: u64,
    loops: &strata64::control::LoopSnapshot,
) -> String {
    let mut out = String::new();
    for (n, v) in b.iter().enumerate() {
        out.push_str(&format!("BREG {n} {v}\n"));
    }
    out.push_str(&format!(
        "FETCHES {} {} {}\n",
        fetch.primary, fetch.preparation, fetch.loop_hits
    ));
    for (n, p) in prepared.iter().enumerate() {
        out.push_str(&format!(
            "PREP {n} {} {} {} {}\n",
            u8::from(p.target.is_some()),
            p.target.unwrap_or(0),
            p.remaining,
            p.length
        ));
        for (w, value) in p.words.iter().enumerate() {
            out.push_str(&format!("PWORD {n} {w} {value}\n"));
        }
    }
    out.push_str(&format!(
        "LC {lc}\nLOOP {} {} {} {}\n",
        u8::from(loops.started),
        u8::from(loops.interval.is_some()),
        loops.interval.unwrap_or_default().0,
        loops.interval.unwrap_or_default().1
    ));
    for (n, tag) in loops.tags.iter().enumerate() {
        out.push_str(&format!(
            "LWORD {n} {} {} {}\n",
            u8::from(tag.is_some()),
            tag.unwrap_or_default(),
            loops.words[n]
        ));
    }
    out
}
fn main() {
    if let Err(e) = go() {
        eprintln!("error: {e}");
        process::exit(1)
    }
}
