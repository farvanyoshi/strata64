#[allow(dead_code)]
#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::differential::{assert_snapshot, assert_trace};
use std::{
    fmt::Write as _,
    fs,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
use strata64::{
    Result,
    v1::{
        Opcode, assembly,
        cycle::CycleSimulator,
        deployment::{ContextId, Deployment},
        diagnostic::{TagIdentity, TagKind},
        execution::{
            AddressSpace, EventKind, ExecutionBackend, ExecutionBinding, ExecutionStop,
            ExternalEvent, MemoryBytes, Replay, RequestKey, RequestOutcome, Scenario, Snapshot,
            TraceKind, TraceRecord,
        },
        functional::Functional,
        image::{InspectedImage, Overlay},
        image_writer::{ImageSegment, ImageSpec, SegmentContents},
        install::{
            ContextStop, Continuations, InstallationBoundary, InstalledDeployment,
            InstalledIdentity, Installer, StageId,
        },
        metadata::{Json, parse_json, sha256},
        profile::MachineProfile,
        rtl_scalar::{
            CODE_WORDS, FetchProfile, LOCAL_BYTES, ScalarFetchImage,
            activation::{
                ActivationTransport, FetchedActivation, FetchedBoundary, StageBeat,
                StageObservation, StageTransfer, StagedAppend,
            },
        },
        verify::{VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
    },
};

const CONTEXT: ContextId = ContextId { core: 0, thread: 0 };
const BOOT: &str = "{movi 1,0,28; movi 2,0,40 [0]}
    {ifetch 1,0,2 [0]}
    {dma.wait 0,0,0}
    {halt 0,0,0}";
const APPEND: &str = "{halt 0,0,0}
    {br.call @leaf}
    {halt 0,0,0}
    leaf:
    {movi 8,0,9}
    {br.ret 0,0,0}
    {halt 0,0,0}
    {halt 0,0,0}
    {halt 0,0,0}
    {halt 0,0,0}
    {halt 0,0,0}";
const PREFIX: usize = 7;
const ENTRY: usize = 8;

fn checked(image: &InspectedImage, profile: &MachineProfile) -> VerifiedDeployment {
    verify_v1(
        &AnalysisInputs::new(image, profile).unwrap(),
        &Default::default(),
    )
    .unwrap()
}

fn images() -> (VerifiedDeployment, VerifiedDeployment, Vec<u8>) {
    let profile = MachineProfile::reference();
    let boot = InspectedImage::parse(&fetched::executable(BOOT, &profile), &profile).unwrap();
    let old_words = assembly::assemble(BOOT, profile.bundle_limits()).unwrap();
    assert_eq!(old_words.len(), PREFIX);
    let new_words = assembly::assemble(APPEND, profile.bundle_limits()).unwrap();
    let staged: Vec<_> = new_words
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    assert_eq!(staged.len(), 40);
    let Json::Object(mut fields) = parse_json(boot.deployment().bytes()).unwrap() else {
        panic!("expected deployment metadata object");
    };
    let Json::Array(entries) = fields.get_mut("contexts").unwrap() else {
        panic!("expected contexts");
    };
    let Json::Object(entry) = &mut entries[0] else {
        panic!("expected one context");
    };
    entry.insert("entry".into(), Json::Number(ENTRY as u64));
    let deployment = Deployment::parse(&Json::Object(fields).canonical(), &profile).unwrap();
    let image = ImageSpec {
        entry: ENTRY,
        core: None,
        segments: &[
            ImageSegment {
                id: 0,
                base: 0,
                supervisor: false,
                contents: SegmentContents::Code(old_words),
            },
            ImageSegment {
                id: 1,
                base: PREFIX as u64,
                supervisor: false,
                contents: SegmentContents::Code(new_words),
            },
        ],
        handlers: &[],
        overlays: &[Overlay {
            region_id: 1,
            global_source: 0,
            byte_count: staged.len() as u64,
            digest: sha256(&staged),
            entry_targets: [ENTRY].into(),
        }],
        deployment: &deployment,
        proofs: boot.proof_inputs(),
    }
    .emit(&profile)
    .unwrap();
    let candidate = InspectedImage::parse(&image, &profile).unwrap();
    (
        checked(&boot, &profile),
        checked(&candidate, &profile),
        staged,
    )
}

fn records<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    text.lines()
        .filter_map(move |line| line.strip_prefix(name)?.strip_prefix(' '))
}

fn one<'a>(text: &'a str, name: &str) -> &'a str {
    let mut lines = text
        .lines()
        .filter_map(|line| line.strip_prefix(name)?.strip_prefix(' '));
    let record = lines
        .next()
        .unwrap_or_else(|| panic!("missing {name}: {text}"));
    assert!(lines.next().is_none(), "duplicate {name}");
    record
}

