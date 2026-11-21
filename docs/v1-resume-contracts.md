# Canonical resume-contract implementation

This Step 3D increment derives immutable, versioned contract evidence only from
the independently checked joint-state graph. Metadata validation does not grant
image approval. Checked recovery permissions and the
[concrete state matcher](v1-runtime-resume.md) now consume this evidence.

## Binding and origins

The suspension retains its original handler PC separately from writable TVEC,
and its original fault/interrupt PC separately from the pending restart PC.
Host-stopped suspensions have no handler PC. Format 3 retains per-set occupied-way
upper bounds added by model revision 7/checker revision 8. Immutable origins were introduced at state-model revision 5, followed by static
handler admission at checker revision 5. Historical Step 2 evidence remains bound
to its original source and versions.

Contract format 7 binds execution-content format 2, its digest, model/checker
revisions and builtin solver/tool identity. It excludes the exact ELF identity
from its canonical payload to avoid a digest fixed point. The owning evidence
object separately retains the exact analysis identity. A changed persisted claim
therefore requires re-inspection and rechecking before metadata validation.

## Complete facts and checked transitions

The checker retains an immutable borrow of all checked joint facts and records
checked `eret` edges with typed transition information. Inference's worklist,
predecessor annotations and public entry summaries cannot construct contracts.
Each handler contract lists checked first-issue handler entries and every checked
resume edge, with its context, issue site, requested EPC and retry/alternate kind.
An unused handler has an empty contract, which grants no entries or resume paths.
Every persisted handler digest must match, including unused declarations.

Each referenced state is a complete canonical JSON fact record. The contract
contains sorted content hashes referring to a private immutable fact catalog.
Those hashes bind the entire joint deployment: physical banks, ranges, congruences,
affine relationships, poison, dependencies, predicates, pending destinations and
ports, preparations, counters, requests and their captured operands/progress,
leases, cache/ACT/epochs, waits and original budgets, suspensions and discard
history, privilege, phase/owner, shared calendars, messages and ownership.
Alternative states remain a disjunction; contexts are never independently joined
to invent a new permitted deployment.

Nominal request labels are assigned through a checker-owned deterministic
definition traversal. References use that one correspondence, including retired
records, waits, messages and ownership receipts. Affine names are bank-scoped;
their canonical offsets are relative to their first occurrence, written as
canonical signed decimal strings. No inference normalization is called. The
complete key/enum/array definitions are in the [format reference](v1-resume-contract-format.md).
Numeric intervals are `[minimum,maximum,stride]`; countdowns retain both endpoints
and the complete residue mask. Enum variants have explicit format tags. Record
encoders destructure all fields so a future field cannot be silently omitted.

Derivation, canonicalization, hashing and retained fact bytes consume the common
expansion and memory budgets. Exhaustion returns no contract evidence. There is
no public constructor, certificate parser or API that accepts supplied facts as
authority. Read-only contract/fact bytes support review and metadata authoring.

The production analysis checks [static handler policy](v1-handler-policy.md) and
derives these contracts after invariant and annotation
checking. Strict analysis validates persisted claims before returning evidence;
the non-authoritative state-model API exposes mismatches as unresolved obligations
while making derived digests available for authoring. The public verifier checks
persisted claims before constructing approval for the deployment.

## Acceptance boundary

Require positive metadata regeneration across re-inspected images, arbitrary
consistent nominal/affine renaming, unused-handler claims, multiple contexts and
TVEC changes. Challenge complete-state encoding with mutations of every component,
and reject stale/tampered digests, changed input bindings, budget/memory exhaustion
and unchecked or malformed graph facts. Concrete repaired-state matching now uses one whole checked alternative.
These contracts do not promise rollback, fresh wait
budgets, exact native-call nesting or authorization to replay discarded work.

## API and metadata authoring

`CheckedReport.resume_contracts` is a private-constructor `DerivedResumeContracts`
with read-only handler contracts and a content-addressed fact catalog.
`validate_persisted` requires the same exact `AnalysisInputs` identity and checks
every declared digest. `resume_metadata_validated` distinguishes matching metadata
from authoring drafts. No public method can import a certificate or mutate facts.

```sh
cargo run --offline -- resume-contracts-v1 program.elf --proof-solver builtin
cargo run --offline -- verify-v1 program.elf --proof-solver builtin
```

The first command emits the derived `handlers` metadata plus its execution
binding, validation status and unresolved obligations. It does not edit the ELF
or emit an approval. Manifest/note digests must be rebuilt when claims are updated;
re-inspection and rechecking then validate the new exact image. The second command
validates claims strictly and runs the public static verifier. Both commands
support profile and proof-budget options. External solver selection reports
backend unavailability. Host-stopped repairs use the concrete matcher, with
engine capture adapters and return-boundary enforcement planned separately.

The current A/C increment uses model 8/checker 10/format 4. It adds complete
handoff/token, remote-cache, external-work and local-word publication facts.
The historical D checkpoint retains its original format-3 source binding.

The B/E increment uses model 9/checker 11/format 5 and includes complete nominal
origins, scaled aliases, predicate conditions, ordered store values, possible ACT
validity and counter-spill precision facts. Earlier checkpoints retain their
original source/version identities; current claims must be regenerated.

Model revision 16 and checker revision 19 use contract format 7. Earlier handler digests
must be rederived because DMA service facts now distinguish exact remainders
from bounded remainders that no pending response can use. Checker revision 17
also derived native return edges from checked b0 values. Revision 19 checks
constant shifts and masks with more precise range and alignment facts.
Revision 18 retains
checked affine relations when an abstract operand has a singleton range.
Concrete resume matching still uses exact captured values. Per-core handler
metadata and exact/noncircular joint bindings are documented in
[v1-approval-design.md](v1-approval-design.md).
