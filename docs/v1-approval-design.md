# Step 4 deployment approval contract

One image is assigned to each enabled physical core; its contexts share that
instruction store. Different cores may use different bytes at the same PC.
Single-image analysis remains an adapter to the same joint proof relation.
Embedded deployments must match one canonical machine-wide deployment contract.
Image-local inspection and assigned entry validation are separate obligations.

All program, handler, annotation and staging lookups select the physical core's
image. Memory, ownership, mailboxes, scheduling and services remain joint state.
Neither independent per-image reports nor their combination authorizes execution.

Private immutable approval objects retain exact image/profile/deployment inputs,
derived control sets, checked entries, contracts, resource guarantees and required
dynamic checks. Their sole construction path consumes sealed checked analysis,
rejects unresolved obligations and validates persisted contracts. Public reports
and serialized digests cannot be converted into approval. Production approval
remains gated until final full-verifier acceptance; Step 4 tests exercise the
internal path without opening that gate.

Joint content identities exclude only persisted resume digest claims to avoid
circular hashing. Exact approval identities include those claims and every core
assignment. Changed members invalidate joint resume facts. Revisions must change
with the binding and contract semantics. Builtin proof and existing budgets stay
the defaults. Overlay activation, installation epochs, runtime capture adapters
and both V1 engines remain later work; unresolved installation obligations reject.

Delivery order: inspected deployment and binding; image-aware joint transitions
and independent checking; contracts and immutable approval; CLI and diagnostics;
independent multi-image tests and complete source-bound acceptance. Completion
requires positive synchronization evidence and negative cross-image conflicts,
binding mutations and budget exhaustion, plus all existing regressions.

## Implemented interfaces and identities

`InspectedDeployment::parse` accepts a canonical JSON manifest, the exact profile
and a bounded file resolver. `from_files` and `from_images` are in-memory adapters.
Assignments are sorted unique core numbers and must equal the enabled core set.
Each member must use the same exact embedded deployment bytes and profile. Each
assigned core must have its ELF entry among that core's enabled bootstrap entries.
Other cores' entries are not roots of the member's instruction graph. The legacy
single-image parser retains its stricter all-entry behavior.

The manifest has exactly `version` (1), `profile_digest`, `deployment` (the existing
canonical deployment object), and `images` (sorted `{core,path,sha256}` objects).
All image digests are required. CLI paths resolve relative to the manifest; paths
are locators and are deliberately excluded from approval identities. File bounds
remain 16 MiB per image and 1 MiB per deployment manifest. At most the profile's
core count may be assigned. Noncanonical JSON, extra keys, incompatible contracts
and duplicate, disabled, missing or out-of-profile assignments reject.

`AnalysisInputs::deployment_inputs` selects the joint environment. Internal
per-core views change only code, annotations and handler lookup, preserving the
same exact joint identity and all shared resources. No core's proof can establish
another core's claim merely by matching its PC. Disabled cores retain their idle
scheduling opportunities without needing images. `ifetch` remains staging into
its issuing core's inactive instruction store; it cannot activate executable bytes.

State model 10, checker 12, execution-content format 2 and resume-contract format
6 bind the changed environment. A joint content digest hashes the ordered core
assignments and each member's content projection. The projection excludes only
persisted resume claims and irrelevant ELF layout, preventing a digest fixed
point. Exact image digests include the claims. Regenerating handler claims changes
the exact deployment identity and requires reanalysis of every member together.
Contracts and handler policy catalogs use `(core, PC)` keys for joint deployments;
legacy single-image catalogs retain a shared image scope. Use
`metadata_for_core(Some(core))` when authoring a joint member's handler metadata.

`verify::verify_v1` is the only public approval entry. `VerifiedDeployment` and
`VerifiedImage` have no public constructors, deserializers, setters or report
conversions. The private constructor freshly checks invariants, annotations,
policies and persisted contracts; it cannot consume a supplied `CheckedReport`.
It owns immutable image/profile snapshots and checked evidence, including dynamic
checks, resource envelopes, entries and resume contracts. A member's approval is
bound to its whole deployment. Cloning a diagnostic report does not grant authority.
Approval digests also bind format, state/checker/contract and tool versions and the
builtin solver identity. Input storage, analysis, checking, contract derivation
and approval construction share explicit expansion and memory limits. Conservative
storage estimates include decoded code and metadata, not only payload bytes.

`approval::check_v1` exposes a non-authoritative report from that same admission
pipeline. `verify-v1 IMAGE_OR_MANIFEST` prints a deterministic canonical summary
and exits unsuccessfully while production approval remains gated. The summary
contains input/profile/member identities, revisions, derived target counts,
writeback envelopes and required dynamic checks; it is not an approval file.
`resume-contracts-v1 IMAGE_OR_MANIFEST` emits member-specific handler claims under
`images` plus its existing legacy output. Its success means metadata was derived,
not that an image may run. Both commands support `--profile`,
`--proof-solver builtin|external`, `--max-expansions`, `--max-retained-bytes` and
`--max-transition-bytes`. External requests reject before input file reads.

## Step 4 obligation matrix

The source-bound `reports/v1-step4-gate.json` and log establish this milestone only
when all old and new acceptance stages pass. Historical Step 2/3 checkpoints keep
their original identities and are not rewritten as current proofs.

| Obligation | Enforcement/evidence | Rejection or limit |
|---|---|---|
| Exact core/image inputs | Deployment inspector and scoped image parser; different code/entries at identical PCs | Missing/duplicate/disabled assignments, wrong digests/profiles/contracts |
| Joint scheduling/resources | Existing single joint driver; 48 independent service-oracle cases, 44 accepted and 4 rejected | Eight isolated safe actors cannot authorize four colliding combined schedules |
| Code-specific facts | Core-local decoded bundles, predicates, generations, annotations and handlers | Wrong peer's range, stale proposal or handler claim cannot substitute |
| Remote ownership/leases | `V1_JOINT_HANDOFF` in both threading modes; existing A/C cache/error/interrupt cases retained | Missing protocol and wrong-core proposals reject; no extra ownership assumption |
| Complete concrete resumes | `V1_JOINT_RESUME`, matched returns on both cores at the same handler PC | Wrong peer state and stale joint binding reject; runtime adapters remain future work |
| Noncircular persisted facts | `V1_JOINT_CONTRACT`, claims regenerated and jointly rechecked | Swapped claims and changed member bytes reject |
| Independent value checking | 24 seeded literal programs and 24 forged counterparts | Expected values computed with independent concrete wrapping arithmetic |
| Immutable approval boundary | Private constructor tests, owned snapshots and two compile-fail public conversion tests | Reports/inspection cannot construct tokens; unresolved overlays and static hazards reject |
| Architectural faults | Constructor retains permitted local faults and explicit dynamic checks | Approval does not promise successful accesses or replace runtime checks |
| CLI and budgets | Relative-path tests, 16 CLI mutations, locator-equivalent identity | Exhaustion, unavailable solver, malformed metadata and stale files reject |
| Rollout | Public production approval constant remains false | Final full-verifier acceptance, installation and engine enforcement remain separate |

## Reproduction

Run `python3 scripts/check.py > build/check-v02.log 2>&1`, then sequentially run
`report_v1_foundation.py`, `report_v1_verifier.py --from-acceptance-log`,
`report_v1_step4.py`, and `package.py` from `scripts/`. The complete suite now has
34 stages, preserving all original 33 and adding the deployment CLI mutation stage.
No full-verifier completion or V1 engine/installer availability follows from this
milestone. Approval remains closed until the separate final verifier gate passes.
