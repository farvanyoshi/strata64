//! Deterministic execution counts from an isolated, verified V1 replay.
use super::{
    cycle::CycleSimulator,
    deployment::ContextId,
    diagnostic::TagKind,
    execution::{
        AddressSpace, EventKind, ExecutionBinding, ExecutionStop, ExternalEvent, MemoryBytes,
        Replay, RequestKey, RequestOutcome, Scenario, TraceKind,
    },
    install::Installer,
    metadata::{Json, hex, sha256},
    verify::VerifiedDeployment,
};
use crate::Result;
use std::collections::BTreeMap;

pub const FORMAT_VERSION: u64 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextProfile {
    /// Executed bundle issues, indexed by syllable PC.
    pub bundle_issues: BTreeMap<usize, u64>,
    pub wait_publications: u64,
    /// Bytes in memory-publication events, including repeated writes.
    pub published_bytes: BTreeMap<AddressSpace, u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayProfile {
    pub binding: ExecutionBinding,
    pub deployment_digest: [u8; 32],
    pub image_digests: BTreeMap<u8, [u8; 32]>,
    pub scenario_digest: [u8; 32],
    pub contexts: BTreeMap<ContextId, ContextProfile>,
}

impl ReplayProfile {
    /// Canonical V1 JSON, ordered by context, PC and address space.
    pub fn canonical_json(&self) -> Vec<u8> {
        let id = self.binding.installation;
        object([
            ("version", Json::Number(FORMAT_VERSION)),
            (
                "execution_version",
                Json::Number(self.binding.version.into()),
            ),
            ("epoch", Json::String(id.epoch.to_string())),
            ("approval_sha256", digest_value(&id.approval)),
            ("profile_sha256", digest_value(&id.profile)),
            ("deployment_sha256", digest_value(&self.deployment_digest)),
            ("scenario_sha256", digest_value(&self.scenario_digest)),
            (
                "images",
                Json::Array(
                    self.image_digests
                        .iter()
                        .map(|(&core, digest)| {
                            object([
                                ("core", Json::Number(core.into())),
                                ("sha256", digest_value(digest)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "contexts",
                Json::Array(
                    self.contexts
                        .iter()
                        .map(|(id, counts)| {
                            let bundles = counts
                                .bundle_issues
                                .iter()
                                .map(|(&pc, &count)| {
                                    object([
                                        ("pc", Json::Number(pc as u64)),
                                        ("issues", Json::Number(count)),
                                    ])
                                })
                                .collect();
                            let publications = counts
                                .published_bytes
                                .iter()
                                .map(|(&space, &bytes)| {
                                    let (name, core) = match space {
                                        AddressSpace::Local(core) => ("local", Some(core)),
                                        AddressSpace::InstructionStaging(core) => {
                                            ("instruction_staging", Some(core))
                                        }
                                        AddressSpace::Shared => ("shared", None),
                                        AddressSpace::Dram => ("dram", None),
                                    };
                                    object([
                                        ("space", Json::String(name.into())),
                                        (
                                            "core",
                                            core.map_or(Json::Null, |n| Json::Number(n.into())),
                                        ),
                                        ("bytes", Json::Number(bytes)),
                                    ])
                                })
                                .collect();
                            object([
                                ("core", Json::Number(id.core.into())),
                                ("thread", Json::Number(id.thread.into())),
                                ("bundles", Json::Array(bundles)),
                                ("wait_publications", Json::Number(counts.wait_publications)),
                                ("publications", Json::Array(publications)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
        .canonical()
    }
}

fn object<const N: usize>(fields: [(&str, Json); N]) -> Json {
    Json::Object(
        fields
            .into_iter()
            .map(|(name, value)| (name.into(), value))
            .collect(),
    )
}

fn digest_value(digest: &[u8; 32]) -> Json {
    Json::String(hex(digest))
}

/// Run from a fresh installation and collect only fully consumed, halted replays.
/// A fault, invalid event schedule or exhausted boundary limit returns an error.
pub fn profile_replay(
    approval: VerifiedDeployment,
    initial_memory: Vec<MemoryBytes>,
    events: Vec<ExternalEvent>,
    max_boundaries: u64,
) -> Result<ReplayProfile> {
    let mut installer = Installer::new(CycleSimulator::default())?;
    let installed = installer.activate(approval)?;
    let deployment = installed.approval().images()[0].image().deployment();
    let scenario = Scenario {
        binding: ExecutionBinding::installed(&installed),
        initial_memory,
        events,
    };
    let mut replay = Replay::new(&scenario, &installed)?;
    replay.start(installer.backend_mut())?;
    let mut contexts: BTreeMap<_, ContextProfile> = deployment
        .entries()
        .iter()
        .map(|entry| (entry.context, ContextProfile::default()))
        .collect();

    for _ in 0..max_boundaries {
        let boundary = installer
            .backend_mut()
            .replay_step(&installed, &mut replay)?;
        for record in boundary.trace {
            let counts = contexts
                .get_mut(&record.context)
                .ok_or("profile trace has an unknown context")?;
            let (counter, amount) = match record.event {
                TraceKind::Issue { pc } => (counts.bundle_issues.entry(pc).or_default(), 1),
                TraceKind::WaitPublication { .. } => (&mut counts.wait_publications, 1),
                TraceKind::Publication(memory) => (
                    counts.published_bytes.entry(memory.space).or_default(),
                    memory.bytes.len() as u64,
                ),
                _ => continue,
            };
            *counter = counter
                .checked_add(amount)
                .ok_or("V1 profile counter overflow")?;
        }
        match boundary.stop {
            None => {}
            Some(ExecutionStop::Halted) => {
                replay.finish()?;
                return Ok(ReplayProfile {
                    binding: scenario.binding,
                    deployment_digest: deployment.hash(),
                    image_digests: contexts
                        .keys()
                        .filter_map(|id| {
                            installed
                                .image(id.core)
                                .map(|image| (id.core, image.digest()))
                        })
                        .collect(),
                    scenario_digest: scenario_digest(&scenario),
                    contexts,
                });
            }
            Some(stop) => return Err(format!("V1 profile replay stopped: {stop:?}")),
        }
    }
    Err("V1 profile replay exceeded its boundary limit".into())
}

// Hash length-framed descriptors in scenario order. Payloads use their SHA-256
// and length so the report and hash input need not copy initial memory.
fn scenario_digest(scenario: &Scenario) -> [u8; 32] {
    let mut bytes = b"STRATA64 replay profile scenario v1\0".to_vec();
    let binding = scenario.binding;
    bytes.extend(binding.version.to_le_bytes());
    bytes.extend(binding.installation.epoch.to_le_bytes());
    bytes.extend(binding.installation.approval);
    bytes.extend(binding.installation.profile);
    bytes.extend((scenario.initial_memory.len() as u64).to_le_bytes());
    for memory in &scenario.initial_memory {
        bytes.extend(match memory.space {
            AddressSpace::Local(core) => [0, core],
            AddressSpace::InstructionStaging(core) => [1, core],
            AddressSpace::Shared => [2, 0],
            AddressSpace::Dram => [3, 0],
        });
        bytes.extend(memory.base.to_le_bytes());
        hash_payload(&mut bytes, &memory.bytes);
    }
    bytes.extend((scenario.events.len() as u64).to_le_bytes());
    for event in &scenario.events {
        bytes.extend(event.cycle.to_le_bytes());
        match &event.kind {
            EventKind::Progress { request, confirmed } => {
                bytes.push(0);
                encode_request(&mut bytes, request);
                bytes.extend(confirmed.to_le_bytes());
            }
            EventKind::Response { request, outcome } => {
                bytes.push(1);
                encode_request(&mut bytes, request);
                match outcome {
                    RequestOutcome::Success(payload) => {
                        bytes.push(0);
                        hash_payload(&mut bytes, payload);
                    }
                    RequestOutcome::Error { confirmed } => {
                        bytes.push(1);
                        bytes.extend(confirmed.to_le_bytes());
                    }
                }
            }
            EventKind::InterruptLevel {
                context,
                line,
                high,
            } => {
                bytes.extend([2, context.core, context.thread, *line, u8::from(*high)]);
            }
        }
    }
    sha256(&bytes)
}

fn hash_payload(bytes: &mut Vec<u8>, data: &[u8]) {
    bytes.extend((data.len() as u64).to_le_bytes());
    bytes.extend(sha256(data));
}

fn encode_request(bytes: &mut Vec<u8>, request: &RequestKey) {
    let bank = match request.tag.bank {
        TagKind::Async => 0,
        TagKind::Dma => 1,
    };
    bytes.extend([
        request.context.core,
        request.context.thread,
        bank,
        request.tag.index,
    ]);
    bytes.extend(request.tag.generation.to_le_bytes());
    bytes.extend(request.sequence.to_le_bytes());
}
