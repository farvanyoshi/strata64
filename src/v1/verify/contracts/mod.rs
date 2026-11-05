//! Immutable checked contract evidence; no execution or repaired-state approval.
use super::{
    VerificationResult as Result,
    analysis::Budget,
    binding::ExecutionContentIdentity,
    checker::CheckedInvariants,
    inputs::{AnalysisIdentity, AnalysisInputs},
    kernel,
    model::error,
    state::{AnalysisState, EntryKind},
};
use crate::v1::{
    deployment::ContextId,
    metadata::{Json, hex, sha256},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
pub(super) mod encode;
pub const FORMAT_VERSION: u32 = 6;
fn o<const N: usize>(fields: [(&str, Json); N]) -> Json {
    Json::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}
fn n(x: usize) -> Json {
    Json::Number(x as u64)
}
fn string(s: &str) -> Json {
    Json::String(s.into())
}
fn ctx(c: ContextId) -> Json {
    Json::Array(vec![n(c.core as usize), n(c.thread as usize)])
}
fn digest(d: [u8; 32]) -> Json {
    string(&hex(&d))
}
#[derive(Clone)]
pub struct ResumeContract {
    core: Option<u8>,
    handler_pc: usize,
    digest: [u8; 32],
    bytes: Arc<[u8]>,
    entries: usize,
    resumes: usize,
}
impl std::fmt::Debug for ResumeContract {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResumeContract")
            .field("handler_pc", &self.handler_pc)
            .field("digest", &hex(&self.digest))
            .field("entries", &self.entries)
            .field("resumes", &self.resumes)
            .finish()
    }
}
impl ResumeContract {
    pub fn core(&self) -> Option<u8> {
        self.core
    }
    pub fn handler_pc(&self) -> usize {
        self.handler_pc
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn canonical_bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn entry_count(&self) -> usize {
        self.entries
    }
    pub fn resume_count(&self) -> usize {
        self.resumes
    }
}
#[derive(Clone)]
pub struct DerivedResumeContracts {
    identity: AnalysisIdentity,
    binding: ExecutionContentIdentity,
    contracts: Vec<ResumeContract>,
    facts: Arc<BTreeMap<[u8; 32], Vec<u8>>>,
    pub(super) runtime: Arc<Vec<RuntimeAlternative>>,
    recovery: super::resume::RecoveryPolicyEvidence,
    pub(super) runtime_host: Arc<Vec<HostAlternative>>,
}
#[derive(Clone)]
pub(super) struct HostAlternative {
    pub transition: kernel::HostResumeTransition,
    pub source: AnalysisState,
    pub digest: [u8; 32],
    pub kind: super::resume::ResumeKind,
    pub bytes: Arc<[u8]>,
}
#[derive(Clone)]
pub(super) struct RuntimeAlternative {
    pub transition: kernel::ResumeTransition,
    pub source: AnalysisState,
    pub kind: super::resume::ResumeKind,
}
impl std::fmt::Debug for DerivedResumeContracts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DerivedResumeContracts")
            .field("binding", &self.binding)
            .field("contracts", &self.contracts)
            .field("fact_count", &self.facts.len())
            .finish()
    }
}
impl DerivedResumeContracts {
    pub fn host_contract_count(&self) -> usize {
        self.runtime_host.len()
    }
    pub fn host_contracts(&self) -> impl Iterator<Item = (ContextId, usize, [u8; 32], &[u8])> {
        self.runtime_host.iter().map(|a| {
            (
                a.transition.context,
                a.transition.epc,
                a.digest,
                a.bytes.as_ref(),
            )
        })
    }
    pub fn recovery_policy(&self) -> &super::resume::RecoveryPolicyEvidence {
        &self.recovery
    }
    pub fn identity(&self) -> AnalysisIdentity {
        self.identity
    }
    pub fn execution_identity(&self) -> ExecutionContentIdentity {
        self.binding
    }
    pub fn contracts(&self) -> &[ResumeContract] {
        &self.contracts
    }
    pub fn fact_count(&self) -> usize {
        self.facts.len()
    }
    pub fn fact_bytes(&self, digest: [u8; 32]) -> Option<&[u8]> {
        self.facts.get(&digest).map(Vec::as_slice)
    }
    pub fn facts(&self) -> impl Iterator<Item = ([u8; 32], &[u8])> {
        self.facts
            .iter()
            .map(|(hash, bytes)| (*hash, bytes.as_slice()))
    }
    /// Check every persisted handler claim against these independently derived
    /// contracts. Exact input identity is still required after editing claims.
    pub fn validate_persisted(&self, inputs: &AnalysisInputs<'_>) -> Result<()> {
        // Exact identity already covers every immutable input of the content
        // projection. Do not repeat large unbudgeted image hashes here.
        if inputs.identity() != self.identity {
            return Err(error(
                "resume contract binding",
                "contract evidence belongs to different inspected inputs",
                "re-inspect and recheck the exact image after editing its manifest",
            ));
        }
        if inputs
            .members()
            .iter()
            .map(|(_, i)| i.handlers().len())
            .sum::<usize>()
            != self.contracts.len()
        {
            return Err(error(
                "resume metadata",
                "handler declaration count differs",
                "regenerate every handler digest",
            ));
        }
        for (scope, image) in inputs.members() {
            for claim in image.handlers() {
                let derived = self
                    .contracts
                    .iter()
                    .find(|c| c.core == scope && c.handler_pc == claim.pc)
                    .ok_or_else(|| {
                        error(
                            "resume metadata",
                            "assigned handler contract absent",
                            "derive joint contracts",
                        )
                    })?;
                if claim.claimed_resume_digest != derived.digest {
                    return Err(error(
                        "resume metadata",
                        &format!(
                            "handler PC {} digest does not match checked contract {}",
                            claim.pc,
                            hex(&derived.digest)
                        ),
                        "derive metadata with resume-contracts-v1, then re-inspect and recheck the resulting image",
                    ));
                }
            }
        }
        Ok(())
    }
    pub fn metadata(&self) -> Json {
        self.metadata_for_core(None)
    }
    pub fn metadata_for_core(&self, core: Option<u8>) -> Json {
        Json::Array(
            self.contracts
                .iter()
                .filter(|c| c.core == core)
                .map(|c| {
                    o([
                        ("pc", n(c.handler_pc)),
                        ("resume_contract_digest", digest(c.digest)),
                    ])
                })
                .collect(),
        )
    }
}
#[derive(Default)]
struct Builder {
    entries: BTreeSet<(ContextId, [u8; 32])>,
    resumes: BTreeSet<(kernel::ResumeTransition, [u8; 32], [u8; 32])>,
}
struct Catalog {
    facts: BTreeMap<[u8; 32], Vec<u8>>,
    // Addresses are used only to memoize immutable checked nodes, never encoded.
    memo: BTreeMap<usize, [u8; 32]>,
    binding: ExecutionContentIdentity,
}
fn header(binding: ExecutionContentIdentity) -> Json {
    o([
        ("format", string("strata64-resume-contract")),
        ("version", n(FORMAT_VERSION as usize)),
        (
            "execution_content_version",
            n(binding.format_version() as usize),
        ),
        ("execution_content_digest", digest(binding.digest())),
        (
            "state_model_revision",
            n(super::state::MODEL_REVISION as usize),
        ),
        ("checker_revision", n(super::checker::REVISION as usize)),
        ("solver", string("builtin")),
        (
            "tool",
            string(concat!("strata64-", env!("CARGO_PKG_VERSION"))),
        ),
    ])
}
impl Catalog {
    fn intern(&mut self, s: &AnalysisState, budget: &mut Budget) -> Result<[u8; 32]> {
        let node = s as *const AnalysisState as usize;
        if let Some(hash) = self.memo.get(&node) {
            return Ok(*hash);
        }
        let estimate = s.estimated_bytes();
        if estimate.saturating_mul(4) > budget.working_limit {
            return Err(error(
                "resume encoding memory",
                "canonical state scratch exceeds the explicit working limit",
                "simplify the joint state or increase the explicit limit",
            ));
        }
        budget.charge(1 + estimate / 256)?;
        let state = encode::state(s)?;
        let bytes = o([("header", header(self.binding)), ("state", state)]).canonical();
        budget.charge(1 + bytes.len().div_ceil(64))?;
        if bytes.len().saturating_mul(4) > budget.working_limit {
            return Err(error(
                "resume encoding memory",
                "canonical bytes exceed the explicit working limit",
                "reduce the contract fact size",
            ));
        }
        let hash = sha256(&bytes);
        if let Some(previous) = self.facts.get(&hash) {
            if *previous != bytes {
                return Err(error(
                    "resume fact identity",
                    "different facts have the same content digest",
                    "reject this derivation",
                ));
            }
        } else {
            budget.replace_memory(0, bytes.len().saturating_mul(3).saturating_add(256))?;
            self.facts.insert(hash, bytes);
        }
        budget.replace_memory(0, 128)?;
        self.memo.insert(node, hash);
        Ok(hash)
    }
}
pub(super) fn derive(
    checked: &CheckedInvariants<'_>,
    inputs: &AnalysisInputs<'_>,
    budget: &mut Budget,
) -> Result<DerivedResumeContracts> {
    budget.charge(1)?;
    if checked.identity() != inputs.identity() {
        return Err(error(
            "resume contract binding",
            "checked invariants belong to different inspected inputs",
            "recheck the exact image and deployment before deriving contracts",
        ));
    }
    let members = inputs.members();
    let binding_work: usize = members
        .iter()
        .map(|(_, image)| {
            let control = image.structure().control();
            image.regions().iter().map(|r| r.bytes.len()).sum::<usize>()
                + (control.calls.len()
                    + control.returns.len()
                    + control.preparations.len()
                    + control.indirect.len())
                    * 24
                + image.regions().len() * 256
                + image.handlers().len() * 32
                + image
                    .overlays()
                    .iter()
                    .map(|o| 128 + o.entry_targets.len() * 24)
                    .sum::<usize>()
        })
        .sum();
    if binding_work.saturating_mul(3) > budget.working_limit {
        return Err(error(
            "resume binding memory",
            "execution-content hashing exceeds the explicit working limit",
            "increase the explicit memory limit or reduce image size",
        ));
    }
    budget.charge(1 + binding_work.div_ceil(64))?;
    let binding = inputs.execution_content_identity();
    let builder_bytes = members
        .iter()
        .map(|(_, i)| i.handlers().len())
        .sum::<usize>()
        .saturating_mul(512);
    if builder_bytes > budget.working_limit {
        return Err(error(
            "resume contract memory",
            "handler catalog exceeds the explicit working limit",
            "reduce handler declarations or raise the explicit limit",
        ));
    }
    budget.replace_memory(0, builder_bytes)?;
    let mut builders: BTreeMap<_, Builder> = members
        .iter()
        .flat_map(|(scope, image)| {
            image
                .handlers()
                .iter()
                .map(move |h| ((*scope, h.pc), Builder::default()))
        })
        .collect();
    let mut catalog = Catalog {
        facts: BTreeMap::new(),
        memo: BTreeMap::new(),
        binding,
    };
    let mut runtime = Vec::new();
    let mut runtime_host = Vec::new();
    let recovery = super::resume::policy::derive(checked, inputs, budget)?;
    if !builders.is_empty() {
        for state in checked.joint() {
            budget.charge(1 + state.contexts.len())?;
            if let Some(id) = kernel::issuing_context(state, inputs) {
                let c = &state.contexts[&id];
                if c.entry == EntryKind::HandlerAfterDrain && c.bank.handler {
                    let handler = c
                        .suspended
                        .as_ref()
                        .and_then(|u| u.handler_entry)
                        .ok_or_else(|| {
                            error(
                                "resume contract origin",
                                "handler first issue has no original entry",
                                "retain checked dispatch provenance",
                            )
                        })?;
                    let hash = catalog.intern(state, budget)?;
                    let builder = builders
                        .get_mut(&(inputs.handler_scope(id.core), handler))
                        .ok_or_else(|| {
                            error(
                                "resume contract origin",
                                "handler entry is undeclared",
                                "declare its checked supervisor entry",
                            )
                        })?;
                    if builder.entries.insert((id, hash)) {
                        budget.replace_memory(0, 512)?;
                    }
                }
            }
        }
        for edge in checked.resumes() {
            budget.charge(1)?;
            if edge.source.estimated_bytes().saturating_mul(4) > budget.working_limit {
                return Err(error(
                    "resume matching memory",
                    "retained typed return fact exceeds the working limit",
                    "reduce the joint fact size or increase the explicit limit",
                ));
            }
            budget.replace_memory(0, edge.source.estimated_bytes().saturating_add(256))?;
            runtime.push(RuntimeAlternative {
                transition: edge.transition,
                source: edge.source.clone(),
                kind: super::resume::policy::classify(edge.source, edge.transition, inputs)?,
            });
            let source = catalog.intern(edge.source, budget)?;
            let target = catalog.intern(edge.target, budget)?;
            let builder = builders
                .get_mut(&(
                    inputs.handler_scope(edge.transition.context.core),
                    edge.transition.handler_entry,
                ))
                .ok_or_else(|| {
                    error(
                        "resume contract origin",
                        "return has no declared original handler",
                        "retain original handler provenance across TVEC writes",
                    )
                })?;
            if builder.resumes.insert((edge.transition, source, target)) {
                budget.replace_memory(0, 1024)?;
            }
        }
    }
    let mut contracts = vec![];
    for edge in checked.host_resumes() {
        budget.charge(1)?;
        if edge.source.estimated_bytes().saturating_mul(4) > budget.working_limit {
            return Err(error(
                "resume matching memory",
                "typed host return fact exceeds working memory",
                "reduce the joint state or increase the explicit limit",
            ));
        }
        let source = catalog.intern(edge.source, budget)?;
        let target = catalog.intern(edge.target, budget)?;
        let t = edge.transition;
        let c = &edge.source.contexts[&t.context];
        let u = c.suspended.as_ref().unwrap();
        let kind = if u.wait.is_some() {
            super::resume::ResumeKind::OriginalWait
        } else if matches!(u.execution, super::state::Execution::Delay(_)) {
            super::resume::ResumeKind::ExplicitDelay
        } else {
            super::resume::ResumeKind::InstructionRetry
        };
        let bytes = o([
            ("header", header(binding)),
            ("kind", string("host-retry")),
            ("context", ctx(t.context)),
            ("PC", n(t.epc)),
            ("source", digest(source)),
            ("target", digest(target)),
        ])
        .canonical();
        budget.charge(1 + bytes.len().div_ceil(64))?;
        budget.replace_memory(
            0,
            edge.source
                .estimated_bytes()
                .saturating_add(bytes.len().saturating_mul(3))
                .saturating_add(256),
        )?;
        runtime_host.push(HostAlternative {
            transition: t,
            source: edge.source.clone(),
            digest: sha256(&bytes),
            kind,
            bytes: bytes.into(),
        });
    }
    for ((core, handler_pc), builder) in builders {
        let records = builder.entries.len().saturating_add(builder.resumes.len());
        if records.saturating_mul(2048).saturating_add(4096) > budget.working_limit {
            return Err(error(
                "resume contract memory",
                "entry/return alternatives exceed the explicit working limit",
                "reduce reachable handler alternatives",
            ));
        }
        budget.charge(1 + records)?;
        let entries = Json::Array(
            builder
                .entries
                .iter()
                .map(|(id, hash)| o([("context", ctx(*id)), ("state", digest(*hash))]))
                .collect(),
        );
        let resumes = Json::Array(
            builder
                .resumes
                .iter()
                .map(|(t, source, target)| {
                    o([
                        ("context", ctx(t.context)),
                        ("issue_pc", n(t.issue_pc)),
                        ("EPC", n(t.epc)),
                        ("alternate", Json::Bool(t.alternate)),
                        ("source", digest(*source)),
                        ("target", digest(*target)),
                    ])
                })
                .collect(),
        );
        let bytes = o([
            ("header", header(binding)),
            ("handler_pc", n(handler_pc)),
            ("core", core.map_or(Json::Null, |core| n(core as usize))),
            ("entries", entries),
            ("resumes", resumes),
        ])
        .canonical();
        budget.charge(1 + bytes.len().div_ceil(64))?;
        budget.replace_memory(0, bytes.len().saturating_mul(3).saturating_add(256))?;
        contracts.push(ResumeContract {
            core,
            handler_pc,
            digest: sha256(&bytes),
            bytes: bytes.into(),
            entries: builder.entries.len(),
            resumes: builder.resumes.len(),
        });
    }
    Ok(DerivedResumeContracts {
        identity: inputs.identity(),
        binding,
        contracts,
        facts: Arc::new(catalog.facts),
        runtime: Arc::new(runtime),
        recovery,
        runtime_host: Arc::new(runtime_host),
    })
}
#[cfg(test)]
mod tests;
