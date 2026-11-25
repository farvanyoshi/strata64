# Fetched V1 synchronous trap records

The [trap-record profile](../profiles/rtl-v1-trap-record-fetch.json) adds
the standalone `trap` instruction with `TVEC=0`. The core saves cause 10
and the failed bundle PC, stops issuing user bundles, and publishes older
in-flight effects before exposing the suspended state for host service.
An existing store epoch and ACT records survive. An older commit still
publishes after 16 cycles, even if the trap was detected sooner.

The core fault interface exposes a five-bit architectural cause, the
detection cycle, and the failed bundle PC. The ready cycle is valid while
`trap_ready` is asserted. A separate valid bit distinguishes absence of
a failing address from a real address of zero. Verified dynamic local and
transfer faults record the relevant address, including the first failing
gather lane and a return target rejected by the permission bitmap.
The loader continues to reject malformed code and unsupported regions.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_trap_record_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-trap-record
python3 scripts/check.py --native-frontends
```

The fixtures compare retained resources, issue and writeback schedules,
saved cause and address, and exact drain boundaries with both reference
engines. Supervisor code dispatch, the separate handler register bank
and checked instruction-level return are subsequent work.
