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
[final reference checkpoint](../reports/v1-reference-gate-checkpoint.json).
The [workloads checkpoint](../reports/v1-reference-workloads-checkpoint.json)
records the encoded workload results. The earlier [harness checkpoint](../reports/v1-reference-conformance-checkpoint.json)
records the initial matrix.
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
| Loop buffer | Run 127, 128 and 129 syllables without a delayed back-edge. The 129-syllable loop latches its head before the aliased tail fill. The nested-loop fixture keeps all 128 inner-loop syllables across an interrupt and restores both levels of loop progress. |
| Store epoch | Forward the newest bytes to 32-bit and 64-bit loads. Publish all 16 stores in issue order at cycle 52 on commit, keep memory unchanged on abort and reject a seventeenth store. |
| DMA and tags | Complete zero work without fabric events. Check all 524,288 ordered chunks of a successful 16 MiB copy and the retained 32-byte prefix of a failed copy. Restore all 16 async and eight DMA tags with their original generations and result status. |
| Mailbox | Keep 16 ordered messages and the seventeenth send pending until a receive frees the head. All 17 payloads arrive in FIFO order. |
| Fault ordering | Latch exact-deadline DMA before interrupt recognition in both scheduling modes. Preserve the original deadline for suspended late responses and failures. Publish an older commit before an interrupt at the same cycle. |
| Rejected actions | Preserve snapshots and revisions across malformed event batches, stale generations, forged repairs and non-quiescent installation/removal. Replace an old nonzero return bitmap with all 1,024 zero words after quiescence. |

Same-core cache fills exercise the shared 32-byte service calendar under both
schedulers. A DMA deadline fixture varies whether an older waiter has already
obtained a response, which changes the service left when a peer response
arrives. The verifier accounts for that arrival at the external phase before
deadline latching. Potential dirty-victim writes retain a separate service
alternative. Both engines publish staged instruction bytes in the trace at
consumption. The staging case fills all instruction-store bytes after a
seven-syllable loader and verifies activation and removal.

The maximum DMA copy compares traces and checks the memory write on every
boundary. It compares complete snapshots at reset, request allocation, first
chunk, halfway and completion. Copy-on-write groups keep a transaction trial
or checkpoint from copying the whole sparse fabric directory for each chunk.

## Compiled workloads

The [C and Rust sources](../examples/v1-workloads) also produce verified
STRATA04 images for these workloads. Both engines run each compiled scenario,
including tails, parsing faults, overlap, delayed completions and live replay.
The [compiler report](../reports/v1-workload-compiler-report.json) records
the compiled evidence. The decoded fixtures below retain their own capacity
and architectural assertions.

## Encoded workloads

Each verified fixture exercises both engines. The workload suite uses V1
assembler output, with the independent expected results summarized below.

| Workload | Independent expectation |
|---|---|
| Dot product | Integer-valued f32 inputs give exact sums from a scalar integer oracle, including zero length and scalar tails. The PDF's rotating 4,096-element kernel runs 512 loaded iterations and three drain iterations. The warmed native call measures 535 cycles inside the kernel with one quiet RRB restoration, matching the 534-cycle PDF schedule plus that operation. |
| Matrix multiply | Signed integer host multiplication checks a two-row by eight-column tile, zero-depth output and writes at the row and column fringes. Output canaries verify the valid byte extents. |
| LEB128 | A contiguous stream covers one-, two-, three- and ten-byte values, a redundant zero encoding, empty input, truncation and overflow. An error preserves the already decoded prefix. |
| CRC32C and AES | The CRC uses a normal-polynomial oracle for full chunks and scalar tails. AES-128 uses the ten encryption rounds with known outputs, two packed blocks and a one-block output that preserves its neighbor. |
| DMA copy | A byte-level memmove oracle checks zero size, disjoint ranges and both overlap directions. Two outstanding requests and delayed responses exercise the readback and consuming waits. |
| Pointer chasing | An independent traversal checks null termination, a bounded cycle, exact response consumption and the stored XOR of visited addresses. |

## Fixed results and numerical conformance

The encoded memory tests pair each local load and gather with a consumer at
the first readable cycle and one cycle early. Cache tests check the
four-cycle predicate for hits and misses, along with loaded data and stored
bytes. The control-port test exercises all three branch ports and a
`loop.set` that writes eight predicate bits, LC, EC and RRB simultaneously.
Lowering the branch or predicate capacity by one causes the verifier to
reject the program. Single-cycle consumers observe the old value within the
producer bundle and the new value in the next bundle.

The [encoded numerical cases](../tests/v1_numerics.rs) check exact
writebacks for all four floating formats, all six integer lane formats,
64-bit integer arithmetic, fused sums, both integer dot modes, balanced
reductions and all 100 vector conversion type pairs. The conversion oracle
compares the exact source value against neighboring representable endpoints.
Explicit bit patterns cover signed zero, signaling and quiet NaNs,
subnormals, overflow, ties and conversion saturation.

The [cycle sweep](../reports/v1-cycle-numerical-sweep-report.json) and
[functional sweep](../reports/v1-functional-numerical-sweep-report.json)
each check 4,833,279,996 binary32 input and operation pairs. They check the
initial binary32 rounding and the subsequent precision reduction separately.
The directed intervals, MPFR refinements and omitted-range proofs are
described in [the numerical audit](v1-cycle.md). Encoded fixtures check the
special branches in both engines.

## Reference gate and next milestone

The final gate closes all 45 reference rows. The compiler row remains open.

- **Full-profile compiler validation — high.** Extend the [V1 native compiler](backend.md#out-of-line-v1-native-calls)
  with V1 memory placement and instruction-family lowering for the full
  workload set.
