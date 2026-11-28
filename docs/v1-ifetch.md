# Fetched V1 instruction staging

The [instruction staging profile](../profiles/rtl-v1-ifetch-fetch.json)
extends the [global-copy profile](v1-dma-copy.md) with `ifetch` on tags 0
and 1. It admits independently verified STRATA04 images with one reset
context in Mode F or T. The context starts in supervisor mode. The installed
code is a contiguous prefix of instruction SRAM.

The command uses a DRAM or shared source and a byte offset into the inactive
instruction suffix. The destination and length must be multiples of four.
The issue stage checks complete ranges before allocation. It rejects overlap
with installed code or another live staging lease. Staging and local-store
leases protect separate address spaces even at equal numeric offsets.

Inbound bytes first arrive in the tagged DMA payload SRAM. The consuming
`dma.wait` writes up to 32 staged bytes per service edge into inactive
instruction SRAM. The existing service budget accounts for staging alongside
outbound local reads. The bank splitter handles row crossings and the last
legal instruction word using the existing write port on each bank.

## Publication and loading

A successful consuming wait asserts `ifetch_publish` with the tag, generation,
source, destination and extent of the completed request under
`execution_epoch`. The same-edge final beat belongs to that publication.
Zero-byte requests consume a tag through a wait without publishing bytes.
An error or deadline failure keeps the request and lease with the fault.

Service beats may overwrite inactive scratch words before publication.
An earlier receipt describes the bytes captured at its publication boundary.
An installer must match the receipt identity and exact byte contents again
before activation, including after an overlapping request.

The stopped host load accepts one ordered code-prefix upload and one complete
ordered return bitmap, including zero words. Successful start requires a
strictly newer epoch and the exact uploaded code length. An increased length
alone cannot expose inactive SRAM. The trusted loader validates instruction
and permission contents, initializes data and checks stopped-state eligibility.
Both preparation and loop buffers reset when the load starts execution.
After a hard reset the host must supply a fresh epoch across reset or flush
old fabric events before reusing an epoch.

Dynamic activation of a consumed staging ticket, executable overlays, and
retained-continuation checks in a hardware installation adapter are subsequent
work. This profile also leaves physical memory transport and board measurement
to their separate milestones.

## Evidence

The differential fixtures compare complete staged bytes, issue cycles, waits,
faults, leases and local SRAM across both reference engines and fetched RTL.
They exercise early and late completion, exact Mode T deadlines, failed waits,
same-boundary tag reuse, stale epoch and generation events, an aligned write
at the last instruction word, and zero work. The testbench reads back the
physical banks and attempts a raw start at a larger limit after staging.

```sh
cargo test --offline --test v1_fetched_ifetch_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-ifetch
python3 scripts/check.py --native-frontends
```
