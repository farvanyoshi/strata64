//! Measured inventory only. Uncovered effects keep the final gate closed.
use super::{
    analysis::{Budget, infer},
    checker::check,
    inputs::AnalysisInputs,
    kernel,
    request::Names,
    state::Execution,
    tests::fixture,
    *,
};
use crate::v1::{
    Format, Instruction, Kind, Opcode, assembly, catalog, image::InspectedImage, metadata::Json,
    profile::MachineProfile,
};
fn base(op: Opcode) -> Instruction {
    let s = op.spec();
    let (mut rd, mut ra, mut rb) = (8, 1, 2);
    for (mask, v) in [(0x3f000, &mut rd), (0xfc0, &mut ra), (63, &mut rb)] {
        if s.reserved & mask != 0 {
            *v = 0;
        }
    }
    let count = (0..=2).find(|n| s.extensions & (1 << n) != 0).unwrap();
    let mut ext = vec![0; count];
    match s.format {
        Format::Cmp | Format::Tbit => rd = 2,
        Format::Mem | Format::Vmem | Format::Async => rb = 0,
        Format::Wait => ra = 2,
        Format::Loopbranch => {
            rd = 63;
            ra = 63;
            rb = 63;
        }
        Format::Scconfig => {
            ra = 10;
            rb = 11;
        }
        Format::Dma2d => {
            ext[0] = 0xa20;
        }
        Format::Dmalist => {
            ext[0] = 3 << 3;
        }
        Format::Plogic => {
            rd = 2;
            ra = 2;
            rb = if op == Opcode::Pnot { 0 } else { 3 };
        }
        Format::Scdma => {
            rd = 0;
            if op == Opcode::ScFlush {
                ra = 0;
            }
        }
        Format::Bitfield => {
            if op == Opcode::Dep {
                ra = 0;
            } else {
                rb = 0;
            }
        }
        Format::Cancel => {
            rd = 0;
            ra = 0;
        }
        Format::Bget => ra = 1,
        Format::Dwait => rd = 0,
        Format::Bset | Format::Bbranch => rd = 1,
        Format::Branch | Format::Call => {
            rd = 0;
            ra = 0;
            rb = 0;
        }
        Format::Check => {
            ra = 0;
            rb = 0;
        }
        Format::Prep => {
            rd = 1;
            ra = 0;
            rb = 0;
        }
        Format::Typed => {
            ext[0] = (0..10).find(|n| s.types & (1 << n) != 0).unwrap();
            if matches!(
                s.kind,
                Kind::Broadcast | Kind::Extract | Kind::Reduction | Kind::VectorUnary
            ) {
                rb = 0;
            }
        }
        _ => {}
    }
    Instruction::new(op, 0, rd, ra, rb, ext).unwrap_or_else(|e| panic!("{}: {e}", s.name))
}
fn program(i: &Instruction) -> String {
    use Opcode::*;
    let text = assembly::disassemble(&i.encode(true).unwrap(), Default::default()).unwrap();
    if i.opcode == BrRet {
        return format!(
            "{{br.call @callee}}\n{{halt 0,0,0}}\ncallee:\nmeasured_instruction:\n{text}"
        );
    }
    if matches!(i.opcode, Eret | TagCancel) {
        let body = if i.opcode == Eret {
            "{trap 0,0,0}"
        } else {
            "{stg 0,0,0}\n{ldg.wait 9,0,0}"
        };
        return format!(
            "{{movi 10,0,0 [0,0]}}\n{{mov.rs 16,10,0}}\n{body}\n{{halt 0,0,0}}\nhandler:\nmeasured_instruction:\n{text}\n{{halt 0,0,0}}"
        );
    }
    let mut prefix = "{movi 1,0,0}\n{movi 2,0,0}\n{movi 3,0,0}\n{nop.n 0,0,1}\n".to_string();
    let mut suffix = String::new();
    match i.opcode {
        StS => suffix.push_str("{sabort 0,0,0}\n"),
        LdgAsync | Stg | AmoAdd | AmoCas | AmoSwap | MboxSend => {
            suffix.push_str("{ldg.wait 9,8,0}\n")
        }
        LdgWait => prefix.push_str("{ldg.async 2,0,0}\n"),
        DmaGet | DmaGet2d | DmaPut | DmaCopy | DmaGather | DmaScatter => {
            prefix.push_str("{movi 8,0,16}\n{movi 2,0,2}\n{movi 3,0,16}\n{movi 4,0,8}\n{movi 5,0,8}\n{st.lsd 0,0,0}\n{st.lsd 3,0,0 [0,8]}\n");
            suffix.push_str("{dma.wait 0,0,0}\n");
        }
        DmaWait => prefix.push_str("{movi 2,0,8}\n{dma.get 1,0,2 [0]}\n"),
        Ifetch => {
            prefix.push_str("{movi 8,0,0 [64]}\n{movi 2,0,4}\n");
            suffix.push_str("{dma.wait 0,0,0}\n");
        }
        BrReg => prefix.push_str("{bprep 1,@after}\n{nop.n 0,0,4}\n"),
        BrCloop | BrCtop => prefix.push_str("{movi 1,0,1}\n{lc.set 0,1,0}\n"),
        _ => {}
    }
    if matches!(
        i.opcode,
        ScCfg | ScLdw | ScLdd | ScStw | ScStd | ScFill | ScFlush | ScPin | ScUnpin | ScInv
    ) {
        prefix.push_str("{movi 10,0,0 [64]}\n{movi 11,0,6 [32]}\n");
        if i.opcode != ScCfg {
            prefix.push_str("{sc.cfg 0,10,11}\n{sc.fill 0,1,0 [0]}\n{dma.wait 0,0,0}\n");
        }
        if i.opcode == ScUnpin {
            prefix.push_str("{sc.pin 0,1,0}\n");
        }
        if matches!(i.opcode, ScFill | ScFlush) {
            suffix.push_str("{dma.wait 0,0,0}\n");
        }
    }
    format!(
        "{prefix}{{nop.n 0,0,4}}\nmeasured_instruction:\n{text}\nafter:\n{suffix}{{nop.n 0,0,16}}\n{{halt 0,0,0}}"
    )
}
fn verified_fixture(source: &str) -> Result<InspectedImage, String> {
    let p = MachineProfile::reference();
    let mut words = assembly::assemble(source, Default::default()).map_err(|e| e.to_string())?;
    let handler = source.split_once("handler:\n").map(|(prefix, _)| {
        assembly::assemble(prefix, Default::default())
            .unwrap()
            .len()
    });
    if let Some(pc) = handler {
        words[..3].copy_from_slice(
            &Instruction::new(
                Opcode::Movi,
                0,
                10,
                0,
                (pc & 63) as u8,
                vec![
                    ((pc >> 6) & 0xfffffff) as u32,
                    ((pc >> 34) & 0xfffffff) as u32,
                ],
            )
            .unwrap()
            .encode(true)
            .unwrap(),
        );
    }
    // Structural rejection is evidence of a pending fixture, not a test panic.
    let roots = crate::v1::structure::ProgramStructure::analyze(&[(0, words.clone())], &[0], &p)
        .map_err(|e| e.to_string())?;
    let control = roots.control();
    let deployment=crate::v1::metadata::parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":4096,"bytes":256,"core":0,"kind":"cache","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[8,8,8,8]}"#).unwrap().canonical();
    let make_file = |claims: Option<Json>| {
        fixture::build(&words, None, b"[]", Some(&deployment), |m| {
            if let Some(pc) = handler {
                if let Json::Array(regions) = m.get_mut("regions").unwrap()
                    && let Json::Object(r) = &mut regions[0]
                {
                    r.insert("privilege".into(), Json::Number(1));
                }
                m.insert(
                    "handlers".into(),
                    claims.unwrap_or_else(|| {
                        Json::Array(vec![object(vec![
                            ("pc", Json::Number(pc as u64)),
                            ("resume_contract_digest", string("00".repeat(32))),
                        ])])
                    }),
                );
            }
            for (name, set) in [
                ("calls", &control.calls),
                ("returns", &control.returns),
                ("preparations", &control.preparations),
                ("indirect_targets", &control.indirect),
            ] {
                m.insert(
                    name.into(),
                    Json::Array(set.iter().map(|pc| Json::Number(*pc as u64)).collect()),
                );
            }
            let bitmap: Vec<_> = control
                .return_bitmap(p.code_bytes() as usize / 4)
                .unwrap()
                .iter()
                .flat_map(|n| n.to_le_bytes())
                .collect();
            m.insert(
                "return_bitmap_digest".into(),
                Json::String(crate::v1::metadata::hex(&crate::v1::metadata::sha256(
                    &bitmap,
                ))),
            );
        })
    };
    let mut image = InspectedImage::parse(&make_file(None), &p).map_err(|e| e.to_string())?;
    let options = VerificationOptions {
        max_expansions: 1_000_000,
        max_retained_bytes: 512 * 1024 * 1024,
        ..Default::default()
    };
    if handler.is_some() {
        let derived = analyze_state_model(&AnalysisInputs::new(&image, &p).unwrap(), &options)
            .map_err(|e| e.to_string())?
            .checked
            .resume_contracts
            .metadata();
        image = InspectedImage::parse(&make_file(Some(derived)), &p).map_err(|e| e.to_string())?;
    }
    Ok(image)
}

