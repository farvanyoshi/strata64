# V1 reference conformance

The Phase 4 [obligation matrix](../audits/reference-conformance.json) covers
all ten numbered requirements in the [architecture conformance contract](spec/conformance.md).
Each row records an independent expectation, the boundary to check, named
fixtures and the evidence still needed. A row may have passing fixtures while
it remains open. A separate compiler row tracks full V1 C and Rust lowering.
Results from the four legacy compiler and RTL profiles are listed separately.

## Boundary comparison

The [shared test harness](../tests/support/v1_differential.rs) installs the same
verified deployment into two isolated backends. It applies the same initial
memory and uses a separate replay cursor for each copy of the external event
stream. It compares the reset snapshot and every modeled cycle boundary until
both engines report the same stop. Each boundary compares the complete exposed
snapshot, including active and suspended banks, resources, request generations,
waits, ownership, ordered mailboxes and every byte in captured memory. The
harness compares ordered issue, writeback, wait, publication and fault records.

The comparison removes diagnostic prose from architectural faults and sorts
pending results by destination and delivery cycle. It preserves trace order,
request identities, saved timing and memory bytes. It checks the exposed core
state and fetch counters. Each backend keeps its private queues and fetch
latches, whose behavior is tested with independent issue-cycle and publication
expectations.

The [distinct-image fabric test](../tests/v1_multi_image.rs) runs under both
schedulers. An explicit completion sequence lets a global read observe either
the original value or the peer's written value. The test asserts the two
literal load results, the DRAM byte visibility boundaries and exact timing
alongside full-engine agreement.

## Reproducing the evidence

Run `python3 scripts/check.py --resume`. The acceptance runner binds the source,
tools and logs. The conformance check verifies the matrix against the exact
specification bytes, matches each named fixture to its passing Rust test binary
and checks that the listed legacy stages passed. The
[conformance report](../reports/v1-reference-conformance-report.json) records
witnessed and open rows and binds to the
[Phase 4 harness checkpoint](../reports/v1-reference-conformance-checkpoint.json).
The report records the reviewed scope of the evidence. A passing test name by
itself cannot establish that a fixture checks an entire obligation.

## Capacity, faults and live replay

The [capacity and replay checkpoint](../reports/v1-reference-capacity-checkpoint.json)
binds the expanded fixtures. It preserves the earlier harness checkpoint.
Both engines restore their own opaque payloads into fresh isolated backends at
selected completed boundaries. Each replica must reproduce every remaining
trace record, stop and architectural snapshot exactly, without the cross-engine
normalization. The harness also checks the immediate restored snapshot and event
cursor. Tests select boundaries with live DMA, a full FIFO, open store epochs
and pending commits, suspended waits, a peer's alternate return fetch, ownership
handoff and dirty-victim writeback progress.

| Case | Independent expectation |
|---|---|
| Maximum bundle | Execute eight active operations in 12 syllables at the end of the 32,768-syllable instruction store. Observe each due write and the branch back to a drain and halt. |
| Loop buffer | Run 127, 128 and 129 syllables without a delayed back-edge. The 129-syllable loop latches its head before the aliased tail fill, then misses at the tail on the second traversal. |
| Store epoch | Forward the newest bytes to 32-bit and 64-bit loads. Publish all 16 stores in issue order at cycle 52 on commit, keep memory unchanged on abort and reject a seventeenth store. |
| DMA and tags | Complete zero work without fabric events. Capture a 16 MiB copy, confirm a 32-byte prefix and preserve only that prefix when the operation faults. Restore all 16 async and eight DMA tags with their original generations and result status. |
| Mailbox | Keep 16 ordered messages and the seventeenth send pending until a receive frees the head. All 17 payloads arrive in FIFO order. |
| Fault ordering | Latch exact-deadline DMA before interrupt recognition. Preserve the original deadline for suspended late responses and failures. Publish an older commit before an interrupt at the same cycle. |
| Rejected actions | Preserve snapshots and revisions across malformed event batches, stale generations, forged repairs and non-quiescent installation/removal. Replace an old nonzero return bitmap with all 1,024 zero words after quiescence. |

## Remaining Phase 4 work

- **Remaining capacity and fault cases — xhigh.** The open matrix rows include
  successful maximum-size DMA and staging, nested loop-buffer fault/retry,
  concurrent cache fills, contending mailbox senders, saturated shared
  writeback calendars and fixed-interleave suspended errors. These involve
  multiple service paths and exact cross-context ordering. The attempted
  concurrent-fill and timed-DMA stress cases exceeded the verifier's finite
  proof limits. These combinations still need smaller proof shapes or
  more precise resource analysis.
- **End-to-end workloads — high.** Check encoded V1 dot product, tiled matrix
  multiply, varint, CRC/AES, DMA and pointer chasing against independent results
  and memory expectations. Record compiler-produced coverage as it becomes
  available for V1.
