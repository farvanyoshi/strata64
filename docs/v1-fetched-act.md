# Fetched V1 alias capture

The [ACT profile](../profiles/rtl-v1-act-fetch.json) extends the poison profile
with `ld.a`, `ld.sa`, `ld.c` and `chk.a`. The table holds 32 records.
A record contains the physical scalar destination, aligned local word
address, validity and a 128-bit allocation identity. The table installs
active requests in M0 then M1 order and evicts the oldest occupied
entry when full. An invalidated record still occupies space. A new result for
its physical scalar register removes the old identity at accepted issue.
A faulted bundle cannot remove or install records.

`ld.c` retains the old value and identity only when the physical register
and the requested eight-byte word match a valid entry. It still publishes
at issue+3. A reload uses SRAM or store forwarding and installs a fresh
record. A failed speculative access publishes poison at issue+3 and has no
valid record. `chk.a` takes its ordinary three-cycle recovery transfer if
the source is poisoned or its current physical record is invalid or absent.

An ordinary narrow store invalidates the affected ACT word at publication.
A vector store invalidates any of its four words. Buffering a speculative
store invalidates the addressed entries immediately for the next issue.
Abort preserves that invalidation. Commit publication invalidates any
remaining record for a committed word, including records created after
the append. Host repair of a physical scalar value also removes its identity.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_act_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-act
python3 scripts/check.py --native-frontends
```

The tests use verified programs and compare all live and invalid ACT
records, including identity and insertion order, with both reference
engines. They cover changed-address reloads, a one-byte overlapping writer,
eviction at capacity, an intentional failed speculative load, forwarded
data, abort, commit, and delayed physical results under rotation.
The single-context profile accounts for local writers. External writers,
peer observers and DMA publication enter through later profiles.
