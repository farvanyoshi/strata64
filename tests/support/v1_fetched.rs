#[path = "v1_differential.rs"]
pub mod differential;
#[path = "v1_fetched_ifetch.rs"]
mod ifetch;
pub use differential::Outcome;

use std::{
    collections::BTreeMap,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use strata64::v1::{
    Bank, assembly,
    deployment::{ContextId, Deployment, ProofInputs},
    diagnostic::{Cause, TagIdentity, TagKind},
    execution::{
        ActState, AddressSpace, CacheLineState, EventKind, ExecutionStop, ExternalEvent,
        MemoryBytes, RequestKey, RequestOutcome, TraceKind,
    },
    image::InspectedImage,
    image_writer::{ImageSegment, ImageSpec, SegmentContents},
    profile::MachineProfile,
    rtl_scalar::{CODE_WORDS, FetchProfile, LOCAL_BYTES, ScalarFetchImage, run_checked_vvp},
    verify::{inputs::AnalysisInputs, resume::ResumeRegisters, verify_v1},
};

pub fn executable(source: &str, profile: &MachineProfile) -> Vec<u8> {
    executable_mode(source, profile, 0, [64; 4])
}

pub fn executable_mode(
    source: &str,
    profile: &MachineProfile,
    mode: u8,
    waits: [u64; 4],
) -> Vec<u8> {
    let deployment = Deployment::parse(
        format!(r#"{{"contexts":[{{"core":0,"entry":0,"thread":0}}],"mode":{mode},"ranges":[{{"base":65536,"bytes":32768,"core":0,"kind":"stack","thread":0}},{{"base":0,"bytes":65536,"core":0,"kind":"arena","thread":0}},{{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}}],"wait_budgets":{waits:?}}}"#).replace(' ', "").as_bytes(),
        profile,
    )
    .unwrap();
    ImageSpec {
        entry: 0,
        core: None,
        segments: &[ImageSegment {
            id: 0,
            base: 0,
            supervisor: false,
            contents: SegmentContents::Code(
                assembly::assemble(source, profile.bundle_limits()).unwrap(),
            ),
        }],
        handlers: &[],
        overlays: &[],
        deployment: &deployment,
        proofs: &ProofInputs::parse(b"[]", profile).unwrap(),
    }
    .emit(profile)
    .unwrap()
}

fn hex(words: &[u32]) -> String {
    words.iter().fold(String::new(), |mut text, word| {
        writeln!(text, "{word:08x}").unwrap();
        text
    })
}

fn fabric_base(space: AddressSpace) -> u64 {
    match space {
        AddressSpace::Dram => 0,
        AddressSpace::Shared => 1 << 60,
        _ => panic!("outside fetched fabric profile: {space:?}"),
    }
}

pub fn build_bench(profile: FetchProfile) -> (PathBuf, PathBuf) {
    build_bench_in(profile, "")
}

pub fn build_bench_in(profile: FetchProfile, suffix: &str) -> (PathBuf, PathBuf) {
    build_configured_bench(profile, suffix, false)
}

pub fn build_configured_bench(
    profile: FetchProfile,
    suffix: &str,
    append: bool,
) -> (PathBuf, PathBuf) {
    build_sized_bench(profile, suffix, append, LOCAL_BYTES)
}

#[allow(dead_code)]
pub fn build_reduced_cache_bench(suffix: &str, local_bytes: u64) -> (PathBuf, PathBuf) {
    build_sized_bench(FetchProfile::SoftwareCache, suffix, false, local_bytes)
}

fn build_sized_bench(
    profile: FetchProfile,
    suffix: &str,
    append: bool,
    local_bytes: u64,
) -> (PathBuf, PathBuf) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root
        .join("build")
        .join(format!("{}{suffix}", profile.name()));
    let inputs = work.join("build");
    fs::create_dir_all(&inputs).unwrap();
    let bench = work.join("core.vvp");
    let cache = profile == FetchProfile::SoftwareCache;
    let instruction_staging = cache || profile == FetchProfile::InstructionStaging;
    let dma_copy = instruction_staging || profile == FetchProfile::CopyDma;
    let list_dma = dma_copy || profile == FetchProfile::ListDma;
    let duplex = list_dma || profile == FetchProfile::OutboundDma;
    // Each analyzed hardware profile inherits the preceding feature set.
    const FEATURES: [&str; 15] = [
        "V1_VECTOR",
        "V1_CRYPTO",
        "V1_X",
        "V1_F",
        "V1_FP",
        "V1_APPROX",
        "V1_BASE",
        "V1_ROTATE",
        "V1_SSB",
        "V1_POISON",
        "V1_ACT",
        "V1_TRAP",
        "V1_HANDLER",
        "V1_REPAIR",
        "V1_ERET",
    ];
    let active_features = match profile {
        FetchProfile::Scalar => 0,
        FetchProfile::Binary32 => 1,
        FetchProfile::Crypto => 2,
        FetchProfile::CompleteX => 3,
        FetchProfile::TypedVectors => 4,
        FetchProfile::IeeeFormats => 5,
        FetchProfile::CompleteF => 6,
        FetchProfile::BaseInteger => 7,
        FetchProfile::Rotating => 8,
        FetchProfile::StoreBuffer => 9,
        FetchProfile::Poison => 10,
        FetchProfile::AliasCapture => 11,
        FetchProfile::TrapRecord => 12,
        FetchProfile::HandlerDispatch => 13,
        FetchProfile::RepairWindow => 14,
        FetchProfile::CheckedReturn => 15,
        FetchProfile::AsyncMemory
        | FetchProfile::InboundDma
        | FetchProfile::OutboundDma
        | FetchProfile::ListDma
        | FetchProfile::CopyDma
        | FetchProfile::InstructionStaging
        | FetchProfile::SoftwareCache => 7,
    };
    let output = Command::new("iverilog")
        .current_dir(root)
        .args([
            "-g2012",
            "-Irtl",
            "-s",
            "tb_scalar_core",
            "-Ptb_scalar_core.CODE_WORDS=32768",
            "-Ptb_scalar_core.V1_ENCODING=1",
        ])
        .arg(format!("-Ptb_scalar_core.LOCAL_BYTES={local_bytes}"))
        .args(
            FEATURES[..active_features]
                .iter()
                .map(|name| format!("-Ptb_scalar_core.{name}=1")),
        )
        .args((profile == FetchProfile::AsyncMemory).then_some("-Ptb_scalar_core.V1_ASYNC=1"))
        .args(
            (duplex || profile == FetchProfile::InboundDma).then_some("-Ptb_scalar_core.V1_DMA=1"),
        )
        .args(duplex.then_some("-Ptb_scalar_core.V1_DMA_PUT=1"))
        .args(list_dma.then_some("-Ptb_scalar_core.V1_DMA_LIST=1"))
        .args(dma_copy.then_some("-Ptb_scalar_core.V1_DMA_COPY=1"))
        .args(instruction_staging.then_some("-Ptb_scalar_core.V1_IFETCH=1"))
        .args(append.then_some("-Ptb_scalar_core.V1_IFETCH_ACTIVATE=1"))
        .args(append.then_some("rtl/strata_ifetch_append_guard.sv"))
        .args(instruction_staging.then_some("rtl/strata_ifetch_geometry.sv"))
        .args(instruction_staging.then_some("rtl/strata_ifetch_split.sv"))
        .args(instruction_staging.then_some("rtl/strata_ifetch_load_guard.sv"))
        .args(cache.then_some("-Ptb_scalar_core.V1_CACHE=1"))
        .args(if cache {
            &[
                "rtl/strata_dma_cache_tags.sv",
                "rtl/strata_sc_config.sv",
                "rtl/strata_sc_directory.sv",
                "rtl/strata_sc_dirty_order.sv",
                "rtl/strata_sc_geometry.sv",
                "rtl/strata_sc_lookup.sv",
                "rtl/strata_sc_lookup_pipe.sv",
                "rtl/strata_sc_order_state.sv",
                "rtl/strata_sc_probe.sv",
                "rtl/strata_sc_reservations.sv",
                "rtl/strata_sc_tag_bank.sv",
                "rtl/strata_sc_transaction.sv",
                "rtl/strata_sc_ways.sv",
                "rtl/strata_sc_writeback.sv",
            ][..]
        } else {
            &[]
        })
        .arg("-o")
        .arg(&bench)
        .args([
            "rtl/strata_scalar_issue.sv",
            "rtl/strata_binary32.sv",
            "rtl/strata_crc32c.sv",
            "rtl/strata_aes_round.sv",
            "rtl/strata_sha256.sv",
            "rtl/strata_x_integer.sv",
            "rtl/strata_mask_permute.sv",
            "rtl/strata_f_issue.sv",
            "rtl/strata_vector_integer.sv",
            "rtl/strata_f32_reduce.sv",
            "rtl/strata_ieee_vector.sv",
            "rtl/strata_ieee_pipeline.sv",
            "rtl/strata_float_convert.sv",
            "rtl/strata_bf16_dot.sv",
            "rtl/strata_f32_reciprocal.sv",
            "rtl/strata_f32_exp2.sv",
            "rtl/strata_store_buffer.sv",
            "rtl/strata_act.sv",
            "rtl/strata_async_port.sv",
            "rtl/strata_dma_inbound.sv",
            "rtl/strata_dma_geometry.sv",
            "rtl/strata_dma_two_tags.sv",
            "rtl/strata_dma_service_split.sv",
            "rtl/strata_dma_write_progress.sv",
            "rtl/strata_dma_read_window.sv",
            "rtl/strata_dma_list_geometry.sv",
            "rtl/strata_dma_list_target.sv",
            "rtl/strata_dma_list_cursor.sv",
            "rtl/strata_dma_lists.sv",
            "rtl/strata_dma_copy_geometry.sv",
            "rtl/strata_scalar_core.sv",
            "rtl/tb_scalar_core.sv",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (work, bench)
}

fn hex_vector(field: &str) -> [u64; 4] {
    assert_eq!(field.len(), 64);
    std::array::from_fn(|lane| {
        u64::from_str_radix(&field[48 - lane * 16..64 - lane * 16], 16).unwrap()
    })
}

pub fn compare(
    (work, bench, fetch): (&Path, &Path, FetchProfile),
    name: &str,
    bytes: &[u8],
    expected_fault: Option<Cause>,
    initial_memory: Vec<MemoryBytes>,
) -> Outcome {
    compare_events(
        (work, bench, fetch),
        name,
        bytes,
        expected_fault,
        initial_memory,
        &[],
    )
}

pub struct ReadResponse {
    pub cycle: u128,
    pub epoch: u128,
    pub tag: u8,
    pub generation: u128,
    pub sequence: u128,
    pub value: u64,
    pub error: bool,
    pub accepted: bool,
}

struct CacheFetch {
    request: RequestKey,
    issued: u128,
    source: u64,
    bytes: u64,
    dirty_victim: bool,
}

pub fn compare_events(
    target: (&Path, &Path, FetchProfile),
    name: &str,
    bytes: &[u8],
    expected_fault: Option<Cause>,
    initial_memory: Vec<MemoryBytes>,
    responses: &[ReadResponse],
) -> Outcome {
    compare_fabric(
        target,
        name,
        bytes,
        expected_fault,
        initial_memory,
        responses,
        None,
    )
}

#[allow(dead_code)]
pub fn compare_dma(
    target: (&Path, &Path, FetchProfile),
    name: &str,
    bytes: &[u8],
    expected_fault: Option<Cause>,
    initial_memory: Vec<MemoryBytes>,
    events: (&str, Vec<ExternalEvent>),
) -> Outcome {
    compare_fabric(
        target,
        name,
        bytes,
        expected_fault,
        initial_memory,
        &[],
        Some(events),
    )
}

fn compare_fabric(
    (work, bench, fetch): (&Path, &Path, FetchProfile),
    name: &str,
    bytes: &[u8],
    expected_fault: Option<Cause>,
    initial_memory: Vec<MemoryBytes>,
    responses: &[ReadResponse],
    dma: Option<(&str, Vec<ExternalEvent>)>,
) -> Outcome {
    let instruction_staging = matches!(
        fetch,
        FetchProfile::InstructionStaging | FetchProfile::SoftwareCache
    );
    let dma_copy = instruction_staging || fetch == FetchProfile::CopyDma;
    let list_dma = dma_copy || fetch == FetchProfile::ListDma;
    let duplex = list_dma || fetch == FetchProfile::OutboundDma;
    let profile = MachineProfile::reference();
    let inputs = work.join("build");
    let image = InspectedImage::parse(bytes, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    let payload = ScalarFetchImage::from_verified_for(&approval, fetch)
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    assert_eq!(payload.profile(), fetch);
    assert_eq!(payload.image_identity(), image.digest());
    assert_eq!(payload.return_permissions().len(), CODE_WORDS / 32);
    fs::write(inputs.join("core.hex"), hex(payload.words())).unwrap();
    fs::write(
        inputs.join("core.targets.hex"),
        hex(payload.return_permissions()),
    )
    .unwrap();
    if let Some(wait) = payload.async_timing() {
        fs::write(
            inputs.join("core.wait.hex"),
            format!(
                "{:x} {:x} {:x} {:x}\n",
                u8::from(wait.timed),
                wait.read_cycles,
                wait.dma_cycles,
                wait.fence_cycles
            ),
        )
        .unwrap();
    }
    if let Some(cache) = payload.cache_layout() {
        fs::write(
            inputs.join("core.cache.hex"),
            format!("{:x} {:x}\n", cache.base, cache.bytes),
        )
        .unwrap();
    }
    let mut reference_fabric = BTreeMap::new();
    if dma_copy || fetch == FetchProfile::AsyncMemory {
        let mut fabric = String::new();
        for bytes in initial_memory
            .iter()
            .filter(|m| m.space != AddressSpace::Local(0))
        {
            let base = fabric_base(bytes.space) + bytes.base;
            assert_eq!(base % 8, 0);
            let (words, tail) = bytes.bytes.as_chunks::<8>();
            assert!(tail.is_empty());
            for (n, word) in words.iter().enumerate() {
                let address = base + 8 * n as u64;
                reference_fabric.insert(address, *word);
                writeln!(fabric, "{:x} {:x}", address, u64::from_le_bytes(*word)).unwrap();
            }
        }
        fs::write(inputs.join("core.fabric.hex"), fabric).unwrap();
    }
    if matches!(
        fetch,
        FetchProfile::HandlerDispatch | FetchProfile::RepairWindow
    ) {
        let text = payload.handler().map_or_else(
            || "0 0 0 0\n".into(),
            |h| {
                format!(
                    "{:x} {:x} {:x} {:x}\n",
                    h.entry, h.user_words, h.stack_floor, h.stack_top
                )
            },
        );
        fs::write(inputs.join("core.handler.hex"), text).unwrap();
    }
    if fetch == FetchProfile::RepairWindow {
        assert_eq!(payload.restart_permissions().len(), CODE_WORDS / 32);
        fs::write(
            inputs.join("core.restart.hex"),
            hex(payload.restart_permissions()),
        )
        .unwrap();
    }
    let mut hw = Command::new("vvp");
    hw.current_dir(work)
        .arg(bench)
        .args(["+native", "+all_memory"]);
    if expected_fault.is_some() {
        hw.arg("+fault");
    }
    let mut events = vec![];
    if !responses.is_empty() {
        assert_eq!(fetch, FetchProfile::AsyncMemory);
        let mut wire = String::new();
        for r in responses {
            writeln!(
                wire,
                "{:x} {:x} {:x} {:x} {:x} {:x} {:x}",
                r.cycle,
                r.epoch,
                r.tag,
                r.generation,
                u8::from(r.error),
                r.value,
                u8::from(r.accepted)
            )
            .unwrap();
            if r.accepted {
                events.push(ExternalEvent {
                    cycle: r.cycle,
                    kind: EventKind::Response {
                        request: RequestKey {
                            context: ContextId { core: 0, thread: 0 },
                            tag: TagIdentity {
                                bank: TagKind::Async,
                                index: r.tag,
                                generation: r.generation,
                            },
                            sequence: r.sequence,
                        },
                        outcome: if r.error {
                            RequestOutcome::Error { confirmed: 0 }
                        } else {
                            RequestOutcome::Success(vec![])
                        },
                    },
                });
            }
        }
        fs::write(inputs.join("core.responses.hex"), wire).unwrap();
        hw.arg("+async_events");
    }
    if let Some((wire, replay)) = dma {
        assert!(duplex);
        fs::write(inputs.join("core.dma.hex"), wire).unwrap();
        hw.arg("+dma_events");
        events = replay;
    }
    if !initial_memory.is_empty() {
        let mut local = String::new();
        for bytes in &initial_memory {
            if (fetch == FetchProfile::AsyncMemory || duplex)
                && bytes.space != AddressSpace::Local(0)
            {
                continue;
            }
            assert_eq!(bytes.space, AddressSpace::Local(0));
            assert_eq!(bytes.base % 8, 0);
            assert_eq!(bytes.bytes.len() % 8, 0);
            for (i, word) in bytes.bytes.as_chunks::<8>().0.iter().enumerate() {
                writeln!(
                    local,
                    "{:x} {:016x}",
                    bytes.base / 8 + i as u64,
                    u64::from_le_bytes(*word)
                )
                .unwrap();
            }
        }
        fs::write(inputs.join("core.local.hex"), local).unwrap();
        hw.arg("+seed_memory");
    }
    let text = if fetch == FetchProfile::CheckedReturn {
        hw.arg("+stale_resume");
        run_checked_vvp(&approval, &mut hw).unwrap_or_else(|error| panic!("{name}: {error}"))
    } else {
        let output = hw.output().unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            output.status.success(),
            "{name}: {}",
            text.lines().rev().take(6).collect::<Vec<_>>().join("\n")
        );
        text
    };

    let mut reference_reads = BTreeMap::new();
    let mut reference_lists = BTreeMap::new();
    let mut reference_cache_requests = BTreeMap::new();
    let mut reference_cache_fetches = BTreeMap::new();
    let mut staging = ifetch::Trace::default();
    let sw = differential::run(approval, initial_memory, events, 5000, |_, _, snapshot| {
        if instruction_staging {
            staging.observe(snapshot);
        }
        if list_dma {
            let ctx = &snapshot.contexts[0];
            let bank = ctx
                .suspended
                .as_ref()
                .map_or(&ctx.bank, |saved| &saved.bank);
            for request in &bank.requests {
                if fetch == FetchProfile::SoftwareCache
                    && matches!(
                        request.opcode,
                        strata64::v1::Opcode::ScFill | strata64::v1::Opcode::ScFlush
                    )
                {
                    reference_cache_requests
                        .entry(request.key.sequence)
                        .or_insert_with(|| {
                            let local = request
                                .leases
                                .iter()
                                .find(|lease| lease.space == AddressSpace::Local(0))
                                .unwrap();
                            let (kind, source) = if request.opcode == strata64::v1::Opcode::ScFlush
                            {
                                (2, 0)
                            } else {
                                let (base, line_size, ways) = bank.cache_config.unwrap();
                                let source = request.captured[0] & !(line_size - 1);
                                let miss =
                                    !bank.cache_lines.iter().any(|line| line.backing == source);
                                if miss {
                                    let set = (local.base - base) / (line_size * u64::from(ways));
                                    let resident = bank
                                        .cache_lines
                                        .iter()
                                        .filter(|line| u64::from(line.set) == set);
                                    let dirty_victim = resident.clone().count()
                                        == usize::from(ways)
                                        && resident
                                            .filter(|line| !line.pinned)
                                            .min_by_key(|line| line.replacement_order)
                                            .is_some_and(|line| line.dirty);
                                    reference_cache_fetches.insert(
                                        (
                                            u128::from(request.key.tag.index),
                                            request.key.tag.generation,
                                        ),
                                        CacheFetch {
                                            request: request.key,
                                            issued: request.issued,
                                            source,
                                            bytes: line_size,
                                            dirty_victim,
                                        },
                                    );
                                }
                                (u128::from(miss), source)
                            };
                            (
                                request.issued,
                                request.issue_pc as u128,
                                u128::from(request.key.tag.index),
                                request.key.tag.generation,
                                request.key.sequence,
                                kind,
                                u128::from(source),
                                u128::from(local.base),
                                u128::from(local.bytes),
                            )
                        });
                }
                if request.opcode == strata64::v1::Opcode::DmaGather {
                    reference_lists
                        .entry((
                            u128::from(request.key.tag.index),
                            request.key.tag.generation,
                        ))
                        .or_insert_with(|| {
                            (
                                request.issued,
                                request.captured[3],
                                request.captured[5..].to_vec(),
                            )
                        });
                }
            }
        }
        if fetch == FetchProfile::AsyncMemory {
            let ctx = &snapshot.contexts[0];
            let bank = ctx.suspended.as_ref().map_or(&ctx.bank, |s| &s.bank);
            for r in &bank.requests {
                reference_reads.insert(
                    r.key.sequence,
                    (
                        r.issued,
                        r.issue_pc as u128,
                        u128::from(r.key.tag.index),
                        r.key.tag.generation,
                        r.key.sequence,
                        u128::from(r.captured[0]),
                        u128::from(r.opcode.spec().code),
                        u128::from(r.captured.get(1).copied().unwrap_or(0)),
                        u128::from(r.captured.get(2).copied().unwrap_or(0)),
                    ),
                );
            }
        }
    });
    if instruction_staging {
        staging.check(name, &sw, &text);
    }
    let expected_issue: Vec<_> = sw
        .trace
        .iter()
        .filter_map(|r| match r.event {
            TraceKind::Issue { pc } => Some((r.cycle, pc)),
            _ => None,
        })
        .collect();
    let mut expected_writes = vec![];
    let mut expected_poison = vec![];
    let mut expected_stores = vec![];
    let mut expected_global_stores = vec![];
    let mut expected_dma_writes = vec![];
    let mut expected_dma_local = vec![];
    for record in &sw.trace {
        match &record.event {
            TraceKind::Writeback(result) => {
                let kind = match result.destination.bank {
                    Bank::Scalar => 0,
                    Bank::Predicate => 1,
                    Bank::Branch => 2,
                    Bank::Lc => 3,
                    Bank::Vector => 4,
                    Bank::Ec => 5,
                    Bank::Rrb => 6,
                    Bank::Special => panic!("special writeback outside fetched RTL profile"),
                };
                if result.poisoned {
                    assert!(matches!(
                        result.destination.bank,
                        Bank::Scalar | Bank::Vector
                    ));
                    expected_poison.push((
                        result.ready_cycle,
                        u128::from(kind == 4),
                        u128::from(result.destination.index),
                    ));
                }
                expected_writes.push((
                    result.ready_cycle,
                    kind,
                    u128::from(result.destination.index),
                    result.value,
                ));
            }
            TraceKind::Publication(data) => {
                if data.space == AddressSpace::InstructionStaging(0) && instruction_staging {
                    continue;
                }
                if duplex {
                    if data.space != AddressSpace::Local(0) {
                        expected_dma_writes.push((
                            record.cycle,
                            fabric_base(data.space) + data.base,
                            data.bytes.clone(),
                        ));
                    } else {
                        expected_dma_local.push((record.cycle, data.base, data.bytes.clone()));
                    }
                    continue;
                }
                if data.space != AddressSpace::Local(0) {
                    assert_eq!(fetch, FetchProfile::AsyncMemory);
                    expected_global_stores.push((
                        record.cycle,
                        u128::from(fabric_base(data.space) + data.base),
                        u128::from(u64::from_le_bytes(
                            data.bytes.as_slice().try_into().unwrap(),
                        )),
                    ));
                    continue;
                }
                assert_eq!(data.space, AddressSpace::Local(0));
                let mut word = [0; 32];
                word[..data.bytes.len()].copy_from_slice(&data.bytes);
                expected_stores.push((
                    record.cycle,
                    u128::from(data.base),
                    data.bytes.len() as u128,
                    std::array::from_fn(|i| {
                        u64::from_le_bytes(word[i * 8..i * 8 + 8].try_into().unwrap())
                    }),
                ));
            }
            _ => {}
        }
    }
    let mut hw_issue = vec![];
    let mut hw_writes = vec![];
    let mut hw_poison = vec![];
    let mut hw_reads = vec![];
    let mut hw_global_stores = vec![];
    let mut hw_waits = vec![];
    let mut hw_responses = vec![];
    let mut live_reads = vec![];
    let mut external_fault = None;
    let mut scalar_poison = [false; 64];
    let mut vector_poison = [false; 32];
    let mut hw_stores = vec![];
    let mut hw_dma_writes = vec![];
    let mut hw_dma_local = vec![];
    let mut private_slice = None::<(u64, Vec<u8>)>;
    let mut dma_confirmed = None;
    let mut dma_completed_blocks = None;
    let mut hw_dma_leases = vec![];
    let mut hw_dma_descriptors = vec![];
    let mut hw_copy_fabric = BTreeMap::new();
    let mut hw_cache_config = None;
    let mut hw_cache_lines = vec![];
    let mut hw_cache_requests = vec![];
    let mut hw_cache_fetches = vec![];
    let mut registers = [0u64; 64];
    let mut branches = [0u64; 8];
    let mut vectors = [[0u64; 4]; 32];
    let mut counter = None;
    let mut epilogue = None;
    let mut rotation = None;
    let mut predicates = 1;
    let mut memory = vec![0u8; LOCAL_BYTES as usize];
    let mut fault = None;
    let mut fault_address = None;
    let mut cycles = None;
    let mut fetch_counts = None;
    let mut loop_enabled = false;
    let mut loop_interval = None;
    let mut loop_words = vec![];
    let mut ssb = vec![];
    let mut ssb_count = None;
    let mut act = vec![];
    let mut dispatch = vec![];
    let mut persisted_fault = None;
    let mut preparations = [None; 8];
    let mut preparation_words = [[0_u32; 12]; 8];
    let mut shadow = ResumeRegisters {
        scalar: [0; 64],
        vector: [[0; 4]; 32],
        predicate: [false; 16],
        branch: [0; 8],
        lc: 0,
        ec: 0,
        rrb: 0,
        scalar_poison: [false; 64],
        vector_poison: [false; 32],
    };
    for line in text.lines() {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let number = |n: usize| fields[n].parse::<u128>().unwrap();
        match fields.first().copied() {
            Some("ISSUE") => hw_issue.push((number(1), number(2) as usize)),
            Some("FABRIC_REQUEST") => hw_reads.push((
                number(1),
                number(2),
                number(3),
                number(4),
                number(5),
                number(6),
                number(7),
                number(8),
                number(9),
            )),
            Some("FABRIC_RESPONSE") => {
                hw_responses.push((number(1), number(2), number(3), number(4)))
            }
            Some("FABRIC_TAG") => live_reads.push((
                number(1),
                number(2),
                number(3),
                number(4),
                number(5),
                number(6),
            )),
            Some("GLOBAL_STORE") => hw_global_stores.push((number(1), number(2), number(3))),
            Some("DMA_WRITE") => {
                let data = hex_vector(fields[7])
                    .into_iter()
                    .flat_map(u64::to_le_bytes)
                    .collect::<Vec<_>>();
                let count = number(6) as usize;
                assert!(data[count..].iter().all(|&byte| byte == 0));
                hw_dma_writes.push((number(1), number(5) as u64, data[..count].to_vec()));
            }
            Some("DMA_CONFIRMED") => dma_confirmed = Some([number(1) as u64, number(2) as u64]),
            Some("DMA_BLOCKS") => dma_completed_blocks = Some([number(1) as u64, number(2) as u64]),
            Some("DMA_FABRIC") => {
                assert!(
                    hw_copy_fabric
                        .insert(number(1) as u64, (number(2) as u64).to_le_bytes())
                        .is_none()
                );
            }
            Some("DMA_LEASE") => hw_dma_leases.push((
                number(1),
                number(2),
                number(3),
                number(4),
                number(5),
                number(6),
                AddressSpace::Local(0),
            )),
            Some("DMA_STAGE_LEASE") => hw_dma_leases.push((
                number(1),
                number(2),
                number(3),
                number(4),
                number(5),
                1,
                AddressSpace::InstructionStaging(0),
            )),
            Some("DMA_DESCRIPTOR") => hw_dma_descriptors.push((
                number(1),
                number(2),
                number(3),
                number(4) as usize,
                number(5) as u64,
                number(6) != 0,
            )),
            Some("CACHE_CONFIG") => {
                assert!(hw_cache_config.is_none(), "{name} duplicate cache geometry");
                hw_cache_config = Some(
                    (number(3) != 0).then(|| (number(1) as u64, number(2) as u64, number(3) as u8)),
                );
            }
            Some("CACHE_REQUEST") => hw_cache_requests.push((
                number(1),
                number(2),
                number(3),
                number(4),
                number(5),
                number(6),
                number(7),
                number(8),
                number(9),
            )),
            Some("CACHE_FETCH") => {
                hw_cache_fetches.push((number(1), number(2), number(3), number(4), number(5)))
            }
            Some("CACHE_LINE") => hw_cache_lines.push(CacheLineState {
                set: number(1) as u32,
                way: number(2) as u8,
                backing: number(3) as u64,
                pinned: number(4) != 0,
                dirty: number(5) != 0,
                replacement_order: number(6) as u8,
            }),
            Some("CACHE_STORE") => {
                let value = u64::from_str_radix(fields[4], 16).unwrap().to_le_bytes();
                hw_dma_local.push((
                    number(1),
                    number(2) as u64,
                    value[..number(3) as usize].to_vec(),
                ));
            }
            Some("DMA_SLICE") if duplex => {
                let address = number(2) as u64;
                let count = number(3) as usize;
                let (base, data) = private_slice.get_or_insert_with(|| (address, Vec::new()));
                assert_eq!(address, *base + data.len() as u64);
                data.extend(
                    hex_vector(fields[4])
                        .into_iter()
                        .flat_map(u64::to_le_bytes)
                        .take(count),
                );
            }
            Some("WAIT_PUBLISH") => {
                let cycle = number(1);
                hw_waits.push((cycle, number(2)));
                if let Some((address, data)) = private_slice.take() {
                    hw_dma_local.push((cycle, address, data));
                }
            }
            Some("ASYNC_FAULT") => external_fault = Some((number(1), number(2))),
            Some("REG") => registers[number(1) as usize] = number(2) as u64,
            Some("BREG") => branches[number(1) as usize] = number(2) as u64,
            Some("VREG") => vectors[number(1) as usize] = hex_vector(fields[2]),
            Some("LC") => counter = Some(number(1) as u64),
            Some("EC") => epilogue = Some(number(1) as u64),
            Some("RRB") => rotation = Some(number(1) as u8),
            Some("MEM") => {
                let offset = number(1) as usize * 8;
                memory[offset..offset + 8].copy_from_slice(&(number(2) as u64).to_le_bytes());
            }
            Some("PRED") => predicates = number(1) as u16,
            Some("CYCLES") => cycles = Some(number(1)),
            Some("FETCHES") => {
                fetch_counts = Some(std::array::from_fn(|index| number(index + 1) as u64));
            }
            Some("LOOP") => {
                loop_enabled = number(1) != 0;
                loop_interval = (number(2) != 0).then(|| (number(3) as usize, number(4) as usize));
            }
            Some("LWORD") if number(2) != 0 => {
                loop_words.push((number(1) as u16, number(3) as usize, number(4) as u32))
            }
            Some("WB") => {
                hw_writes.push((number(1), number(2), number(3), [number(4) as u64, 0, 0, 0]))
            }
            Some("POISON_WB") => hw_poison.push((number(1), number(2), number(3))),
            Some("POISON_REG") if number(1) == 0 => scalar_poison[number(2) as usize] = true,
            Some("POISON_REG") => vector_poison[number(2) as usize] = true,
            Some("VWB") => hw_writes.push((number(1), 4, number(2), hex_vector(fields[3]))),
            Some("ACT") => act.push(ActState {
                scalar: number(1) as u8,
                generation: number(2),
                base: number(3) as u64,
                width: 8,
                valid: number(4) != 0,
            }),
            Some("SSB_COUNT") => ssb_count = Some(number(1) as usize),
            Some("SSB") => ssb.push(local_bytes(
                number(1) as u64,
                (number(2) as u64).to_le_bytes().to_vec(),
            )),
            Some("STORE") => hw_stores.push((
                number(1),
                number(2),
                number(3),
                [
                    number(4) as u64 & (u64::MAX >> (64 - number(3) * 8)),
                    0,
                    0,
                    0,
                ],
            )),
            Some("VSTORE") => hw_stores.push((number(1), number(2), 32, hex_vector(fields[3]))),
            Some("PREP") if number(2) != 0 => {
                preparations[number(1) as usize] =
                    Some((number(3) as usize, number(4), number(5) as usize));
            }
            Some("PWORD") => {
                preparation_words[number(1) as usize][number(2) as usize] = number(3) as u32
            }
            Some("DISPATCH") => dispatch.push((
                number(1) as usize,
                number(2) as usize,
                number(3),
                number(4),
                number(5),
                (number(6) != 0).then(|| number(7) as u64),
            )),
            Some("USER_FAULT") => {
                persisted_fault = Some((
                    number(1) as usize,
                    number(2),
                    number(3),
                    number(4),
                    (number(5) != 0).then(|| number(6) as u64),
                ))
            }
            Some("USER_CONTROL") => {
                shadow.predicate = std::array::from_fn(|i| number(1) & (1 << i) != 0);
                shadow.lc = number(2) as u64;
                shadow.ec = number(3) as u64;
                shadow.rrb = number(4) as u8;
            }
            Some("USER_R") => {
                shadow.scalar[number(1) as usize] = number(2) as u64;
                shadow.scalar_poison[number(1) as usize] = number(3) != 0;
            }
            Some("USER_V") => {
                shadow.vector[number(1) as usize] = hex_vector(fields[2]);
                shadow.vector_poison[number(1) as usize] = number(3) != 0;
            }
            Some("USER_B") => shadow.branch[number(1) as usize] = number(2) as u64,
            Some("FAULT_ADDRESS") => {
                fault_address = Some((number(1) != 0).then(|| number(2) as u64))
            }
            Some("FAULT_CONTEXT") => fault = Some((number(1), number(2), number(3), number(4))),
            _ => {}
        }
    }
    match (&sw.stop, expected_fault) {
        (ExecutionStop::Halted, None) => assert_eq!(fault, None),
        (ExecutionStop::Architectural(saved), Some(cause)) => {
            assert_eq!(saved.cause, cause);
            let (pc, issued, ready, code) = fault.unwrap();
            assert_eq!(
                (pc, issued, code),
                (saved.pc as u128, saved.detected_cycle, cause as u128)
            );
            assert_eq!(Some(ready), cycles);
            assert_eq!(ready, saved.ready_cycle);
            if matches!(
                fetch,
                FetchProfile::TrapRecord
                    | FetchProfile::HandlerDispatch
                    | FetchProfile::RepairWindow
                    | FetchProfile::CheckedReturn
                    | FetchProfile::AsyncMemory
                    | FetchProfile::InboundDma
                    | FetchProfile::OutboundDma
                    | FetchProfile::ListDma
                    | FetchProfile::CopyDma
                    | FetchProfile::InstructionStaging
                    | FetchProfile::SoftwareCache
            ) {
                assert_eq!(
                    fault_address,
                    Some(saved.bad_address),
                    "{name} saved fault address"
                );
            }
        }
        other => panic!("{name}: {other:?}"),
    }
    assert_eq!(hw_issue, expected_issue, "{name} issue order");
    if duplex {
        assert_eq!(
            hw_dma_writes, expected_dma_writes,
            "{name} outbound publications"
        );
        if dma_copy {
            for (_, address, bytes) in &expected_dma_writes {
                for (index, &byte) in bytes.iter().enumerate() {
                    let address = *address + index as u64;
                    reference_fabric.entry(address & !7).or_insert([0; 8])
                        [(address & 7) as usize] = byte;
                }
            }
            assert_eq!(
                hw_copy_fabric, reference_fabric,
                "{name} final fabric memory"
            );
        }
        let waits = sw
            .trace
            .iter()
            .filter_map(|record| match record.event {
                TraceKind::WaitPublication { sequence } => Some((record.cycle, sequence)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(hw_waits, waits, "{name} DMA wait publication");
        let ctx = &sw.snapshot.contexts[0];
        let bank = ctx
            .suspended
            .as_ref()
            .map_or(&ctx.bank, |saved| &saved.bank);
        let mut progress = [0; 2];
        let mut blocks = [0; 2];
        let mut leases = vec![];
        for request in &bank.requests {
            let tag = usize::from(request.key.tag.index);
            match request.opcode {
                strata64::v1::Opcode::DmaPut | strata64::v1::Opcode::DmaCopy => {
                    progress[tag] = request.progress.completed;
                }
                strata64::v1::Opcode::ScFill | strata64::v1::Opcode::ScFlush => {
                    // A successful cache miss also counts the received line in
                    // the reference progress. DMA_CONFIRMED counts external
                    // stores. A resident fill has zero progress.
                    let received = if request.opcode == strata64::v1::Opcode::ScFill
                        && request.progress.completed != 0
                        && matches!(request.outcome, Some(RequestOutcome::Success(_)))
                    {
                        bank.cache_config.unwrap().1
                    } else {
                        0
                    };
                    progress[tag] = request.progress.completed - received;
                }
                strata64::v1::Opcode::DmaScatter => {
                    blocks[tag] = request.progress.completed;
                    progress[tag] = if matches!(request.outcome, Some(RequestOutcome::Success(_))) {
                        request.captured[2] * request.captured[3]
                    } else {
                        sw.trace
                            .iter()
                            .rev()
                            .find_map(|record| match &record.event {
                                TraceKind::External(ExternalEvent {
                                    kind:
                                        EventKind::Progress {
                                            request: key,
                                            confirmed,
                                        },
                                    ..
                                }) if *key == request.key => Some(*confirmed),
                                _ => None,
                            })
                            .unwrap_or(0)
                    };
                }
                _ => {}
            }
            for lease in &request.leases {
                leases.push((
                    u128::from(request.key.tag.index),
                    request.key.tag.generation,
                    request.key.sequence,
                    u128::from(lease.base),
                    u128::from(lease.bytes),
                    u128::from(lease.write),
                    lease.space,
                ));
            }
        }
        hw_dma_leases.sort_unstable();
        leases.sort_unstable();
        assert_eq!(hw_dma_leases, leases, "{name} retained DMA leases");
        assert_eq!(
            dma_confirmed,
            Some(progress),
            "{name} retained outbound prefix"
        );
        if list_dma {
            assert_eq!(
                dma_completed_blocks,
                Some(blocks),
                "{name} retained completed blocks"
            );
        }
        let reference_fault = match &sw.stop {
            ExecutionStop::Architectural(f) => f
                .external
                .map(|r| (u128::from(r.tag.index), r.tag.generation)),
            _ => None,
        };
        assert_eq!(
            external_fault, reference_fault,
            "{name} DMA failure identity"
        );
    }
    if list_dma {
        let mut seen = BTreeMap::new();
        for (cycle, tag, generation, index, address, bad) in hw_dma_descriptors {
            let identity = (tag, generation);
            let (issued, width, words) = &reference_lists[&identity];
            let next = seen.entry(identity).or_insert(0);
            assert_eq!(index, *next, "{name} descriptor order");
            assert!(cycle > *issued, "{name} synchronous descriptor boundary");
            assert_eq!(address, words[index], "{name} descriptor contents");
            let end = u128::from(address) + u128::from(*width);
            let valid = end <= u128::from(profile.dram_bytes())
                || (address >= (1_u64 << 60)
                    && end <= (1_u128 << 60) + u128::from(profile.shared_bytes()));
            assert_eq!(bad, !valid, "{name} descriptor aperture");
            *next += 1;
        }
        if expected_fault.is_none() {
            for (identity, (_, _, words)) in reference_lists {
                assert_eq!(
                    seen.get(&identity).copied().unwrap_or(0),
                    words.len(),
                    "{name} successful gather descriptor coverage"
                );
            }
        }
    }
    if fetch == FetchProfile::AsyncMemory {
        assert_eq!(
            hw_global_stores, expected_global_stores,
            "{name} global store publication"
        );
        assert_eq!(
            hw_reads,
            reference_reads.into_values().collect::<Vec<_>>(),
            "{name} request issue"
        );
        let waits: Vec<_> = sw
            .trace
            .iter()
            .filter_map(|record| match record.event {
                TraceKind::WaitPublication { sequence } => Some((record.cycle, sequence)),
                _ => None,
            })
            .collect();
        assert_eq!(hw_waits, waits, "{name} wait publication");
        assert_eq!(
            hw_responses,
            responses
                .iter()
                .map(|r| (
                    r.cycle,
                    u128::from(r.tag),
                    r.generation,
                    u128::from(r.accepted)
                ))
                .collect::<Vec<_>>(),
            "{name} response decisions"
        );
        let reference_fault = match &sw.stop {
            ExecutionStop::Architectural(f) => f
                .external
                .map(|r| (u128::from(r.tag.index), r.tag.generation)),
            _ => None,
        };
        assert_eq!(
            external_fault, reference_fault,
            "{name} saved asynchronous failure identity"
        );
        let ctx = &sw.snapshot.contexts[0];
        let bank = ctx.suspended.as_ref().map_or(&ctx.bank, |s| &s.bank);
        let mut requests: Vec<_> = bank
            .requests
            .iter()
            .map(|r| {
                let (status, value) = match &r.outcome {
                    None => (1, 0),
                    Some(RequestOutcome::Success(bytes)) => (
                        2,
                        u128::from(u64::from_le_bytes(bytes.as_slice().try_into().unwrap())),
                    ),
                    Some(RequestOutcome::Error { confirmed }) => {
                        assert_eq!(*confirmed, 0);
                        (3, 0)
                    }
                };
                (
                    u128::from(r.key.tag.index),
                    r.key.tag.generation,
                    r.key.sequence,
                    status,
                    value,
                    u128::from(r.progress.irreversible),
                )
            })
            .collect();
        requests.sort_unstable();
        assert_eq!(live_reads, requests, "{name} live tag state");
    }
    expected_writes.sort_unstable();
    hw_writes.sort_unstable();
    if hw_writes != expected_writes {
        let first = hw_writes
            .iter()
            .zip(&expected_writes)
            .position(|(hw, sw)| hw != sw)
            .unwrap_or_else(|| hw_writes.len().min(expected_writes.len()));
        panic!(
            "{name} writeback {first}: RTL {:?} ({} total), reference {:?} ({} total)",
            hw_writes.get(first),
            hw_writes.len(),
            expected_writes.get(first),
            expected_writes.len(),
        );
    }
    if matches!(
        fetch,
        FetchProfile::StoreBuffer
            | FetchProfile::Poison
            | FetchProfile::AliasCapture
            | FetchProfile::TrapRecord
            | FetchProfile::HandlerDispatch
            | FetchProfile::RepairWindow
            | FetchProfile::CheckedReturn
    ) {
        assert_eq!(hw_stores, expected_stores, "{name} store publication order");
    }
    // Disjoint stores visible at the same boundary have no architectural order.
    expected_stores.sort_unstable();
    hw_stores.sort_unstable();
    if duplex {
        hw_dma_local.extend(hw_stores.into_iter().map(|(cycle, addr, count, data)| {
            (
                cycle,
                addr as u64,
                data.into_iter()
                    .flat_map(u64::to_le_bytes)
                    .take(count as usize)
                    .collect(),
            )
        }));
        hw_dma_local.sort();
        expected_dma_local.sort();
        assert_eq!(
            hw_dma_local, expected_dma_local,
            "{name} local publications"
        );
    } else {
        assert_eq!(hw_stores, expected_stores, "{name} store publications");
    }
    assert_eq!(cycles, Some(sw.snapshot.cores[0].cycle), "{name} cycles");
    let context = &sw.snapshot.contexts[0];
    let user_bank = context
        .suspended
        .as_ref()
        .map_or(&context.bank, |saved| &saved.bank);
    if fetch == FetchProfile::SoftwareCache {
        hw_cache_lines.sort_unstable_by_key(|line| (line.set, line.way));
        assert_eq!(
            hw_cache_config,
            Some(user_bank.cache_config),
            "{name} cache geometry"
        );
        assert_eq!(
            hw_cache_lines, user_bank.cache_lines,
            "{name} cache directory"
        );
        assert_eq!(
            hw_cache_requests,
            reference_cache_requests.into_values().collect::<Vec<_>>(),
            "{name} cache request order and capture"
        );
        let mut offered = std::collections::BTreeSet::new();
        for (cycle, tag, generation, source, bytes) in hw_cache_fetches {
            let capture = reference_cache_fetches
                .get(&(tag, generation))
                .expect("a fetched cache read must name an allocated miss");
            assert!(
                cycle > capture.issued,
                "{name} cache fetch before allocation"
            );
            assert_eq!(
                (source, bytes),
                (u128::from(capture.source), u128::from(capture.bytes)),
                "{name} cache fetch geometry"
            );
            if capture.dirty_victim {
                assert!(
                    sw.trace.iter().any(|record| record.cycle <= cycle
                        && matches!(&record.event,
                            TraceKind::External(ExternalEvent {
                                kind: EventKind::Progress { request, confirmed }, ..
                            }) if *request == capture.request && *confirmed == capture.bytes
                        )),
                    "{name} dirty victim read offered before the complete writeback at cycle {cycle}"
                );
            }
            offered.insert(capture.request.sequence);
        }
        for record in &sw.trace {
            if let TraceKind::WaitPublication { sequence } = record.event
                && reference_cache_fetches
                    .values()
                    .any(|capture| capture.request.sequence == sequence)
            {
                assert!(
                    offered.contains(&sequence),
                    "{name} published cache miss without a fabric offer"
                );
            }
        }
    }
    let bank = if let Some((target, pc, issued, ready, cause, address)) = dispatch.last().copied()
        && let Some(saved) = &context.suspended
    {
        let fault = &saved.fault;
        assert_eq!(
            (pc, issued, ready, cause, address),
            (
                fault.pc,
                fault.detected_cycle,
                fault.ready_cycle,
                fault.cause as u128,
                fault.bad_address
            )
        );
        assert_eq!(
            persisted_fault,
            Some((pc, issued, ready, cause, address)),
            "{name} retained original fault"
        );
        assert_eq!(shadow, saved.bank.registers, "{name} suspended registers");
        assert!(
            hw_issue.contains(&(ready + 1, target)),
            "{name} handler must issue one cycle after drain"
        );
        &context.bank
    } else {
        user_bank
    };
    if fetch == FetchProfile::CheckedReturn {
        let returned: Vec<_> = text
            .lines()
            .filter(|l| l.starts_with("CHECKED_RESUME "))
            .collect();
        assert_eq!(
            text.lines()
                .filter(|l| l.starts_with("STALE_RESUME_HELD "))
                .count(),
            returned.len(),
            "{name} stale-grant checks"
        );
        for line in returned {
            let fields: Vec<_> = line.split_ascii_whitespace().collect();
            let cycle = fields[1].parse::<u128>().unwrap();
            let eret = fields[2].parse::<usize>().unwrap();
            let epc = fields[3].parse::<usize>().unwrap();
            assert!(
                hw_issue.contains(&(cycle, eret)),
                "{name} verified eret issue"
            );
            assert!(
                hw_issue.contains(&(cycle + 1, epc)),
                "{name} one-cycle return fetch"
            );
        }
        for &(target, pc, issued, ready, cause, address) in &dispatch {
            assert!(
                sw.trace.iter().any(|record| match &record.event {
                    TraceKind::Fault(f) =>
                        (
                            f.pc,
                            f.detected_cycle,
                            f.ready_cycle,
                            f.cause as u128,
                            f.bad_address
                        ) == (pc, issued, ready, cause, address),
                    _ => false,
                }),
                "{name} original drain record"
            );
            assert!(
                hw_issue.contains(&(ready + 1, target)),
                "{name} handler entry"
            );
        }
    }
    expected_poison.sort_unstable();
    hw_poison.sort_unstable();
    assert_eq!(hw_poison, expected_poison, "{name} poisoned writebacks");
    assert_eq!(registers, bank.registers.scalar, "{name} registers");
    assert_eq!(
        scalar_poison, bank.registers.scalar_poison,
        "{name} scalar poison"
    );
    assert_eq!(
        vector_poison, bank.registers.vector_poison,
        "{name} vector poison"
    );
    assert_eq!(branches, bank.registers.branch, "{name} branch registers");
    assert_eq!(vectors, bank.registers.vector, "{name} vector registers");
    assert_eq!(
        std::array::from_fn(|i| predicates & (1 << i) != 0),
        bank.registers.predicate,
        "{name} predicates"
    );
    assert_eq!(counter, Some(bank.registers.lc), "{name} loop counter");
    assert_eq!(epilogue, Some(bank.registers.ec), "{name} epilogue counter");
    assert_eq!(rotation, Some(bank.registers.rrb), "{name} rotation base");
    if matches!(
        fetch,
        FetchProfile::StoreBuffer
            | FetchProfile::Poison
            | FetchProfile::AliasCapture
            | FetchProfile::TrapRecord
            | FetchProfile::HandlerDispatch
            | FetchProfile::RepairWindow
            | FetchProfile::CheckedReturn
    ) {
        let entries = user_bank.store_epoch.as_deref().unwrap_or(&[]);
        assert_eq!(ssb_count, Some(entries.len()), "{name} store epoch depth");
        assert_eq!(ssb, entries, "{name} store epoch in issue order");
        assert!(
            user_bank.commit.is_none(),
            "{name} ended before its commit drain"
        );
    }
    if matches!(
        fetch,
        FetchProfile::Rotating
            | FetchProfile::StoreBuffer
            | FetchProfile::Poison
            | FetchProfile::AliasCapture
            | FetchProfile::TrapRecord
            | FetchProfile::HandlerDispatch
            | FetchProfile::RepairWindow
            | FetchProfile::CheckedReturn
            | FetchProfile::AsyncMemory
    ) {
        assert_eq!(
            fetch_counts,
            Some(sw.snapshot.cores[0].fetch_counts),
            "{name} fetch requests"
        );
        assert_eq!(
            loop_enabled, user_bank.loop_buffer_enabled,
            "{name} loop enable"
        );
        assert_eq!(
            loop_interval, user_bank.loop_interval,
            "{name} loop interval"
        );
        assert_eq!(loop_words, user_bank.loop_words, "{name} loop buffer");
    }
    act.sort_by_key(|a| a.generation);
    if matches!(
        fetch,
        FetchProfile::HandlerDispatch | FetchProfile::RepairWindow | FetchProfile::CheckedReturn
    ) {
        assert_eq!(
            preparations.iter().flatten().count(),
            user_bank.preparations.len(),
            "{name} retained preparation count"
        );
        for p in &user_bank.preparations {
            let index = usize::from(p.slot);
            let remaining = p.ready_cycle.saturating_sub(cycles.unwrap());
            let words = if remaining == 0 {
                p.words.as_slice()
            } else {
                &[]
            };
            assert_eq!(
                preparations[index],
                Some((p.pc, remaining, words.len())),
                "{name} retained preparation metadata"
            );
            assert_eq!(
                &preparation_words[index][..words.len()],
                words,
                "{name} retained prepared bundle"
            );
        }
    }
    assert_eq!(act, user_bank.act, "{name} alias capture records");
    let local = sw
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    assert_eq!(memory, local.bytes, "{name} local memory");
    sw
}

pub fn local(base: u64, words: &[u32]) -> MemoryBytes {
    local_bytes(
        base,
        words.iter().flat_map(|word| word.to_le_bytes()).collect(),
    )
}

pub fn local_bytes(base: u64, bytes: Vec<u8>) -> MemoryBytes {
    MemoryBytes {
        space: AddressSpace::Local(0),
        base,
        bytes,
    }
}
