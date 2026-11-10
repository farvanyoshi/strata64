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

## Resuming acceptance

Run `python3 scripts/check.py > build/check-v02.log 2>&1` for a fresh run, or
`python3 scripts/check.py --resume > build/check-v02.log 2>&1` to reuse a checked
prefix. Prefixes live under `build/acceptance-checkpoints`; they are trusted local
test caches, never loadable approval/certificate inputs. Each completed stage has
its own flushed log and digest. The checkpoint binds commands, all repository
source inputs, executable identities/versions/configuration, selected LLVM headers
and library bytes, and required report/tool/fixture artifacts. Stale or malformed
records cause a fresh run. Source/tool changes during execution reject the run.
A failed or interrupted stage never enters the prefix, and an old final report is
removed at the beginning of a new attempt. Final reports are written only after
all stages succeed. Eight independent process/file tests include actual SIGINT,
changed source, tool, log and artifacts, missing files and incomplete final state.
