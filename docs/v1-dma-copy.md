# Global DMA copy in fetched V1 RTL

The [copy profile](../profiles/rtl-v1-dma-copy-fetch.json) adds
`dma.copy` to the two-tag [list-DMA profile](v1-dma-lists.md). The core
checks both DRAM or shared intervals and the 16 MiB reference byte
limit before allocating a tag. An invalid endpoint cancels the whole
bundle. A zero-byte copy reserves an already-completed tag and skips
address validation.

Both endpoints are external, so a copy holds no local lease and does
not consume the local DMA service. It can commit an external beat on
the same boundary that an inbound wait uses all 32 local service
bytes. It shares the other DMA operations' generation, request order,
and Mode F and T wait rules.

## Trusted fabric interface

`dma_copy` marks the issued transfer. `dma_copy_snapshot` marks
overlap between its complete source and destination ranges. On the
first accepted beat of an overlapping copy, the trusted fabric
captures the entire source before making any bytes visible at the
destination. This sampling boundary observes earlier external writes.
Each transfer has its own snapshot.

`dma_offer_copy` qualifies a copy offer. The offer gives the captured
source and destination plus the current offset. The fabric obtains the
data from external memory, using the snapshot when required.
Progress and response inputs use the same epoch and generation checks
as put. The fabric commits only the exact `dma_commit_bytes` reported
at an accepted event. A terminal error must repeat the already
confirmed prefix. The consuming wait retains that prefix and reports
the error without replaying the command.

The RTL implements allocation, range and overlap checks, offer
geometry, progress, and wait timing. The snapshot storage and external
memory implementation belong to the trusted fabric. The differential
test fabric samples its own sparse memory and commits its own bytes
at those boundaries. The tests compare both overlap directions,
cross-region copies, fail-after-prefix, and mixed inbound and outbound
schedules against both reference engines and independent memory
expectations.

```sh
cargo test --offline --test v1_fetched_dma_copy_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-dma-copy
```
