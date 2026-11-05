# B/E implementation contract

B proves speculation discipline; E checks assertions against independently
checked facts. Neither is executable approval. The completion flags become true only after their positive/adversarial matrices
and complete source-bound acceptance pass.

Delivery order is shared value/path relations, hoisted bounds and recovery,
ACT identity and invalidation, ordered SSB forwarding/commit, complete assertion
validation, then source-bound integration evidence. Assertion tests accompany
each analysis increment. Assertions locate obligations but cannot grant facts.

The builtin domain remains bounded. Unsupported nonlinear invariants, irreducible
termination proofs, ambiguous PC-only claims and exhausted limits reject. Dynamic
address/access faults remain architectural outcomes, not general memory-safety
obligations. No external solver, execution engine, ISA encoding, compiler-default
or installer change is included.

All added facts must participate in inference, independent checking, canonical
contracts, repaired-state matching and budget accounting before production use.
Changing serialized facts invalidates old contracts. Independent reduced oracles
must not call verifier transitions or comparisons. Existing A/C/D proofs and the
legacy scalar platform remain regression requirements.

## Implemented proof techniques

The increment uses state model 9, checker 11 and resume-contract format 5.
Speculative labels are nominal live issue identities with a decoded bundle/slot
and ordinal allocation order. Physical destinations bind at issue. All retained
register, predicate, request, ACT and store-data references use the same mapping
within their bank. Canonical encoding sorts origin records and dependency sets
by mapped labels, preserving arbitrary consistent identity renaming.
Canonicalization ranks live allocations; the checker instead
constructs an explicit correspondence and checks every reference. Dead origins
retire only when no architectural or retained-value reference remains.

Signed comparison refinement splits at the sign bit. Interval/congruence facts,
nonwrapping affine scales and offsets survive supported arithmetic. Wrapping or
unrepresentable relationships lose precision or reject; they never become
mathematical integer assumptions. Affine base symbols use a rational relaxation:
only represented register/address values are constrained to integer bit vectors.
A coefficient alone never proves divisibility or alignment; the separate checked
congruence domain supplies those facts. Rational base reparameterization therefore
cannot invent an integer residue. Predicate AND/OR/NOT and compare reductions
retain only conditions guaranteed by each outcome. Operand writes, rotation-bound
physical writes and repairs invalidate stale conditions.

Hoisted address footprints are captured at issue. Bounds recognition uses the
actual checked path, physical identities and nonwrapping byte extents, including
scaled index/count relationships. A rewritten pointer register cannot redirect an
old obligation. Poison checks, alias checks and bounds witnesses remain separate.
A check discharges only its subject's relevant generations. Recovery branches do
not authorize unresolved effects: recompute, replace or discard dependent values.
Annotations locate and assert relations but do not supply their truth.

ACT tracks ordered destination/origin/address/width facts, guaranteed validity
and a separate possible-destination set. Dropping guaranteed validation at a join
cannot prove absence. Guaranteed overlapping writers remove possible validity;
possible overlap loses validation. Eviction loses proof instead of stalling.
A successful matching check refines its own identity. `ld.c` retains a proven
matching identity and age, or reloads on a proven mismatch/absence. Ambiguous
retain/reload histories reject rather than invent a newer replacement age.

Store footprints and abstract data remain in matching ordered vectors through
buffering and commit. Loads select the newest possible writer per byte, preserving
provenance and using unknown values where needed. Constant results are derived
only from checked stores/words. Abort, fixed publication, protected commit ranges,
whole-bundle cancellation and fault drain retain the existing architectural order.

## Obligation matrix

Evidence markers are recorded in the source-bound B/E checkpoint and full log.
Existing A/C/D and Step 2 challenges remain mandatory, alongside the new cases.