fn decimal<const N: usize>(record: &str) -> [u128; N] {
    record
        .split_ascii_whitespace()
        .map(|part| part.parse().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

fn io<T>(result: std::io::Result<T>) -> Result<T> {
    result.map_err(|error| error.to_string())
}

struct Vvp {
    child: Child,
    input: BufWriter<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Vvp {
    fn spawn(work: &std::path::Path, bench: &std::path::Path) -> Result<Self> {
        let mut child = io(Command::new("vvp")
            .current_dir(work)
            .arg(bench)
            .args([
                "+native",
                "+all_memory",
                "+dma_events",
                "+append_image",
                "+checked_append_io",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn())?;
        let input = BufWriter::new(child.stdin.take().unwrap());
        let output = BufReader::new(child.stdout.take().unwrap());
        Ok(Self {
            child,
            input,
            output,
        })
    }

    fn through(&mut self, marker: &str) -> Result<String> {
        let mut text = String::new();
        loop {
            let before = text.len();
            if io(self.output.read_line(&mut text))? == 0 {
                return Err(format!("RTL stopped before {marker}: {text}"));
            }
            if text[before..].starts_with(marker) {
                return Ok(text);
            }
        }
    }

    fn finish(&mut self) -> Result<String> {
        let mut text = String::new();
        io(self.output.read_to_string(&mut text))?;
        if !io(self.child.wait())?.success() {
            return Err(format!("RTL exited after checked append: {text}"));
        }
        Ok(text)
    }
}

impl Drop for Vvp {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

struct RtlTransport {
    work: PathBuf,
    bench: PathBuf,
    boundary: FetchedBoundary,
    process: Option<Vvp>,
    initial: String,
    stopped_cycle: Option<u128>,
    readback: Option<(StageTransfer, Vec<u8>)>,
}

impl RtlTransport {
    fn new(work: PathBuf, bench: PathBuf) -> Self {
        Self {
            work,
            bench,
            process: None,
            initial: String::new(),
            stopped_cycle: None,
            readback: None,
            boundary: FetchedBoundary {
                installation: InstallationBoundary {
                    revision: 0,
                    last_epoch: 0,
                    current: None,
                    contexts: vec![],
                    shared_work_pending: false,
                },
                executable_words: 0,
                entry_pc: 0,
                local_reset_ready: false,
            },
        }
    }

    fn paused(&mut self, boot: &VerifiedDeployment) -> (String, StageTransfer) {
        let mut trace = std::mem::take(&mut self.initial);
        trace.push_str(
            &self
                .process
                .as_mut()
                .unwrap()
                .through("APPEND_READY ")
                .unwrap(),
        );
        let [epoch, stop_cycle, limit] = decimal(one(&trace, "APPEND_READY"));
        assert_eq!(epoch, self.boundary.installation.last_epoch);
        assert_eq!(limit, u128::from(self.boundary.executable_words));
        let (_, transfer) = stage_header(&trace, epoch);
        let mut bytes = vec![];
        for line in records(&trace, "APPEND_READBACK") {
            let (address, word) = line.trim().split_once(' ').unwrap();
            assert_eq!(
                address.parse::<u64>().unwrap(),
                transfer.destination + bytes.len() as u64
            );
            bytes.extend(u32::from_str_radix(word.trim(), 16).unwrap().to_le_bytes());
        }
        assert_eq!(bytes.len() as u64, transfer.bytes);
        assert!(records(&trace, "STORE").next().is_none());
        assert!(records(&trace, "VSTORE").next().is_none());
        assert!(records(&trace, "DMA_SLICE").next().is_none());
        let program = boot.images()[0].image().structure();
        let calls = issues(&trace).iter().any(|&(_, pc)| {
            program.bundles()[&pc]
                .instructions
                .iter()
                .any(|instruction| instruction.opcode == Opcode::BrCall)
        });
        let stop = &mut self.boundary.installation.contexts[0];
        stop.stopped = true;
        if calls {
            stop.continuations = Continuations::Unknown;
        }
        self.boundary.local_reset_ready = true;
        self.boundary.installation.revision += 1;
        self.stopped_cycle = Some(stop_cycle);
        self.readback = Some((transfer, bytes));
        (trace, transfer)
    }

    fn launch(&mut self, identity: InstalledIdentity, entry_pc: u32, executable_words: u32) {
        self.boundary = FetchedBoundary {
            installation: InstallationBoundary {
                revision: self.boundary.installation.revision + 1,
                last_epoch: identity.epoch,
                current: Some(identity),
                contexts: vec![ContextStop {
                    context: CONTEXT,
                    stopped: false,
                    pending_writes: false,
                    live_requests: false,
                    live_leases: false,
                    open_store_epoch: false,
                    committing: false,
                    active_cache_work: false,
                    dirty_cache: false,
                    suspended_pc: None,
                    waiting: false,
                    remaining_delay: 0,
                    continuations: Continuations::Empty,
                }],
                shared_work_pending: false,
            },
            executable_words,
            entry_pc,
            local_reset_ready: false,
        };
        self.stopped_cycle = None;
        self.readback = None;
    }
}

impl ActivationTransport for RtlTransport {
    fn boundary(&self) -> FetchedBoundary {
        self.boundary.clone()
    }

    fn read_staged(&self, expected: &FetchedBoundary, transfer: StageTransfer) -> Result<Vec<u8>> {
        if &self.boundary != expected {
            return Err("RTL moved before stage readback".into());
        }
        let (observed, bytes) = self
            .readback
            .as_ref()
            .ok_or("no stopped RTL stage readback")?;
        if transfer != *observed {
            return Err("RTL stage readback belongs to a different consumed transfer".into());
        }
        Ok(bytes.clone())
    }

    fn boot(
        &mut self,
        expected: &FetchedBoundary,
        next: InstalledIdentity,
        image: &ScalarFetchImage,
    ) -> Result<()> {
        if &self.boundary != expected || self.process.is_some() || next.epoch != 1 {
            return Err("RTL fixture requires a vacant initial boot".into());
        }
        let inputs = self.work.join("build");
        for (name, words) in [
            ("core.hex", image.words()),
            ("core.targets.hex", image.return_permissions()),
        ] {
            let text = words.iter().fold(String::new(), |mut text, word| {
                writeln!(text, "{word:08x}").unwrap();
                text
            });
            io(fs::write(inputs.join(name), text))?;
        }
        let wait = image
            .async_timing()
            .ok_or("ifetch wait timing is missing")?;
        io(fs::write(
            inputs.join("core.wait.hex"),
            format!(
                "{:x} {:x} {:x} {:x}\n",
                u8::from(wait.timed),
                wait.read_cycles,
                wait.dma_cycles,
                wait.fence_cycles,
            ),
        ))?;
        let mut process = Vvp::spawn(&self.work, &self.bench)?;
        let boot = process.through("ISSUE ")?;
        if decimal::<2>(one(&boot, "ISSUE")) != [1, 0] {
            return Err(format!("RTL did not start at the resident entry: {boot}"));
        }
        self.process = Some(process);
        self.initial = boot;
        self.launch(next, image.entry() as u32, image.words().len() as u32);
        Ok(())
    }

    fn append(&mut self, update: &StagedAppend) -> Result<()> {
        if &self.boundary != update.expected() {
            return Err("stale RTL activation boundary".into());
        }
        let stop_cycle = self.stopped_cycle.ok_or("RTL has not stopped for append")?;
        let permit = self
            .boundary
            .installation
            .current
            .ok_or("RTL epoch absent")?;
        let process = self.process.as_mut().ok_or("RTL transport is closed")?;
        io(writeln!(
            process.input,
            "{:x} {:x} {stop_cycle:x} {:x} {:x} {:x}",
            permit.epoch,
            update.next().epoch,
            self.boundary.executable_words,
            update.entry_pc(),
            update.executable_words()
        ))?;
        let (words, tail) = update.bytes().as_chunks::<4>();
        assert!(tail.is_empty());
        for word in words {
            io(writeln!(process.input, "{:08x}", u32::from_le_bytes(*word)))?;
        }
        assert_eq!(update.return_bitmap().len(), CODE_WORDS / 32);
        for word in update.return_bitmap() {
            io(writeln!(process.input, "{word:08x}"))?;
        }
        io(process.input.flush())?;
        let trace = process.through("APPEND_ACTIVATED ")?;
        if records(&trace, "ISSUE").next().is_some()
            || decimal::<3>(one(&trace, "APPEND_ACTIVATED"))
                != [update.next().epoch, u128::from(update.entry_pc()), 1]
        {
            return Err(format!(
                "RTL append did not commit at its verified entry: {trace}"
            ));
        }
        self.launch(update.next(), update.entry_pc(), update.executable_words());
        Ok(())
    }
}

fn stage_header(trace: &str, epoch: u128) -> (u128, StageTransfer) {
    let [cycle, tag, generation, source, destination, bytes] =
        decimal(one(trace, "IFETCH_PUBLISH"));
    (
        cycle,
        StageTransfer {
            epoch,
            id: StageId {
                owner: CONTEXT,
                tag: tag.try_into().unwrap(),
                generation,
            },
            global_source: source.try_into().unwrap(),
            destination: destination.try_into().unwrap(),
            bytes: bytes.try_into().unwrap(),
        },
    )
}

fn observe(loader: &mut FetchedActivation<RtlTransport>, trace: &str, transfer: StageTransfer) {
    let [
        cycle,
        _pc,
        tag,
        generation,
        sequence,
        source,
        destination,
        extent,
        enabled,
    ] = decimal(one(trace, "DMA_REQUEST"));
    assert_eq!([cycle, tag, generation], decimal(one(trace, "DMA_IFETCH")));
    assert_eq!(
        (tag, generation, sequence, enabled),
        (u128::from(transfer.id.tag), transfer.id.generation, 1, 1)
    );
    assert_eq!(
        (source, destination, extent),
        (
            u128::from(transfer.global_source),
            u128::from(transfer.destination),
            u128::from(transfer.bytes)
        )
    );
    loader
        .observe_staging(StageObservation {
            cycle,
            beat: None,
            published: None,
            issued: Some(transfer),
        })
        .unwrap();
    let (published, _) = stage_header(trace, transfer.epoch);
    let mut on_publish = false;
    for line in records(trace, "IFETCH_BEAT") {
        let mut parts = line.split_ascii_whitespace();
        let cycle = parts.next().unwrap().parse().unwrap();
        let destination = parts.next().unwrap().parse().unwrap();
        let count = parts.next().unwrap().parse::<usize>().unwrap();
        let data = parts.next().unwrap().as_bytes();
        assert_eq!(data.len(), 64);
        let bytes = data
            .as_chunks::<2>()
            .0
            .iter()
            .rev()
            .take(count)
            .map(|byte| u8::from_str_radix(std::str::from_utf8(byte).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        on_publish = cycle == published;
        loader
            .observe_staging(StageObservation {
                cycle,
                beat: Some(StageBeat {
                    transfer,
                    destination,
                    bytes: &bytes,
                }),
                published: on_publish.then_some(transfer),
                issued: None,
            })
            .unwrap();
    }
    assert!(
        on_publish,
        "final stage beat and consuming wait must share this fixture's publication edge"
    );
}

fn run_reference<B: Default + ExecutionBackend>(
    boot: &VerifiedDeployment,
    candidate: &VerifiedDeployment,
    bytes: &[u8],
    mut step: impl FnMut(
        &mut B,
        &InstalledDeployment,
        &mut Replay<'_>,
    ) -> (Option<ExecutionStop>, Vec<TraceRecord>),
) -> [(Snapshot, Vec<TraceRecord>); 2] {
    let mut loader = Installer::new(B::default()).unwrap();
    let image = loader.activate(boot.clone()).unwrap();
    let stage = StageId {
        owner: CONTEXT,
        tag: 0,
        generation: 1,
    };
    let tag = TagIdentity {
        bank: TagKind::Dma,
        index: stage.tag,
        generation: stage.generation,
    };
    let (scenario_memory, events) = (
        vec![MemoryBytes {
            space: AddressSpace::Dram,
            base: 0,
            bytes: bytes.to_vec(),
        }],
        vec![ExternalEvent {
            cycle: 4,
            kind: EventKind::Response {
                request: RequestKey {
                    context: CONTEXT,
                    tag,
                    sequence: 1,
                },
                outcome: RequestOutcome::Success(vec![]),
            },
        }],
    );
    let mut run =
        |loader: &mut Installer<B>, image: &InstalledDeployment, initial_memory, events| {
            let scenario = Scenario {
                binding: ExecutionBinding::installed(image),
                initial_memory,
                events,
            };
            let mut replay = Replay::new(&scenario, image).unwrap();
            replay.start(loader.backend_mut()).unwrap();
            let mut trace = vec![];
            for _ in 0..32 {
                let (stop, boundary) = step(loader.backend_mut(), image, &mut replay);
                trace.extend(boundary);
                if let Some(stop) = stop {
                    assert_eq!(stop, ExecutionStop::Halted);
                    replay.finish().unwrap();
                    let checkpoint = replay.checkpoint(loader.backend()).unwrap();
                    return (checkpoint.snapshot().clone(), trace);
                }
            }
            panic!("reference fixture did not stop");
        };
    let before = run(&mut loader, &image, scenario_memory, events);
    assert_eq!(
        loader.backend().staged_code(stage).unwrap().bytes.as_ref(),
        bytes
    );
    let installed = loader.activate_staged(candidate.clone(), &[stage]).unwrap();
    assert!(image.check_current(Some(installed.identity())).is_err());
    let after = run(&mut loader, &installed, vec![], vec![]);
    [before, after]
}

fn issues(trace: &str) -> Vec<(u128, usize)> {
    records(trace, "ISSUE")
        .map(|line| {
            let [cycle, pc] = decimal(line);
            (cycle, pc as usize)
        })
        .collect()
}

fn compare_issues(trace: &str, reference: &[TraceRecord]) {
    let expected = reference
        .iter()
        .filter_map(|record| match record.event {
            TraceKind::Issue { pc } => Some((record.cycle, pc)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(issues(trace), expected);
}

fn values(trace: &str, key: &str) -> Vec<u64> {
    records(trace, key)
        .enumerate()
        .map(|(offset, line)| {
            let [index, value] = decimal(line);
            assert_eq!(index, offset as u128, "{key}");
            value as u64
        })
        .collect()
}

#[test]
fn fetched_rtl_appends_a_consumed_verified_suffix_and_runs_the_new_return_map() {
    let (boot, candidate, staged) = images();
    let (work, bench) =
        fetched::build_configured_bench(FetchProfile::InstructionStaging, "-append", true);
    let mut fabric = String::new();
    for (index, word) in staged.as_chunks::<8>().0.iter().enumerate() {
        writeln!(fabric, "{:x} {:016x}", index * 8, u64::from_le_bytes(*word)).unwrap();
    }
    fs::write(work.join("build/core.fabric.hex"), fabric).unwrap();
    let mut dma = String::new();
    for (index, beat) in staged.chunks(32).enumerate() {
        let mut data = [0; 32];
        data[..beat.len()].copy_from_slice(beat);
        let hex: String = data
            .iter()
            .rev()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let last = u8::from(index == 1);
        writeln!(
            dma,
            "{:x} 1 0 1 1 {:x} {hex} {last} 0 1 {last}",
            3 + index,
            index * 32
        )
        .unwrap();
    }
    fs::write(work.join("build/core.dma.hex"), dma).unwrap();

    let mut loader = FetchedActivation::new(RtlTransport::new(work, bench)).unwrap();
    let old = loader.activate(boot.clone()).unwrap();
    let (old_trace, receipt) = loader.transport_mut().paused(&boot);
    observe(&mut loader, &old_trace, receipt);
    assert_eq!(
        loader.staged_code(receipt.id).unwrap().bytes.as_ref(),
        staged
    );
    let before = loader.transport().boundary();
    assert!(
        loader
            .activate_staged(
                candidate.clone(),
                StageTransfer {
                    epoch: 0,
                    ..receipt
                }
            )
            .is_err()
    );
    assert!(loader.activate(candidate.clone()).is_err());
    assert_eq!(before, loader.transport().boundary());
    let installed = loader.activate_staged(candidate.clone(), receipt).unwrap();
    assert_eq!(installed.identity().epoch, old.identity().epoch + 1);
    assert_eq!(
        installed.permissions()[0].return_bitmap[0],
        1 << (ENTRY + 1)
    );
    assert!(loader.staged_code(receipt.id).is_err());
    let trace = loader
        .transport_mut()
        .process
        .as_mut()
        .unwrap()
        .finish()
        .unwrap();

    let mut cycle =
        run_reference::<CycleSimulator>(&boot, &candidate, &staged, |backend, image, replay| {
            let boundary = backend.replay_step(image, replay).unwrap();
            (boundary.stop, boundary.trace)
        });
    let mut functional =
        run_reference::<Functional>(&boot, &candidate, &staged, |backend, image, replay| {
            let boundary = backend.replay_step(image, replay).unwrap();
            (boundary.stop, boundary.trace)
        });
    for ((a, at), (b, bt)) in cycle.iter_mut().zip(&mut functional) {
        assert_trace(at, bt, "two reference activation engines");
        assert_snapshot(a, b, "two reference activation engines");
    }
    let [(before_state, before_trace), (state, after_trace)] = cycle;
    compare_issues(&old_trace, &before_trace);
    compare_issues(&trace, &after_trace);
    let [_, stopped_cycle, _] = decimal(one(&old_trace, "APPEND_READY"));
    assert_eq!(stopped_cycle, before_state.cores[0].cycle);
    assert_eq!(decimal::<1>(one(&trace, "CYCLES")), [state.cores[0].cycle]);
    assert_eq!(decimal::<1>(one(&trace, "FAULT")), [0]);
    let regs = &state.contexts[0].bank.registers;
    assert_eq!(values(&trace, "REG"), regs.scalar);
    assert_eq!(values(&trace, "BREG"), regs.branch);
    let bitmap = regs
        .predicate
        .iter()
        .enumerate()
        .fold(0, |bits, (index, &value)| {
            bits | (u128::from(value) << index)
        });
    assert_eq!(decimal::<1>(one(&trace, "PRED")), [bitmap]);
    for (field, expected) in [
        ("LC", regs.lc),
        ("EC", regs.ec),
        ("RRB", u64::from(regs.rrb)),
    ] {
        assert_eq!(decimal::<1>(one(&trace, field)), [u128::from(expected)]);
    }
    let memory = state
        .memory
        .iter()
        .find(|memory| memory.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(memory.bytes.len() as u64, LOCAL_BYTES);
    assert_eq!(
        values(&trace, "MEM")
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect::<Vec<_>>(),
        memory.bytes
    );
    assert_eq!(regs.scalar[8], 9);
    assert_eq!(regs.branch[0], ENTRY as u64 + 1);
    println!(
        "V1_FETCHED_ACTIVATION trusted_receipt=true exact_readback=true fresh_epoch=true native_return=true"
    );
}
