# Leased outbound DMA in fetched V1 RTL

The [duplex profile](../profiles/rtl-v1-dma-put-fetch.json) runs linear
`dma.put` alongside `dma.get`, `dma.get2d`, and `dma.wait`. Two tags share the
32-byte DMA service on one enabled context in Mode F or T. The existing inbound
profile remains selectable. The verified loader restricts this profile to the
reference memory map with DRAM and shared external endpoints.

## Local data and timing

A put captures its local source, external destination, extent, tag and
generation at issue. Source bytes retain a read lease through a successful
consuming wait. Reads can overlap that lease. Stores and other writable leases
must be disjoint. Failed waits preserve the lease and tag.

The oldest pending outbound tag offers a packed beat, with its destination
address, offset, generation and byte count. Commands and accepted events look
ahead one boundary to schedule synchronous source reads. A 32-byte unaligned
beat can span five 64-bit words, so each local bank has two additional
synchronous read ports. If a put launches on the same boundary that a get
publishes its last local slice, the read path forwards those bytes. Normal
issue and load ports remain available during DMA service.

The logical DMA budget is 32 bytes per core cycle. An already-ready inbound
wait reserves its service before external events. An inbound response arriving
on the current boundary can use the capacity remaining after earlier events. The inbound
SRAM path can stage physical writes ahead of their logical service because
debug reads and subsequent instructions see the committed view until the wait
publishes. A successful put wait consumes its tag without a second movement of
data. A timed wait keeps its configured deadline even when its response is ready
early. External writes can occur before that deadline.

## Trusted fabric interface

- `dma_request` and `dma_put` identify a nonempty outbound command. The request
  fields provide the captured source, destination, extent, tag, generation and
  request sequence. Empty commands allocate an immediately completed tag.
- `dma_offer_valid` qualifies `dma_offer_tag`, `dma_offer_generation`,
  `dma_offer_address`, `dma_offer_offset`, `dma_offer_bytes` and `dma_offer_data`.
  Data starts in the low byte and bytes past the offered count are zero.
- A progress event supplies the execution epoch, tag, generation and new
  confirmed cursor. The cursor must advance by the entire offered beat.
  A success response may confirm the final beat. An error response supplies
  the exact already-confirmed byte prefix. A progress event and response can
  share a boundary, with progress applied first and at most one beat committed.
- The fabric commits `dma_commit_bytes` bytes from the offered beat on the
  accepted event boundary. It must not write on an offer alone.
  `dma_confirmed` exposes the retained byte cursor for each allocated tag.
  Stale events and impossible cursor transitions are rejected.

The profile provides one terminal response per boundary, with a separate
progress input. The trusted fabric presents accepted events in command order.
The core finishes eligible events on the final fixed-drain boundary before
exposing the saved fault. The stopped core closes the event interface.
The debug interface preserves the failed tag and confirmed prefix. The
[list-DMA profile](v1-dma-lists.md) reuses this path for scatter. Live-resource
supervisor return, remote-local ownership, global DMA copy, and AXI
integration are later milestones.

## Reproduce

```sh
cargo test --offline --test v1_fetched_dma_put_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-dma-put
```
