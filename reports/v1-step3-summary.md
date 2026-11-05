# Step 3 verifier completion

All five verification areas are complete at the verification layer within the
builtin proof techniques and conservative limits in the
[B/E obligation matrix](../docs/v1-be-completion.md). The current implementation
uses state model 9, checker 11 and resume-contract format 5.

The [B/E source-bound checkpoint](v1-step3-be-gate.json) records the actual Rust
test count, all 33 acceptance stages, exact source hashes and required independent
oracle/adversarial markers. Historical A/C and D checkpoints retain their original
sources and revisions. These reports do not approve an executable image.

| Area | Completed behavior |
|---|---|
| A — memory/DMA/cache | Decoded footprints, nonwrapping transfer geometry, known lists, physical remote leases, consuming tags, cache outcome/progress/freshness and commit service safety |
| B — speculation/bounds | Nominal live generations, signed/scaled path relations, physical dependency propagation, checked recovery, ACT identity/eviction/invalidation, precise known `ld.c` outcomes and ordered byte forwarding |
| C — deployment | Joint two-core/context resources, both schedulers, checked mailbox release/acquire, terminal send errors, cross-core interrupts and inactive instruction staging |
| D — handlers/resume | Cancellation/drain, immutable original waits/delays/effects, checked recovery/discard, canonical contracts and concrete whole-deployment matching |
| E — asserted facts | Independently checked ranges/congruences, full joint footprints, natural scalar rankings, counted nested/call preservation and exact speculation claims |

The new evidence includes 324,000 comparison pairs, 37,440 byte-forwarding cases,
ACT insertion/overlap histories, arbitrary nominal relabeling, scaled alias and
contract mutations, literal assertion certificates without inference, rotation,
join bypasses, nested loops, LC-clobbering calls and four-mode fault retention.
Existing seeded schedule/mutation, whole-state, memory/deployment and handler
oracles remain part of acceptance.

Unsupported nonlinear/irreducible scalar rankings, unpreserved repair paths,
ambiguous `ld.c` histories or PC-only claims and exhausted budgets reject.
Production defaults remain builtin, one million expansions, 512 MiB retained and
32 MiB working memory. Larger existing A/C fixtures retain explicit budgets.
Encodings, annotation wire schemas, compiler defaults, legacy engines and RTL
are unchanged. Old persisted resume claims require regeneration.

**Next is Step 4:** private immutable `VerifiedImage` approval and combined
multi-image analysis, followed by the final verifier acceptance gate. Phase 1
loading/installation/replay interfaces and the full functional interpreter,
cycle/event simulator and later complete RTL/platform remain subsequent work.
`verify-v1` still exits with a closed-gate diagnostic and produces no approval.
