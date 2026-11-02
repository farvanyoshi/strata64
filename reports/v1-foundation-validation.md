# V1 shared-foundation validation — 2026-11-02

The full33-stage acceptance suite passed after these changes,including132 Rust
integration tests:49 new V1 foundation tests and83 existing tests. Both RTL lints
and all prior compiler/runtime/fetched-RTL regressions passed. RTL source and
legacy machine/ISA fingerprints are unchanged;prior synthesis evidence remains
applicable to the unchanged hardware. No physical FPGA claim is made.

New evidence covers163 opcode entries/52 operand formats,535 positive codec
samples,all100 conversion type pairs,the published words,20,000 decoder fuzz
inputs,16,000 metadata inputs,5,000 deployment/proof inputs each,4,000 ELF
mutations,and every truncated prefix of a valid STRATA04 fixture. Focused tests
also cover physical rotating readiness,split post-increment writebacks,per-bank
future reservations,predicate reductions/provenance loss,poison across exclusive
writes,native/prepared control maps,complete zero return maps,tags,epochs,commit
deadlines,stack ownership,BSS,handler/overlay metadata and opt-in CLI roundtrips.
Metadata SHA-256 has four independent known answers,including the million-a vector.
Two additional regressions bound cumulative BSS materialization and complete
permission-map allocation under oversized custom profiles.

These are partial static/structural components. Range and speculation annotations
are parsed as proof inputs,never accepted as authority. Container inspection
checks hashes and control sets but does not approve a resume contract or grant
execution. No engine accepts a partial analysis or InspectedImage. Neither V1
functional execution nor V1 cycle execution is implemented in this increment.

Remaining Phase1 gate: memory/lease/cache/speculation proofs;whole-deployment
resource calendars;handler/resume contracts;verified executable emission/linking/
installation;complete scenario,checkpoint,snapshot and trace interfaces. Phase2
and Phase3 remain ordered after that gate. The current two scalar engines keep
all57 previously enabled instructions and their legacy semantics.

Reproduce with `make check-v1-foundation` and `make check`. Regenerate the scoped
machine-readable report using `python3 scripts/report_v1_foundation.py` after a
successful full suite. Generated V1 tables contain structure only,not arithmetic
or state-transition implementations shared by the future engines.
