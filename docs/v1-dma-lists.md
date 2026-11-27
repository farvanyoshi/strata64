# Gather and scatter DMA in fetched V1 RTL

The [list-DMA profile](../profiles/rtl-v1-dma-list-fetch.json) adds
`dma.gather` and `dma.scatter` to the two-tag [duplex DMA profile](v1-outbound-dma.md).
It uses one reset context, DRAM and shared endpoints, and explicit Mode F
or Mode T waits. The linear and strided profiles remain selectable.

## List reads and leases

At issue the core captures the packed local payload address, local list
address, block count, block width, tag, and generation. It checks the byte
product and both local endpoints before allocation. The descriptor list
holds a read lease. The payload has a write lease for gather and a read
lease for scatter. Commands can share descriptor bytes under read leases.
An overlapping writer or a gather whose payload overlaps its list is
rejected. A zero-byte command allocates a completed tag without checking
addresses or reading descriptors.

The core reads descriptors asynchronously in list order, using one
dedicated synchronous read per local bank. A descriptor is eight bytes.
It can span two adjacent words in different banks. Inbound publication
forwards any intersecting bytes on the boundary that admits a new
descriptor read. The instruction issue ports remain independent.

## Fabric events

- `dma_list` marks the request as a list operation. The request carries
  the local list and payload addresses, number of blocks, and bytes per
  block through the existing source, destination, rows, and row-bytes
  fields. `dma_put` distinguishes scatter from gather.
- The core offers the current descriptor with its tag, generation, index,
  raw target and full-block aperture check. For gather, the trusted fabric
  acknowledges each descriptor with the matching execution epoch, tag,
  generation, and index, then provides the packed data through the
  existing ingress port. The last acknowledgment can tie with the
  response. A successful valid gather response requires the whole list
  and packed payload. A known invalid entry produces a terminal tag
  error through the response and leaves the local destination unpublished.
- Since descriptor reads take time, a fabric that acknowledges one
  descriptor per boundary needs at least one boundary per gather entry
  before it can report success. The Mode T budget has to cover descriptor
  delivery, external response and local publication. The explicit wait
  raises Deadline if that budget is missed.
- Scatter prefetches the current descriptor and payload in parallel.
  Each offered write stops at the end of its block or at 32 bytes,
  whichever comes first. The trusted fabric commits only accepted
  progress or terminal beats. Writes to duplicate or overlapping
  external ranges take effect in list order.
- Scatter progress and error inputs use the exact committed **byte**
  cursor. `dma_confirmed_blocks` counts only complete scatter blocks.
  A partial block remains externally visible after failure, while the
  saved architectural progress is measured in completed blocks. A success
  response that names the last chunk of an invalid target reports a tag
  error without writing the chunk.

Already-ready inbound waits reserve service first. External scatter
beats use the capacity left that boundary. Inbound results publish
atomically at the consuming wait. Hardware fault service retains the
allocated tags and both local leases. The [global copy profile](v1-dma-copy.md)
uses the same tag and wait engine for external-only transfers. Live-resource
recovery, remote-local ownership, AXI, and board timing remain separate work.

## Reproduce

```sh
cargo test --offline --test v1_fetched_dma_list_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-dma-list
```

The differential tests compare actual descriptor and data order,
publication boundaries, register and local-store state, and retained
progress against both reference engines. Standalone checks exercise
widened local and global bounds, acknowledgment identity, and scatter
cursor transitions across block widths.
