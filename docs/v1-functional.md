# V1 functional interpreter

The functional interpreter consumes installed STRATA04 images.
The evaluator decodes bundle words and computes values and effects independently
of the verifier, the legacy interpreter and the future cycle/event engine.

```sh
cargo run --offline -- interpret-v1 program.elf --max-cycles 100000
cargo test --offline --test v1_functional
cargo test --offline --lib v1::functional::
```

The CLI accepts a shared-image ELF for the reference profile. It verifies final
bytes, installs them and runs to halt, an architectural fault or the cycle
budget. Use `v1::functional::Functional` through `Installer` for joint verified
deployments, snapshots, streamed traces and external event replay. The CLI
supplies no external responses. Replay callers construct a versioned
`Scenario`, call `Replay::start`, then call `Functional::replay_step` at each
boundary. Successful external events carry an empty payload. The interpreter
reads memory and computes the result at linearization. Mode T waits keep their
original deadline and retain the tag on failure. Checkpoint restoration
requires a fresh isolated interpreter with the same installed identity.

## Reference execution

- Physical scalar, vector, predicate and branch banks and LC/EC/RRB. Operands
  come from the pre-issue state. Delayed writes bind physical destinations at
  issue. A fault cancels the whole bundle and prior fixed results drain.
- Scalar integer, predicate and parsing instructions, typed vector arithmetic,
  conversions and reductions, AES and SHA rounds, byte and CRC operations, and
  floating-point arithmetic including fused operations and all three
  approximations. The float evaluator uses exact integer significands.
  Reciprocal and reciprocal square root compare exact dyadic midpoints.
  Exponential evaluation refines integer intervals until both bounds round
  to the same binary32 result, before applying the specified precision reduction.
- Direct/prepared/native control transfers, counted/rotating loops, tagged
  instruction buffers, architectural control registers, and reference
  fixed-interleave and switch-on-wait issue selection. Native return membership
  uses the installed bitmap. The loader conservatively retains unknown
  continuations after a native call, even if execution later halts.
- Local scalar/vector memory, gather, ACT, byte-level speculative store
  forwarding and fixed 16-cycle commit. Scalar DRAM/shared async loads,
  stores, atomics and fences use explicit ordered responses and Mode F/T waits.
  Local and sparse fabric memory use zero as the initial value of unseeded
  bytes in this backend. Programs should initialize data they read.
- DMA get, put, copy, 2D get, gather and scatter, with read/write leases on
  physical local ranges. Zero-work commands complete locally. 2D rows support
  negative strides, list commands use protected address words, and overlapping
  copies take a source snapshot before their first write. Inbound results
  publish atomically at a consuming wait, after receiving the data and
  servicing its local publication. A fence retains the tag and staging.
- Software cache configuration, word/doubleword lookups and stores, explicit
  fills and flushes, pinning and invalidation. Lookup results and hit stores
  become visible at four cycles. A miss preserves the scalar destination and
  its poison/ACT identity. Round-robin and LRU use their specified way order.
  Failed fills retain the previous victim and keep any confirmed writeback.
- Mailbox delivery and receive are distinct events. The send ACK records
  enqueue, and the receive consumes the FIFO head. A send error can preserve
  an already enqueued payload. Approved ownership transfers check the exact
  producer allocation, consuming DMA wait and mailbox release/acquire
  generation. Remote-local word and DMA commands use physical receiver
  leases. The verifier requires stale cache copies to be handled explicitly.
- Supervisor instruction staging produces an epoch-bound ticket when the DMA
  wait succeeds. A stopped deployment can activate matching bytes under a
  fresh approval and reboot into a verified overlay entry. Staged bytes have
  no execute permission until installation commits the new epoch.

## Traps, interrupts and return

Replay can drive interrupt levels. The interpreter latches wait outcomes before
recognizing the lowest enabled interrupt, and publishes the wait only while its
user bank is active. A return restores the original wait and its deadline or
finishes the saved explicit instruction delay. Fixed effects drain before the
handler's fetch. Earlier fabric requests remain live and may finish while the
handler runs.

