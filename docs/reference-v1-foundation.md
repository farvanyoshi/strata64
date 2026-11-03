# V1 shared foundation: implemented interfaces and limits

This is Phase1 of the [four-phase reference-engine implementation](reference-v1-progress.md).
The V1 namespace has complete structural instruction coverage but **does not yet
provide full deployment approval or V1 engine execution**. Legacy scalar tools,
profiles and both legacy engines keep their current behavior.

The specification-inconsistency and decoder/ISA-representation sections are now
closed after a scoped consistency audit. Full verification and shared execution
interfaces remain in progress; see the section table in reference-v1-progress.md.

## Instruction and field tools

`v1::Instruction::new` validates encoded operand fields and extension payloads.
Its typed descriptor retains immediate/address/type/mode/accumulator/tag forms.
`accesses()` and `resources()` describe explicit/implicit operands for verifier
inspection; they are not execution helpers. Destination readiness distinguishes
post-increment base writes from data writes and identifies physical stage writes.

The lossless field syntax uses encoded **rd,ra,rb numbers**, not the high-level
PDF assembly grammar. All163 opcodes and legal descriptors can be represented.
It is intended for conformance fixtures and binary inspection:

```text
entry:
{ bprep 1,@done }
{ add 5,3,4 ; br @done }
done:
{ halt 0,0,0 }
```

Each operation normally has three fields: `{ add 5,3,4 }`. Optional guards use
`(p3)`. Explicit low28-bit L payloads follow in brackets, for example
`{ vadd 1,2,3 [0x0000001] }` is f32; `{ (p3) vfma 8,1,2 }` uses the published
no-L destructive f32 form. Raw signed immediates are encoded as their bit fields;
this syntax intentionally exposes all extension/sign bits for roundtrip tests.

Symbolic forms are `br @label`, `br.call @label`, `br.cloop @label`,
`br.ctop @label`, `bprep K,@label`, `chk.s R,@label`, `chk.a R,@label`.
Offsets use the entire containing-bundle end, including its L words. Symbolic
bprep always reserves one L. Symbolic targets must be real bundle starts;
loop targets are backward/self. Labels occupy their own lines. Source is UTF-8,
with `#` or `//` comments. Limits are8 MiB source,65,536 labels and1,048,576 words.
These are host-tool budgets, not machine memory capacities.

After `cargo build --offline`:

```sh
target/debug/strata asm-v1 /tmp/fixture.v1.s /tmp/fixture.v1.bin
target/debug/strata dis-v1 /tmp/fixture.v1.bin
target/debug/strata machine-v1
target/debug/strata inspect-v1 /tmp/image-v1.elf
```

`asm-v1` emits little-endian syllables, explicitly marked **unverified fixture
binary**. It is not an ELF executable or a scheduling certificate. `dis-v1`
roundtrips exact fields and every extension, including redundant sign extensions.
`inspect-v1` accepts STRATA04 only, optionally `--profile path.json`, and reports
that full deployment approval is pending. Legacy `run`/`verify` reject these V1
artifacts. No V1 executable writer/linker or runnable V1 command is claimed yet.

## Metadata, profiles and control flow

Metadata parsing is bounded to1 MiB,depth32 and65,536 values; rejects duplicate
keys,invalid Unicode and unsigned-integer overflow; and has a single canonical
UTF-8 byte representation. Metadata SHA-256 is independently tested and is not
an implementation of the ISA's SHA operations. Profiles have validated structured
fields and immutable public accessors, rather than substring parsing. The current
schema supports reference instruction/state timing with explicit capacity and
port budgets; changed state/timing layouts require an explicit schema extension.
Multiway B-slot profiles cannot enable the reserved branch extension.

`ProgramStructure` derives targets from final bytes over all declared entry roots.
It validates executable region boundaries,full return maps,preparation provenance
across incoming paths and pre-issue branch state. Its result is structural, not
an execution approval. `TimingAnalysis` adds register/counter/predicate readiness,
physical rotation,future writebacks,quiet points,actual predicate pair facts,
tag lifetimes,SSB occupancy and commit boundaries. It analyzes reset entries
with period1 or4; handler/repaired-state entry contracts are still pending.

`Deployment` validates enabled context IDs,four wait budgets,disjoint local
ownership,stacks and reserved trap regions. `ProofInputs` checks record shapes
and code locations only; assertions must subsequently be independently proved.
`InspectedImage` validates STRATA04 ELF/note/manifest structure and hashes,code/
data/BSS,control sets and the complete return bitmap. Handler resume hashes and
overlay declarations remain claims. Inspection never grants permission to execute
or replace code. V1 causes use structured codes1..27; host-budget stops are separate.

## Unified checked analysis

`v1::verify::analyze_v1` performs builtin inference and separate inductiveness
checking over inspected final bytes and the declared deployment. Its
`CheckedReport` exposes counts, conservative core writeback envelopes and required
dynamic checks. It is not approval. All four parsed proof kinds are semantically
checked in the supported builtin forms; no claim initializes its own facts.

`verify-v1 image.elf --proof-solver builtin --max-expansions 1000000` exposes the
current analysis diagnostics, then reports the closed full-verifier gate. It
returns nonzero and produces no approved executable. Explicit external selection
returns unavailable; no Cargo adapter feature is enabled. Current resource,
speculation, oracle coverage and conservative rejection limits are documented in
[v1-verifier.md](v1-verifier.md).

## Remaining Phase1 gate

Complete memory/cache/DMA lease and speculation proof validation; whole-core
cross-context resource calendars; handler/resume entry contracts and typed
signature constraints; canonical verified executable emission/linking and data
relocations; atomic installation/replacement validation; and complete replay/
snapshot interfaces. These must converge into an immutable `VerifiedDeployment`
that both future engines require. No public conversion from a partial analysis
or inspected image to runnable state exists.

Only after this gate passes does Phase2 implement the independent functional
interpreter; Phase3 adds the independent event/cycle simulator. Phase4 supplies
full conformance. Numerical evaluators and memory/system execution logic will
not be shared between them. Current tests exercise the foundation and legacy
behavior,not full-V1 simulation.

## Reproducible checks

`make check-v1-foundation` runs current focused foundation tests. `make check`
runs these Rust tests with all legacy compiler/RTL regressions and both lints.
`make check-spec` checks normative bindings and V1 generated-table freshness.
Generation is structural only: `python3 scripts/generate_v1.py` never generates
engine execution algorithms. Normative edits require deliberate rebinding with
`python3 scripts/check_spec.py --write-index` before regenerating tables.