| Obligation | Enforcement | Positive evidence | Adversarial evidence / limit |
|---|---|---|---|
| Signed/unsigned paths, reversed comparisons, equality and wrapping | Bounded relation domain and guarded transfers | `BE_RELATIONS`: 324,000 range pairs; signed ranges | Literal concrete comparison outcomes challenge inclusion; unsupported arithmetic loses precision |
| Congruences and scaled address aliases | Numeric domain, affine transfer and checker-owned rational bindings | `BE_RANGES`, `BE_SCALED_BOUNDS`, `BE_AFFINE_CHECK` | Wrong stride, coefficient, translation or stale operand rejects |
| Predicate logic/reductions and poison | Outcome-specific conditions, physical write invalidation | `BE_PREDICATES`; existing reduction/exclusion tests | Forged range and rewritten source reject; 16 conditions per outcome |
| Nominal generations and rotation | Live issue identities, physical banks and consistent mappings | `BE_ORIGINS`, `BE_ORIGIN_LOOPS`, `BE_DEPENDENCIES` | Older generation cannot be validated by reissue; growth and wrong rotated destination reject |
| Bounds/dominance across paths and loops | Captured footprint plus checked predecessor conditions | `BE_JOINS`, scaled bounds through scalar/branch/counter copies, repeated hoist fixed point | Bypassed check, overwritten index and wrong bounds site reject |
| All value-bank dependency propagation | Decoder effects plus scalar/vector/predicate/control transfer | Eight arithmetic/FP/vector/crypto/parsing/control families | Unvalidated publication rejects; FP numerical execution stays unknown |
| Recovery and obligation-specific checks | Ordinary recovery CFG and subject-specific check transitions | Matching poison/alias checks and valid recomputation | Recovery-edge laundering, copied ACT identity and poison-only alias claims reject |
| ACT capacity, ordering, overlap and publication | Ordered records, possible destinations and joint invalidation | `BE_ACT_CAPACITY`, eight independent 40-insertion histories | Stale validation, partial byte overlap, destination overwrite and forged origins reject |
| `ld.c` retained and reloaded values | Identity/address/width matching and explicit ambiguity rejection | `BE_LDC`: retained, invalidated reload, changed address, independent bundled write | Foreign bundled invalidations stay invalid; unknown replacement-age alternatives reject |
| SSB forwarding and immutable store data | Ordered footprints/data and byte provenance | `BE_SSB_ORACLE`: 37,440 byte-array cases; production forwarding | Forged buffered values reject; unknown bytes remain unknown |
| Epoch/commit/cancel/drain behavior | Existing shared services plus retained store-data facts | Existing epoch/16-cycle commit and drain tests | Overflow, conflicting observers, forbidden memory, fake rollback and dropped epoch facts reject |
| Handler/resume retention and complete facts | Shared lifecycle, canonical contracts and concrete inclusion | `BE_FAULT_RETENTION` in four modes; retained D tests | Old versions, inconsistent generations, abstract ACT captures and incompatible repairs reject |
| Range assertions | Checked entry facts, readiness and physical mappings | Signed and scaled-congruence ranges; literal certificates | Narrowed intervals/congruences, pending results and forged literal claims reject |
| Disjoint assertions | Full checked joint environment and decoded footprints | Seven local/vector/SSB/DMA/list/2D cases plus cache fill | False overlapping-read claim rejects even though read/read is resource-safe |
| Scalar loop-bound assertions | Decoded natural-loop ranking and exact incoming edge facts | Five signed/unsigned constant-step fixtures | Smaller bound, wrap, reset, unsupported entry/cycle or repair contract rejects |
| Counted loop-bound assertions | Weighted traversal of independently checked joint edges | Nested loops and LC-clobbering native calls with checked saves | Reset cycles, smaller bounds and exhausted traversal limits reject |
| Speculation assertions | Exact load/check/bounds sites and live generation relations | `ld.s`, `ld.a`, `ld.sa` and scaled bounds | Wrong kinds, destinations, bounds sites, bypasses and ambiguous multi-load PC claims reject |
| Independent validation and binding | Structural validation, explicit inclusion, sealed facts/edges | Literal certificates, nominal renaming, affine encoding | Nine new origin mutations plus existing full-state mutation/oracle suites |

`BE_` markers above have the `V1_` prefix in logs. No row is established by an
annotation or completion flag alone. The gate writer requires all marker values,
the complete acceptance run and exact current source identities.

## Conservative limits and compatibility

- Builtin only; default limits remain 1,000,000 expansions, 512 MiB retained and
  32 MiB working memory. Existing larger A/C fixtures retain their explicit limits.
- At most 64 live speculative origins per bank and 16 predicate conditions per
  outcome. Existing dependency/partition limits still apply.
- Scalar ranking supports natural single-latch, monotone constant-step loops with
  invariant limits and a proved nonwrapping update. Irreducible/multiple-latch,
  nonlinear and unpreserved repaired-state ranking proofs reject.
- Counted preservation uses the complete checked flow graph. Up to 32 concrete
  spill cells per core may request distinct precision partitions. These are
  checked stored bytes, not assumed LC values or ownership permissions. Symbolic
  preservation that loses necessary correlations rejects.
- `ld.c` with unresolved retained/reload history rejects explicitly. Keep the
  identity/address established on every predecessor, or force a fresh load.
- Existing four annotation wire schemas and instruction encodings remain intact.
  Ambiguous PC-only references reject; no metadata relaxation grants permission.
- Changed model/checker/contract identities require regenerated persisted resume
  claims. Historical Step 2, D and A/C checkpoints keep their original bindings.
- Compiler defaults, legacy scalar engines and RTL are unchanged. These proofs
  establish the architecture's scheduling/speculation discipline, not general
  source-language memory safety, protected call nesting or broad isolation.

## Reproduction and larger scope

```sh
mkdir -p build
python3 scripts/check.py > build/check-v02.log 2>&1
python3 scripts/report_v1_foundation.py
python3 scripts/report_v1_verifier.py --from-acceptance-log
python3 scripts/report_v1_be.py
python3 scripts/package.py
```

Run sequentially. Reports and packaging reject stale source bytes. The resulting
[checkpoint](../reports/v1-step3-be-gate.json) records the actual test count, all
33 acceptance stages, proof limits and source hashes.

Passing B/E completes the five Step 3 areas. Step 4 immutable `VerifiedImage`
approval and combined multi-image analysis, then the final verifier gate, remain
before full verifier completion. Phase 1 installation/replay interfaces and both
full V1 engines remain subsequent work. No execution approval is produced here.
