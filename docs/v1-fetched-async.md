# Tagged global reads on fetched V1 RTL

The [async profile](../profiles/rtl-v1-async-fetch.json) extends ordinary
eight-slot execution with `ldg.async`, `ldg.wait` and `fence` for one Mode F
context. It supports the reference DRAM and shared scratchpad address
geometry. The loader requires a verified image whose deployment has no
remote-local owned ranges.

Both M slots can submit reads on the same edge. Each command exposes its
address, tag, fresh 128-bit generation and per-context sequence. The fabric
returns at most one response per boundary. The core accepts the oldest
pending tag and checks the generation and execution epoch. Rejected
responses leave pending and completed allocations intact.

A consuming wait publishes its result through a dedicated scalar bypass when
its response is visible at the current boundary. A response available at
wait start still spends one modeled cycle in the wait. The next bundle can
issue and use that value on publication, including simultaneous fixed
writeback and immediate reuse of the consumed tag. Fence waits for prior
reads and retains their tags. The primary SRAM prefetches the fallthrough
at wait start. Architectural fetch accounting charges that request when
the wait publishes.

An invalid global address cancels the entire bundle before any request
leaves the core. An external failure stops at the wait's saved PC, retains
the failed tag and drains older fixed effects before reporting the ready
cycle. The loaded epoch binds the fabric response interface. The trusted
transport supplies memory service and a fresh epoch on launch. Timed waits,
global writes and atomics, DMA, AXI, remote-local service, and recovery with
live fabric state are subsequent hardware work.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_async_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-async
python3 scripts/check.py --native-frontends
```

Tests compare physical registers and memory, request launches and ordering,
issue and publication cycles, and live terminal tag state with both engines.
They fill all 16 slots, reuse a tag on its publication boundary, and exercise
early and late responses, shared and DRAM addressing, stale epochs and
generations, a misordered response, and both issue-time and external faults.
The synthesis report separates the tag-table storage from the core memories.
