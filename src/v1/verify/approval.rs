//! The only approval constructor consumes fresh sealed analysis, never reports.
use super::{
    CheckedReport, VerificationOptions, VerificationResult as Result,
    analysis::{self, Budget},
    inputs::{AnalysisIdentity, AnalysisInputs},
    model::error,
};
use crate::v1::{image::InspectedImage, metadata::sha256, profile::MachineProfile};
use std::sync::Arc;
pub const FORMAT_VERSION: u32 = 1;
/// Enabled after the source-bound obligation qualification passed.
pub const PRODUCTION_APPROVAL_ENABLED: bool = true;
#[derive(Clone, Debug)]
pub struct VerifiedImage {
    core: Option<u8>,
    image: Arc<InspectedImage>,
    deployment: AnalysisIdentity,
}
impl VerifiedImage {
    pub fn core(&self) -> Option<u8> {
        self.core
    }
    pub fn image(&self) -> &InspectedImage {
        &self.image
    }
    pub fn deployment_identity(&self) -> AnalysisIdentity {
        self.deployment
    }
}
/// Reports cannot be converted into approval.
/// ```compile_fail
/// use strata64::v1::verify::{CheckedReport, VerifiedDeployment};
/// fn forge(report: CheckedReport) -> VerifiedDeployment { report.into() }
/// ```
/// ```compile_fail
/// use strata64::v1::{image::InspectedImage, verify::VerifiedDeployment};
/// fn forge(image: InspectedImage) -> VerifiedDeployment { image.into() }
/// ```
#[derive(Clone, Debug)]
pub struct VerifiedDeployment {
    identity: AnalysisIdentity,
    digest: [u8; 32],
    images: Vec<VerifiedImage>,
    profile: Arc<MachineProfile>,
    evidence: Arc<CheckedReport>,
    control_proposals: Arc<[super::inputs::ControlProposal]>,
}
impl VerifiedDeployment {
    pub fn identity(&self) -> AnalysisIdentity {
        self.identity
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn images(&self) -> &[VerifiedImage] {
        &self.images
    }
    pub fn profile(&self) -> &MachineProfile {
        &self.profile
    }
    pub fn evidence(&self) -> &CheckedReport {
        &self.evidence
    }
    /// Exact control sites checked as part of this deployment identity.
    pub fn control_proposals(&self) -> &[super::inputs::ControlProposal] {
        &self.control_proposals
    }
    pub fn solver(&self) -> super::ProofSolver {
        super::ProofSolver::Builtin
    }
    pub fn format_version(&self) -> u32 {
        FORMAT_VERSION
    }
}
/// Authoritative verification entry. A successful result owns the exact
/// inspected images, profile and freshly checked joint-deployment evidence.
pub fn verify_v1(
    inputs: &AnalysisInputs<'_>,
    options: &VerificationOptions,
) -> Result<VerifiedDeployment> {
    let candidate = construct(inputs, options).map_err(|e| inputs.attribute(e))?;
    if !PRODUCTION_APPROVAL_ENABLED {
        return Err(error(
            "approval gate",
            &format!(
                "V1 full-verifier completion gate remains closed: independently checked {} joint states for {} image(s); no execution approval generated",
                candidate.evidence.unified_states,
                candidate.images.len()
            ),
            "complete final verifier acceptance; inspection and analysis summaries are not execution authority",
        ));
    }
    Ok(candidate)
}
/// Non-authoritative diagnostic projection from the same admission pipeline.
pub fn check_v1(
    inputs: &AnalysisInputs<'_>,
    options: &VerificationOptions,
) -> Result<CheckedReport> {
    Ok((*construct(inputs, options)
        .map_err(|e| inputs.attribute(e))?
        .evidence)
        .clone())
}
/// JSON is evidence for review, never a loadable approval token.
pub fn summary(inputs: &AnalysisInputs<'_>, report: &CheckedReport) -> crate::v1::metadata::Json {
    use crate::v1::metadata::{Json, hex};
    let object = |fields: Vec<(&str, Json)>| {
        Json::Object(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    };
    object(vec![
        ("execution_approval", Json::Bool(false)),
        ("approval_format", Json::Number(FORMAT_VERSION as u64)),
        ("identity", Json::String(hex(&inputs.identity().digest()))),
        (
            "profile_digest",
            Json::String(hex(&inputs.profile().hash())),
        ),
        ("solver", Json::String("builtin".into())),
        (
            "state_model_revision",
            Json::Number(report.state_model_revision as u64),
        ),
        (
            "checker_revision",
            Json::Number(report.checker_revision as u64),
        ),
        (
            "contract_format",
            Json::Number(super::contracts::FORMAT_VERSION as u64),
        ),
        ("checked_edges", Json::Number(report.checked_edges as u64)),
        (
            "images",
            Json::Array(
                inputs
                    .members()
                    .iter()
                    .map(|(core, i)| {
                        object(vec![
                            ("core", core.map_or(Json::Null, |c| Json::Number(c as u64))),
                            ("sha256", Json::String(hex(&i.digest()))),
                            (
                                "calls",
                                Json::Number(i.structure().control().calls.len() as u64),
                            ),
                            (
                                "returns",
                                Json::Number(i.structure().control().returns.len() as u64),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "required_dynamic_checks",
            Json::Array(
                report
                    .dynamic_checks
                    .iter()
                    .map(|d| {
                        object(vec![
                            ("core", Json::Number(d.context.core as u64)),
                            ("thread", Json::Number(d.context.thread as u64)),
                            ("pc", Json::Number(d.pc as u64)),
                            ("kind", Json::String(format!("{:?}", d.kind))),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "core_writeback_envelopes",
            Json::Array(
                report
                    .core_writeback_envelopes
                    .iter()
                    .map(|core| {
                        Json::Array(
                            core.iter()
                                .map(|resource| {
                                    Json::Array(
                                        resource.iter().map(|n| Json::Number(*n as u64)).collect(),
                                    )
                                })
                                .collect(),
                        )
                    })
                    .collect(),
            ),
        ),
    ])
}
fn construct(
    inputs: &AnalysisInputs<'_>,
    options: &VerificationOptions,
) -> Result<VerifiedDeployment> {
    let mut budget = Budget::new(options)?;
    let checked = analysis::analyze_model_budget(inputs, &mut budget)?;
    checked.resume_contracts.validate_persisted(inputs)?;
    if let Some(policy) = checked.policies.first() {
        return Err(error(
            "unsupported obligation",
            policy,
            "resolve the obligation and repeat joint verification",
        ));
    }
    let members = inputs.members();
    let bytes = inputs.estimated_bytes();
    let evidence_bytes = checked.entries.len().saturating_mul(1024)
        + checked
            .contexts
            .iter()
            .map(|c| c.evidence.dynamic.len() * 128)
            .sum::<usize>();
    budget.charge(1 + bytes.div_ceil(64) + checked.entries.len())?;
    budget.replace_memory(
        0,
        bytes
            .saturating_mul(3)
            .saturating_add(evidence_bytes)
            .saturating_add(inputs.profile().bytes().len() * 4),
    )?;
    if bytes.saturating_add(evidence_bytes) > budget.working_limit {
        return Err(error(
            "approval memory",
            "snapshot construction exceeds working limit",
            "increase explicit memory limits or reduce deployment",
        ));
    }
    let identity = inputs.identity();
    let mut binding = identity.digest().to_vec();
    for revision in [
        FORMAT_VERSION,
        super::state::MODEL_REVISION,
        super::checker::REVISION,
        super::contracts::FORMAT_VERSION,
    ] {
        binding.extend(revision.to_le_bytes());
    }
    binding.extend(b"builtin");
    binding.extend(concat!("strata64-", env!("CARGO_PKG_VERSION")).as_bytes());
    Ok(VerifiedDeployment {
        identity,
        digest: sha256(&binding),
        images: members
            .into_iter()
            .map(|(core, image)| VerifiedImage {
                core,
                image: Arc::new(image.clone()),
                deployment: identity,
            })
            .collect(),
        profile: Arc::new(inputs.profile().clone()),
        evidence: Arc::new(super::report(checked)),
        control_proposals: Arc::from(inputs.proposals()),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::v1::verify::tests::fixture;
    #[test]
    fn private_constructor_and_public_verifier_seal_checked_bytes() {
        let p = MachineProfile::reference();
        let image = fixture::state_model_image("{movi 8,0,7}\n{halt 0,0,0}", 0, false, 5);
        let input = AnalysisInputs::new(&image, &p).unwrap();
        let candidate = construct(&input, &Default::default()).unwrap();
        assert_eq!(candidate.images()[0].image().digest(), image.digest());
        assert_eq!(candidate.identity(), input.identity());
        assert_eq!(
            candidate.evidence().resume_contracts.identity(),
            candidate.identity()
        );
        let public = verify_v1(&input, &Default::default());
        if PRODUCTION_APPROVAL_ENABLED {
            assert_eq!(public.unwrap().digest(), candidate.digest());
            let changed = fixture::state_model_image("{movi 8,0,8}\n{halt 0,0,0}", 0, false, 5);
            let changed_input = AnalysisInputs::new(&changed, &p).unwrap();
            let changed_approval = verify_v1(&changed_input, &Default::default()).unwrap();
            assert_ne!(changed_approval.identity(), candidate.identity());
            assert_ne!(changed_approval.digest(), candidate.digest());
            assert_eq!(changed_approval.profile().hash(), p.hash());
        } else {
            assert_eq!(public.unwrap_err().obligation, "approval gate");
        }
        for options in [
            VerificationOptions {
                max_expansions: 1,
                ..Default::default()
            },
            VerificationOptions {
                max_retained_bytes: 1,
                ..Default::default()
            },
            VerificationOptions {
                max_transition_bytes: 1,
                ..Default::default()
            },
            VerificationOptions {
                solver: super::super::ProofSolver::External,
                ..Default::default()
            },
        ] {
            let Err(err) = verify_v1(&input, &options) else {
                panic!("invalid options approved");
            };
            assert_ne!(err.obligation, "approval gate");
        }
        println!(
            "V1_APPROVAL_SEAL positives=1 budget_solver_rejections=4 production_gate={PRODUCTION_APPROVAL_ENABLED}"
        );
    }
    #[test]
    fn approval_keeps_dynamic_fault_checks_and_rejects_undischarged_installation() {
        let stable = {
            let p = MachineProfile::reference();
            let image = fixture::state_model_image(
                "{movi 1,0,1}\n{ld.lsd 8,1,0}\n{nop.n 0,0,3}\n{halt 0,0,0}",
                0,
                false,
                5,
            );
            let input = AnalysisInputs::new(&image, &p).unwrap();
            let admit = if PRODUCTION_APPROVAL_ENABLED {
                verify_v1
            } else {
                construct
            };
            admit(&input, &Default::default()).unwrap()
        };
        assert!(
            stable
                .evidence()
                .dynamic_checks
                .iter()
                .any(|c| c.kind == super::super::DynamicCheckKind::LocalBoundsAlignment)
        );
        let p = MachineProfile::reference();
        let words = crate::v1::assembly::assemble("{halt 0,0,0}", Default::default()).unwrap();
        let code: Vec<_> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let bytes = fixture::build(&words, None, b"[]", None, |m| {
            m.insert(
                "overlays".into(),
                fixture::a(vec![fixture::o(vec![
                    ("region_id", fixture::n(0)),
                    ("global_source", fixture::n(0)),
                    ("byte_count", fixture::n(4)),
                    (
                        "sha256",
                        fixture::s(&crate::v1::metadata::hex(&sha256(&[code[0] ^ 1]))),
                    ),
                    ("entry_targets", fixture::a(vec![fixture::n(0)])),
                ])]),
            );
        });
        let image = InspectedImage::parse(&bytes, &p).unwrap();
        let input = AnalysisInputs::new(&image, &p).unwrap();
        assert_eq!(
            verify_v1(&input, &Default::default())
                .unwrap_err()
                .obligation,
            "unsupported obligation"
        );
        let image =
            fixture::state_model_image("{mul 8,0,0}\n{mov 9,8,0}\n{halt 0,0,0}", 0, false, 5);
        assert!(
            verify_v1(
                &AnalysisInputs::new(&image, &p).unwrap(),
                &Default::default()
            )
            .is_err()
        );
        println!(
            "V1_APPROVAL_BOUNDARY dynamic_fault_positives=1 static_rejections=1 overlay_rejections=1"
        );
    }
}
