# Final verifier acceptance work record

Step 4 is the implementation baseline, not final verifier acceptance. Production
approval stays disabled until the measured opcode/effect and system obligation
matrix, independent challenges and complete enabled-source regression all pass.

Every opcode needs reachable, active, non-cancelled issue evidence through the
production driver and independent checker. Decoder coverage, false guards and
mandatory fault-only paths do not satisfy this requirement. Distinct typed modes
and implicit destinations/resource effects require their own matrix rows.
All mandatory dynamic checks also need documented boundaries and fault behavior.
Uncovered rows remain pending; generated inventories never grant approval.

Acceptance runs will record exact source/tool/configuration identities, durable
per-stage logs and required artifact hashes. Resume can reuse only a complete,
unchanged checked prefix. Interruption, failure or stale checkpoints cannot
produce a final report or enable execution.

After final verifier acceptance, the next gate is Phase 1 executable production,
epoch-bound installation and concrete scenario/snapshot/replay/backend interfaces.
Neither V1 engine starts before that interface gate passes. Numerical execution,
physical installation enforcement and full platform conformance remain separate.
