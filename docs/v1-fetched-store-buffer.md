# Fetched V1 speculative stores

The [store-buffer profile](../profiles/rtl-v1-store-buffer-fetch.json) adds
`st.s`, `scommit` and `sabort` to the rotating single-context core.
It carries one epoch of up to 16 aligned eight-byte writes. Both M slots
can append in a bundle, with M0 ahead of M1. Issue cancellation retains
the old epoch. A poisoned-source check becomes relevant when a later
profile can produce poisoned registers.

The load ports read their normal SRAM words in parallel with the buffer.
They capture the newest prior buffer entry for each addressed word at
issue. The architecture's eight-byte aligned stores cover a complete
local word, so subword loads select bytes from that word. Vector and
gather results can combine words from RAM and from different epoch entries.
An accepted read retains its snapshot across later appends and aborts.
Overlapping accesses within one bundle still fault before any effects.

A commit starts the dedicated write service on its issue edge. Service
demand stays at one word per cycle, even when all entries share a bank.
The issuing context's M operations and debug local-data reads are excluded
until publication. Nonmemory work may continue. The `debug_local_ready`
signal qualifies the local-data output during this interval. All entries
publish architecturally at issue+16 in their original order, including
when a later nonmemory fault is draining. Empty epochs use the same delay.
Abort releases the epoch at the next boundary. The loader checks both
guards of a complementary commit/abort bundle using the normal verifier.

This profile has a single local-store observer during execution. Shared
memory requires the deployment's commit leases when additional contexts
and remote observers are introduced.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_store_buffer_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-store-buffer
python3 scripts/check.py --native-frontends
```

The fixtures compare exact issues, physical destinations, ordered
publications, full local memory, and retained epochs or drained faults
with both reference engines. They include mixed RAM/forwarded vector
words, the newest of overlapping stores, speculative appends cancelled
by a fault, both outcomes of the complementary pair, and all 16 service
edges on a single bank. Coarse synthesis checks the epoch storage and
the independent SRAM read paths.
