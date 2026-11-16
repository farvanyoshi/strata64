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

## Remaining Phase 4 milestones

- **Capacity, faults and live replay — xhigh.** Combine maximum resource use,
  faults and cross-core publications, then restore checkpoints with live
  work into fresh backends and check the exact remaining traces.
- **End-to-end workloads — high.** Check encoded V1 dot product, tiled matrix
  multiply, varint, CRC/AES, DMA and pointer chasing against independent results
  and memory expectations. Record compiler-produced coverage as it becomes
  available for V1.
