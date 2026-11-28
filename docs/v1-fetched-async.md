# Tagged global memory on fetched V1 RTL

The [async profile](../profiles/rtl-v1-async-fetch.json) extends ordinary
eight-slot execution with `ldg.async`, `stg`, `amo.add`, `amo.swap`, `amo.cas`,
`ldg.wait` and `fence` for one context
in Mode F or T. It supports the reference DRAM and shared scratchpad address
geometry. The loader requires a verified image whose deployment has no
remote-local owned ranges.

Both M slots can submit commands on the same edge. Each exposes its
opcode, address, operands, tag, fresh 128-bit generation and per-context
sequence. The fabric
returns at most one response per boundary. The core accepts the oldest
pending tag and checks the generation and execution epoch. Rejected
responses leave pending and completed allocations intact. The fabric
linearizes a store or atomic operation at the accepted response boundary.
Stores return zero, atomics return the old word, and CAS writes only on a
match. The core retains an irreversible-effect bit for each completed tag.

A consuming wait publishes its result through a dedicated scalar bypass when
its response is visible at the current boundary. A response available at
wait start still spends one modeled cycle in the wait. The next bundle can
issue and use that value on publication, including simultaneous fixed
writeback and immediate reuse of the consumed tag. Fence waits for prior
reads and retains their tags. The primary SRAM prefetches the fallthrough
at wait start. Architectural fetch accounting charges that request when
the wait publishes.

Mode T samples the verified read or fence budget when the wait starts.
A response that arrives early stays in the tag table until the configured
publication boundary. A response on that boundary can publish immediately.
A missing response raises Deadline. A terminal response error raises
External at the same boundary. Both faults retain the original tag and
the pre-wait register value.

An invalid global address cancels the entire bundle before any request
leaves the core. An external failure stops at the wait's saved PC, retains
the failed tag and drains older fixed effects before reporting the ready
cycle. Eligible responses are processed through the final drain boundary.
After that boundary the stopped core rejects responses and preserves its
tag snapshot. The loaded epoch binds the fabric response interface. The trusted
transport supplies memory service and a fresh epoch on launch.
DMA, AXI, remote-local service, and recovery with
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
Three Mode T schedules produce identical architectural traces after excluding
the arrival events. The fault cases distinguish a missed deadline from an
early terminal error. The synthesis report measures the 64-bit countdown
and separates the tag-table storage from the core memories.
The test fabric and both software engines agree on ordered store and atomic
publications, CAS success and failure, and a fence fault after an earlier
irreversible store.