fn measured(source: &str, target: &Instruction) -> Result<Vec<usize>, String> {
    let p = MachineProfile::reference();
    let image = verified_fixture(source)?;
    let options = VerificationOptions::default();
    analyze_v1(&image, &p, &options).map_err(|e| e.to_string())?;
    let inputs = AnalysisInputs::new(&image, &p).map_err(|e| e.to_string())?;
    let mut b = Budget::new(&options).unwrap();
    let mut names = Names::default();
    let proposed = infer(&inputs, &mut b, &mut names).map_err(|e| e.to_string())?;
    let checked = check(&proposed, &inputs, &mut b, &mut names).map_err(|e| e.to_string())?;
    let mut sites = std::collections::BTreeSet::new();
    for state in checked.joint() {
        let Some(id) = kernel::issuing_context(state, &inputs) else {
            continue;
        };
        let c = &state.contexts[&id];
        let bundle = &inputs.program().bundles()[&c.pc];
        if !bundle.instructions.iter().any(|i| {
            i.encode(true).ok() == target.encode(true).ok()
                && c.bank.registers.predicates[c.bank.p(i.guard) as usize].truth == 2
        }) {
            continue;
        }
        for edge in kernel::successors(state, &inputs, &mut names, b.working_limit)
            .map_err(|e| e.to_string())?
        {
            b.charge(1).map_err(|e| e.to_string())?;
            let next = &edge.state.contexts[&id];
            let labelled = edge.actor == Some(id) && edge.issue_pc == Some(c.pc);
            let special = edge.actor.is_none()
                && (next.pc != c.pc || next.execution != c.execution || edge.resume.is_some());
            if !labelled && !special {
                continue;
            }
            let cancelled = (c.suspended.is_none() && next.suspended.is_some())
                || matches!(next.execution, Execution::DoubleFault);
            if !cancelled || target.opcode == Opcode::Trap {
                sites.insert(c.pc);
            }
        }
    }
    Ok(sites.into_iter().collect())
}
fn string(s: impl Into<String>) -> Json {
    Json::String(s.into())
}
fn object(fields: Vec<(&str, Json)>) -> Json {
    Json::Object(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
}
fn variants(op: Opcode) -> Vec<Instruction> {
    let spec = op.spec();
    let instruction = base(op);
    let mut variants = vec![instruction.clone()];
    for ty in 0..10 {
        for mode in 0..16 {
            if spec.modes[ty] & (1 << mode) != 0 {
                variants.push(
                    Instruction::new(
                        spec.opcode,
                        0,
                        instruction.rd,
                        instruction.ra,
                        instruction.rb,
                        vec![ty as u32 | ((mode as u32) << 16)],
                    )
                    .unwrap(),
                );
            }
        }
    }
    if spec.opcode == Opcode::Vcvt {
        for src in 0..10 {
            for dst in 0..10 {
                variants.push(
                    Instruction::new(spec.opcode, 0, 8, 1, 0, vec![src | (dst << 4)]).unwrap(),
                );
            }
        }
    }
    variants
}

#[test]
fn inventory_reports_active_opcodes_and_retains_every_uncovered_obligation() {
    let mut rows = vec![];
    let (mut covered, mut cases, mut positives) = (0, 0, 0);
    for spec in catalog::OPS {
        eprintln!("Auditing {}", spec.name);
        let variants = variants(spec.opcode);
        let mut outcomes = vec![];
        let mut any = false;
        for variant in variants {
            cases += 1;
            let source = program(&variant);
            let outcome = measured(&source, &variant);
            let (active, sites, reason) = match outcome {
                Ok(sites) if !sites.is_empty() => (true, sites, String::new()),
                Ok(_) => (
                    false,
                    vec![],
                    "no active non-cancelled checked issue".into(),
                ),
                Err(e) => (false, vec![], e),
            };
            any |= active;
            positives += usize::from(active);
            outcomes.push(object(vec![
                (
                    "encoded_words",
                    Json::Array(
                        variant
                            .encode(true)
                            .unwrap()
                            .iter()
                            .map(|w| Json::Number(*w as u64))
                            .collect(),
                    ),
                ),
                ("descriptor", string(format!("{:?}", variant.descriptor))),
                ("active_non_cancelled", Json::Bool(active)),
                (
                    "checked_sites",
                    Json::Array(sites.iter().map(|pc| Json::Number(*pc as u64)).collect()),
                ),
                ("pending_reason", string(reason)),
                ("source", string(source)),
            ]));
        }
        covered += usize::from(any);
        rows.push(object(vec![("opcode",string(spec.name)),("enforcement",string("src/v1/verify/transfer.rs; memory.rs; faults.rs; kernel.rs")),("independent_checking",string("src/v1/verify/checker: initialization, inclusion, successor coverage and resources")),("positive_cases",Json::Array(outcomes)),("effect_and_adversarial_audit",string("pending: active issue is not complete effect coverage")),("conservative_limits",string("builtin domain and explicit budgets; failed fixture remains uncovered")),("complete",Json::Bool(false))]));
    }
    assert_eq!(rows.len(), 163);

    let report = object(vec![
        (
            "scope",
            string("measured opcode inventory; not final acceptance"),
        ),
        (
            "catalog_sha256",
            string(crate::v1::metadata::hex(&catalog::CATALOG_SHA256)),
        ),
        ("opcodes", Json::Number(163)),
        ("active_opcodes", Json::Number(covered as u64)),
        ("cases", Json::Number(cases)),
        ("active_cases", Json::Number(positives as u64)),
        ("full_verifier_complete", Json::Bool(false)),
        ("rows", Json::Array(rows)),
    ]);
    std::fs::create_dir_all("build").unwrap();
    std::fs::write("build/v1-opcode-inventory.json", report.canonical()).unwrap();
    assert_eq!(covered, 163, "opcode lacks active non-cancelled evidence");
    assert_eq!(
        positives, cases as usize,
        "candidate lacks active non-cancelled evidence"
    );
    println!(
        "V1_OPCODE_INVENTORY opcodes=163 active_opcodes={covered} cases={cases} active_cases={positives} final_gate=false"
    );
}
#[test]
fn false_guards_and_cancelled_bundles_do_not_supply_active_evidence() {
    let positive = Instruction::new(Opcode::Add, 0, 8, 1, 2, vec![]).unwrap();
    assert!(!measured(&program(&positive), &positive).unwrap().is_empty());
    let mut target = Instruction::new(Opcode::Add, 2, 8, 1, 2, vec![]).unwrap();
    assert!(measured(&program(&target), &target).unwrap().is_empty());
    target = Instruction::new(Opcode::LdLsd, 0, 8, 1, 0, vec![]).unwrap();
    let source = program(&target).replace("{movi 1,0,0}", "{movi 1,0,1}");
    assert!(measured(&source, &target).unwrap().is_empty());
}

#[test]
fn resource_and_control_fixture_probe() {
    let names = [
        "st.s",
        "ldg.async",
        "ldg.wait",
        "dma.get",
        "dma.get2d",
        "dma.put",
        "dma.copy",
        "dma.gather",
        "dma.scatter",
        "dma.wait",
        "stg",
        "amo.add",
        "amo.cas",
        "amo.swap",
        "ifetch",
        "mbox.send",
        "sc.cfg",
        "sc.ldw",
        "sc.ldd",
        "sc.stw",
        "sc.std",
        "sc.fill",
        "sc.pin",
        "sc.unpin",
        "sc.flush",
        "sc.inv",
        "tag.cancel",
        "br.ret",
        "br.reg",
        "br.cloop",
        "br.ctop",
        "eret",
    ];
    let mut covered = 0;
    for name in names {
        let i = base(Opcode::named(name).unwrap());
        match measured(&program(&i), &i) {
            Ok(sites) if !sites.is_empty() => {
                covered += 1;
                eprintln!("Probe accepted {name}");
            }
            other => eprintln!("Probe pending {name}: {other:?}"),
        }
    }
    assert_eq!(
        covered,
        names.len(),
        "resource/control fixture missing active evidence"
    );
}

#[test]
fn functional_gate_runs_encoded_opcode_and_mode_inventory() {
    use crate::v1::{
        diagnostic::Cause,
        execution::{
            EventKind, ExecutionBackend, ExecutionBinding, ExternalEvent, RequestOutcome, TraceKind,
        },
        functional::Functional,
        install::{InstallationBackend, Installer},
    };
    let profile = MachineProfile::reference();
    let mut active_opcodes = 0;
    let mut cases = 0;
    for spec in catalog::OPS {
        let variants = variants(spec.opcode);
        for target in variants {
            let mut code = program(&target);
            // Give receive a real FIFO entry. Keep the byte-identical target.
            if spec.opcode == Opcode::MboxRecv {
                code.insert_str(0, "{mbox.send 0,0,0}\n{ldg.wait 9,0,0}\n");
            }
            let image = verified_fixture(&code)
                .unwrap_or_else(|err| panic!("{}: {err}\n{code}", spec.name));
            let target = target.encode(true).unwrap();
            let (prefix, _) = code.split_once("measured_instruction:\n").unwrap();
            // These assembly fixtures use one bundle per line. Assert the
            // identified bundle has exactly the intended bytes, even when a
            // setup or teardown instruction shares the opcode and operands.
            let ordinal = prefix.lines().filter(|s| s.starts_with('{')).count();
            let (&target_pc, bundle) = image.structure().bundles().iter().nth(ordinal).unwrap();
            assert_eq!(bundle.instructions.len(), 1, "{code}");
            assert_eq!(
                bundle.instructions[0].encode(true).unwrap(),
                target,
                "{code}"
            );
            let input = AnalysisInputs::new(&image, &profile).unwrap();
            let approval = verify_v1(&input, &Default::default())
                .unwrap_or_else(|err| panic!("{}: {err}\n{code}", spec.name));
            let mut loader = Installer::new(Functional::default()).unwrap();
            let installed = loader.activate(approval).unwrap();
            let binding = ExecutionBinding::installed(&installed);
            let revision = loader.backend().installation_boundary().revision;
            loader
                .backend_mut()
                .initialize_scenario(binding, revision, &[])
                .unwrap();
            let mut found = false;
            let mut finished = false;
            for cycle in 0..120 {
                let slots = loader.backend().response_slots(binding, cycle).unwrap();
                if let Some(s) = slots
                    .iter()
                    .filter(|s| s.earliest <= cycle)
                    .min_by_key(|s| s.key.sequence)
                {
                    let remaining = s.maximum_confirmed - s.minimum_confirmed;
                    let kind = if s.chunk_limit != 0 && remaining > s.chunk_limit {
                        EventKind::Progress {
                            request: s.key,
                            confirmed: s.minimum_confirmed + s.chunk_limit,
                        }
                    } else {
                        let outcome = if spec.opcode == Opcode::TagCancel {
                            RequestOutcome::Error { confirmed: 0 }
                        } else {
                            RequestOutcome::Success(vec![])
                        };
                        EventKind::Response {
                            request: s.key,
                            outcome,
                        }
                    };
                    let revision = loader.backend().installation_boundary().revision;
                    loader
                        .backend_mut()
                        .apply_external(binding, revision, cycle, &[ExternalEvent { cycle, kind }])
                        .unwrap_or_else(|err| {
                            panic!("{} at cycle {cycle}: {err}\n{code}", spec.name)
                        });
                }
                let boundary = loader.backend_mut().step(&installed).unwrap();
                for entry in boundary.trace {
                    match entry.event {
                        TraceKind::Issue { pc } if pc == target_pc => found = true,
                        TraceKind::Fault(f)
                            if spec.opcode == Opcode::Trap
                                && f.cause == Cause::Trap
                                && f.pc == target_pc =>
                        {
                            found = true
                        }
                        _ => {}
                    }
                }
                if found && spec.opcode == Opcode::Eret {
                    // This fixture retries an explicit trap. A separately
                    // checked alternate is exercised in integration tests.
                    finished = true;
                    break;
                }
                if let Some(stop) = boundary.stop {
                    assert!(
                        matches!(stop, crate::v1::execution::ExecutionStop::Halted)
                            || spec.opcode == Opcode::Trap && found,
                        "{}: {stop:?}\n{code}",
                        spec.name
                    );
                    finished = true;
                    break;
                }
            }
            assert!(
                finished,
                "{} exceeded the fixture cycle limit\n{code}",
                spec.name
            );
            assert!(found, "{} never executed {:?}\n{code}", spec.name, target);
            cases += 1;
        }
        active_opcodes += 1;
    }
    assert_eq!(active_opcodes, catalog::OPS.len());
    assert_eq!(cases, 535);
    println!("V1_FUNCTIONAL_INVENTORY opcodes={active_opcodes} cases={cases}");
}

// The measured memory/control programs use unmapped registers, resident
// cache lines, and an initial LC of one for taken counted branches.
// Expected cycles here come from the architectural latencies.
fn fixed_memory_and_control_results(i: &Instruction) -> Option<Vec<(crate::v1::Register, u128)>> {
    use crate::v1::{Bank, Register};
    use Opcode::*;
    let dest = |bank, index, cycles| (Register::new(bank, index), cycles);
    Some(match i.opcode {
        LdLsd | LdLsw | LdLswU | LdLsh | LdLshU | LdLsb | LdLsbU | LdS | LdA | LdSa | LdC => {
            vec![dest(Bank::Scalar, i.rd, 3)]
        }
        Vld => vec![dest(Bank::Vector, i.rd, 3)],
        Vgather => vec![dest(Bank::Vector, i.rd, 5)],
        ScLdw | ScLdd => vec![dest(Bank::Predicate, i.rb, 4), dest(Bank::Scalar, i.rd, 4)],
        ScStw | ScStd => vec![dest(Bank::Predicate, i.rb, 4)],
        Bget | LcGet | MovSr => vec![dest(Bank::Scalar, i.rd, 1)],
        Bset | Bprep => vec![dest(Bank::Branch, i.rd, 1)],
        BrCall => vec![dest(Bank::Branch, 0, 1)],
        LcSet | BrCloop => vec![dest(Bank::Lc, 0, 1)],
        BrCtop => vec![
            dest(Bank::Lc, 0, 1),
            dest(Bank::Rrb, 0, 1),
            dest(Bank::Predicate, 15, 1),
        ],
        LoopSet => [
            dest(Bank::Lc, 0, 1),
            dest(Bank::Ec, 0, 1),
            dest(Bank::Rrb, 0, 1),
        ]
        .into_iter()
        .chain((8..16).map(|p| dest(Bank::Predicate, p, 1)))
        .collect(),
        MovRs if (8..=15).contains(&i.rd) => vec![dest(Bank::Branch, i.rd - 8, 1)],
        _ => return None,
    })
}

#[test]
fn cycle_increment_runs_installed_opcode_variants() {
    use crate::v1::{
        cycle::CycleSimulator,
        diagnostic::Cause,
        execution::{
            EventKind, ExecutionBackend, ExecutionBinding, ExecutionStop, ExternalEvent,
            RequestOutcome, TraceKind,
        },
        functional::Functional,
        install::{InstallationBackend, Installer},
    };
    let profile = MachineProfile::reference();
    let mut opcodes = 0;
    let mut cases = 0;
    let mut timed_cases = 0;
    for spec in catalog::OPS {
        for target in variants(spec.opcode) {
            let mut source = program(&target);
            if spec.opcode == Opcode::MboxRecv {
                source.insert_str(0, "{mbox.send 0,0,0}\n{ldg.wait 9,0,0}\n");
            }
            let image = verified_fixture(&source)
                .unwrap_or_else(|err| panic!("{}: {err}\n{source}", spec.name));
            let (prefix, _) = source.split_once("measured_instruction:\n").unwrap();
            let n = prefix.lines().filter(|s| s.starts_with('{')).count();
            let (&pc, bundle) = image.structure().bundles().iter().nth(n).unwrap();
            assert_eq!(bundle.instructions.len(), 1);
            assert_eq!(
                bundle.instructions[0].encode(true).unwrap(),
                target.encode(true).unwrap()
            );
            let approval = verify_v1(
                &AnalysisInputs::new(&image, &profile).unwrap(),
                &Default::default(),
            )
            .unwrap();
            let mut loader = Installer::new(CycleSimulator::default()).unwrap();
            let installed = loader.activate(approval.clone()).unwrap();
            let mut oracle = Installer::new(Functional::default()).unwrap();
            let oracle_image = oracle.activate(approval).unwrap();
            let binding = ExecutionBinding::installed(&installed);
            let revision = loader.backend().installation_boundary().revision;
            loader
                .backend_mut()
                .initialize_scenario(binding, revision, &[])
                .unwrap();
            let revision = oracle.backend().installation_boundary().revision;
            oracle
                .backend_mut()
                .initialize_scenario(binding, revision, &[])
                .unwrap();
            let mut issued = false;
            let mut first_issue = None;
            let expected_results = fixed_memory_and_control_results(&target);
            let last_delivery = expected_results
                .as_ref()
                .and_then(|results| results.iter().map(|r| r.1).max());
            let mut results = Vec::new();
            let mut terminal = None;
            for cycle in 0..120 {
                if let Some(slot) = loader
                    .backend()
                    .response_slots(binding, cycle)
                    .unwrap()
                    .into_iter()
                    .filter(|s| s.earliest <= cycle)
                    .min_by_key(|s| s.key.sequence)
                {
                    let kind = if slot.chunk_limit > 0
                        && slot.maximum_confirmed - slot.minimum_confirmed > slot.chunk_limit
                    {
                        EventKind::Progress {
                            request: slot.key,
                            confirmed: slot.minimum_confirmed + slot.chunk_limit,
                        }
                    } else {
                        EventKind::Response {
                            request: slot.key,
                            outcome: if spec.opcode == Opcode::TagCancel {
                                RequestOutcome::Error { confirmed: 0 }
                            } else {
                                RequestOutcome::Success(vec![])
                            },
                        }
                    };
                    let events = [ExternalEvent { cycle, kind }];
                    let revision = loader.backend().installation_boundary().revision;
                    let expected_revision = oracle.backend().installation_boundary().revision;
                    loader
                        .backend_mut()
                        .apply_external(binding, revision, cycle, &events)
                        .unwrap_or_else(|err| {
                            panic!("{} boundary {cycle}: {err}\n{source}", spec.name)
                        });
                    oracle
                        .backend_mut()
                        .apply_external(binding, expected_revision, cycle, &events)
                        .unwrap_or_else(|err| {
                            panic!("functional {} boundary {cycle}: {err}\n{source}", spec.name)
                        });
                }
                let mut boundary = loader.backend_mut().step(&installed).unwrap();
                let mut expected = oracle.backend_mut().step(&oracle_image).unwrap();
                for trace in [&mut boundary.trace, &mut expected.trace] {
                    for record in trace {
                        if let TraceKind::Fault(fault) = &mut record.event {
                            fault.message.clear();
                        }
                    }
                }
                assert_eq!(
                    boundary.trace, expected.trace,
                    "{} boundary {cycle}\n{source}",
                    spec.name
                );
                issued |= boundary
                    .trace
                    .iter()
                    .any(|r| matches!(r.event, TraceKind::Issue { pc: at } if at == pc));
                for record in &boundary.trace {
                    match &record.event {
                        TraceKind::Issue { pc: at } if *at == pc && first_issue.is_none() => {
                            first_issue = Some(record.cycle)
                        }
                        TraceKind::Writeback(w) => {
                            if let Some((first, last)) = first_issue.zip(last_delivery)
                                && record.cycle <= first + last
                            {
                                results.push((w.destination, record.cycle - first));
                            }
                        }
                        _ => {}
                    }
                }
                if spec.opcode == Opcode::Eret && issued {
                    // This fixture retries a deliberate trap. The alternate
                    // return regression separately checks resumed execution.
                    assert!(boundary.stop.is_none());
                    break;
                }
                let stop_key = |stop| match stop {
                    Some(ExecutionStop::Architectural(mut f)) => {
                        f.message.clear();
                        Some(ExecutionStop::Architectural(f))
                    }
                    other => other,
                };
                assert_eq!(
                    stop_key(boundary.stop.clone()),
                    stop_key(expected.stop),
                    "{} boundary {cycle}",
                    spec.name
                );
                if boundary.stop.is_some() {
                    terminal = boundary.stop;
                    if terminal == Some(ExecutionStop::Halted) && spec.opcode != Opcode::TagCancel {
                        let actual = loader.backend().snapshot(&installed).unwrap();
                        let baseline = oracle.backend().snapshot(&oracle_image).unwrap();
                        assert_eq!(
                            actual.contexts, baseline.contexts,
                            "{} final contexts",
                            spec.name
                        );
                        assert_eq!(
                            actual.cores, baseline.cores,
                            "{} final core state",
                            spec.name
                        );
                        assert!(
                            actual.memory == baseline.memory,
                            "{} final memory",
                            spec.name
                        );
                        assert_eq!(actual.mailboxes, baseline.mailboxes);
                        assert_eq!(actual.ownership, baseline.ownership);
                    }
                    break;
                }
            }
            if let Some(mut expected) = expected_results {
                expected.sort_unstable();
                results.sort_unstable();
                assert_eq!(results, expected, "fixed destinations for {}", spec.name);
                timed_cases += 1;
            }
            if spec.opcode == Opcode::Eret {
                assert!(
                    issued && terminal.is_none(),
                    "eret never reached an authorized return"
                );
            } else if spec.opcode == Opcode::Trap {
                assert!(
                    matches!(terminal, Some(ExecutionStop::Architectural(f)) if f.cause == Cause::Trap && f.pc == pc)
                );
            } else {
                assert_eq!(
                    terminal,
                    Some(ExecutionStop::Halted),
                    "{}\n{source}",
                    spec.name
                );
                assert!(issued, "{} missed the active opcode\n{source}", spec.name);
            }
            cases += 1;
        }
        opcodes += 1;
    }
    assert_eq!((opcodes, cases), (163, 535));
    assert!(timed_cases >= 25);
    println!("V1_CYCLE_INCREMENT opcodes={opcodes} cases={cases}");
    println!("V1_CYCLE_MEMORY_CONTROL_TIMING cases={timed_cases}");
}