The handler starts in a separate register bank with its own trap stack. It uses
the verified handler policy, the physical saved-register window and
`tag.cancel` for checked terminal requests. Discard releases the allocation and
its leases while preserving confirmed external effects. A fault in the handler
stops with DoubleFault and the original suspension remains inspectable.

`eret` and the trusted Rust host resume API match a concrete joint-state
capture against the installed contracts. Host register changes are committed
only after matching the current epoch, revision and exact proposed register
bits. A zero TVEC exposes the drained host boundary. The adapter captures live speculative issue identities, backed by the
accepted physical writes and current ACT entries. It retains dependencies in
forwarded bytes and captured request operands and retires dead generations.
Capture includes the whole deployment, including another core’s current
memory service and independent cache state. The matcher requires one
complete checked alternative. Missing authorization or an inconsistent
capture produces a diagnostic before runtime state is changed.

## External events and visibility

For outbound DMA and cache writeback, supply a progress event for each
nonterminal chunk. Chunks are at most 32 bytes and end at row or line
boundaries. Report the cumulative byte cursor in progress events and error
responses. An error must match the committed prefix. The architectural report
for scatter counts complete blocks and separately records whether any bytes
were committed. A successful terminal event can supply the final chunk.
Local endpoints draw on their core's configured DMA capacity. Inbound waits
share that capacity in rotating context order. A timed wait faults at its
deadline if publication service is still incomplete.

Scalar global errors confirm zero bytes. Mailbox send errors confirm either
zero bytes or an atomic eight-byte delivery. Invalid external batches leave
memory, request state and the replay cursor unchanged. Sparse DRAM and shared
memory materialize pages on demand, with a combined 64 MiB host limit.

The acceptance cases compare concrete values and cycles for rotating physical
destinations, wrapped predicate reductions, cold and prepared transfers,
fault cancellation, commit drain, and simultaneous wait publication and issue.
Numerical tests include literal expected bits and independent seeded binary32
and binary64 arithmetic comparisons. The replay fixture restores a checkpoint
with a pending wait and compares the remaining trace and full snapshot.
The [memory increment checkpoint](../reports/v1-functional-memory-checkpoint.json)
binds the encoded tests for DMA prefixes and deadlines, cache replacement and
dirty failures, mailbox delivery on error, two-core handoffs in both scheduler
modes and execution from a newly verified staged entry.
The [functional recovery checkpoint](../reports/v1-functional-recovery-checkpoint.json)
adds exact-deadline DMA interruption, deadline expiry and errors while suspended,
full-bundle cancellation and physical repair, mailbox discard, DoubleFault and
revision-bound host resume.

## Phase 2 acceptance

[The functional gate checkpoint](../reports/v1-functional-gate-checkpoint.json)
binds the final source, tools and regression artifacts. The installed-image
inventory executes 535 encoded cases across all 163 opcodes, including typed
modes and every vector conversion pair. Cases check the exact target bundle PC
and require normal termination or the designated trap/return result.

| Behavior | Evidence with independent expectations |
|---|---|
| Scalar, vector, crypto, parsing and FP | Literal register/lane results, arithmetic edge cases, seeded exact-bit results and approximation checks |
| Rotation, predication, prepared transfers and counted loops | Issue cycles, physical register results, fetch counts and buffer tags |
| Local speculation and commit | Literal byte forwarding, ACT reload, cancellation, and 16-cycle publication across trap/interrupt boundaries |
| External memory and ownership | Exact DMA prefixes, cache victim and visibility checks, FIFO contents, receiver leases and both two-core schedulers |
| Recovery | Original wait deadlines and explicit delays, terminal discard, DoubleFault, live/dead speculative generations, dirty/pinned cache state and peer publications |
| Installation and replay | Exact staged bytes and permission epochs, stale handle rejection, invalid batch rejection and checkpoint trace/snapshot equality |

The verifier governs which installed programs and recovery contracts are
admissible. Cycle-by-cycle comparison against a second full V1 engine belongs
to Phases 3 and 4.
