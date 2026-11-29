# V1 replay profiling

`v1::profiling::profile_replay` collects per-context bundle issues, wait
publications, and published bytes by address space from a verified V1 workload.
Pass a `VerifiedDeployment`, scenario memory and ordered external events, and
a boundary budget. The collector creates a fresh isolated installation and
returns a report after the program halts and all external events are consumed.
Faults, invalid schedules, and budget exhaustion return errors.

`ReplayProfile::canonical_json` emits a versioned artifact with the exact
image digests by core, deployment digest, verifier approval and machine-profile
identities, and the scenario digest. The scenario digest includes ordered
memory regions, initial bytes, event cycles, request identities, and outcomes.
It covers the original replay inputs even when a change leaves counts equal.
The report is stable across identical isolated replays.

Use `strata profile-v1 <image.elf> [--max-cycles N]` for an executable with
no external events or scenario memory. The CLI verifies the image before
execution and writes the canonical JSON to standard output. Its default
budget is 100,000 boundaries. Supply external events or memory through the
Rust API.

Bundle counts refer to actual issue records at syllable PCs. Wait counts
refer to consumption and result publication. Byte counts include repeated
writes and follow the trace's address space and context attribution. Initial
memory and private DMA staging beats do not count as writes. The resulting
data is intended for an eventual profile-guided compiler increment.

```sh
cargo test --offline --test v1_profiling
```
