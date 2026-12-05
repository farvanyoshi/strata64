# V1 fetched software-cache RTL

The cache uses the configuration, address mapping and replacement rules
in [C1](spec/memory.md#c1-software-cache). The standalone units are intended
for the fetched core's two M slots.

| Unit | Implemented behavior |
| --- | --- |
| `strata_sc_geometry` | Decode `sc.cfg`, check the entire local footprint, and map word or line accesses to the global aperture and physical entries. The issue stage supplies ownership, privilege, and quiescence checks. |
| `strata_sc_config` | Report the candidate local footprint and latch the accepted geometry. Reject configurations with retained resources, dirty or pinned tags, poisoned operands, malformed bits, or denied ownership. Clear tags and replacement state through the accepted configuration boundary. |
| `strata_sc_ways` | Match full backing identities, check pin eligibility, and select a deterministic invalid, LRU, or round-robin victim. Compute the replacement order after a visible hit or successful fill. |
| `strata_sc_reservations` | Track the exact four-cycle lookup interval and the set or full-cache claims of live DMA tags. Independent sets can issue together. Successful wait consumption releases a claim before the next issue. |
| `strata_sc_directory` | Place 2,048 tag entries in four interleaved banks. Two lookup sets and one ordered maintenance read can address the directory in parallel. The bank count stays fixed for one to four ways, including a three-way set that crosses a row. |
| `strata_sc_order_state` | Retain ranks and the round-robin head independently per set. Retiring operations read registered order, while issue queries observe the new order on the same boundary. |
| `strata_sc_lookup` | Connect two probes to configuration, the directory, set reservations, and replacement state. Admit cache effects only on accepted bundles. Publish fixed lookup results at c+4 and forward retiring store bytes to a simultaneous read. |
| `strata_sc_writeback` | Walk a captured dirty bitmap in entry order, validate external byte prefixes, and clear a dirty flag when the whole line is confirmed. A failed writeback holds its exact progress until retirement. |
| `strata_dma_cache_tags` | Share tag order and service capacity across cache and DMA requests. Present the next cache writeback read before the edge that advances the live head. |

The directory exposes older publications before current issue, including a
fill that becomes visible at the consuming wait. Current-bundle flag writes
reach the next boundary. The directory has three retiring flag ports for two
older store hits and one confirmed writeback, plus a separate fill port and
two issue flag ports. These updates can use distinct rows of the same bank.
The reservation checker prevents unsupported same-set overlaps before issue.
Configuration invalidates flags together. Lookup tags have asynchronous
reads. Backing data still belongs in local SRAM.

## Verification

Each `rtl/tb_sc_*.sv` bench exercises the corresponding component with an
independent oracle. The reservation test checks 1,635 boundaries each with
8 and 2,048 sets. The directory test checks 10,246 observations across all
2,048 entries and one through four ways, including disabled entries and
attempts to cross the maximum entry. It checks the three retiring flag ports
and a separate fill on four distinct rows of one bank in the same cycle.
The way policy checks 57,346 cases.
The order-state test checks 6,183 boundaries with 2,048 sets. The writeback
test checks 4,369 boundaries with a full 2,048-entry bitmap and exercises
partial failure, final-beat responses, and same-boundary tag reuse.

The composed lookup test runs with 16 and 2,048 entries. It exercises two
accepted M slots, precise hit and miss publication, cancellation of a newer
faulting bundle, the last local word, and byte forwarding from an older
store with read-first synchronous SRAM. The test adapter supplies a
validated fill install and consuming tag release at their publication
boundary. The full-size coarse netlist retains four 512 × 64-bit tag
memories and one 2,048 × 10-bit replacement memory, with no latches.

The cache scheduler provides a next-read tuple with the tag, generation,
entry, local address and line offset. It accounts for accepted progress,
terminal responses and same-edge allocation. A synchronous reader latches
the tuple, local bytes and directory backing address. It grants the current
offer only when the registered tuple matches. Mixed DMA/cache tests at 8 and
2,048 entries check consecutive beats, sparse flush lines, held grants,
stale generations and service shared with timed fills.

```sh
mkdir -p build
iverilog -g2012 -s tb_sc_directory -o build/sc_directory.vvp \
    rtl/strata_sc_tag_bank.sv rtl/strata_sc_directory.sv rtl/tb_sc_directory.sv
vvp build/sc_directory.vvp
verilator --lint-only -Wall --top-module strata_sc_directory \
    rtl/strata_sc_tag_bank.sv rtl/strata_sc_directory.sv
```

## Fetched profile

`rtl-v1-cache-fetch` inherits inactive instruction staging and adds the ten
software-cache instructions. The verified loader checks one reset context,
at most one cache backing range, and DMA tags 0 and 1. The cache configuration
must fit that range. Two guarded lookups can use distinct sets in the same
bundle, with results and hit stores retiring four cycles after issue.

Cache commands share the DMA tag slots and their 32-byte service budget.
The read-ahead path uses the existing outbound SRAM window and qualifies its
data by tag, generation, entry, address, and offset. Retiring cache stores
forward to the read path. The scheduler offers a dirty victim's outbound
chunks before admitting the fill response. Each confirmed chunk is
permanent, and the dirty flag clears only when the full line is confirmed.
The fill uses the existing private DMA SRAM view and installs the new clean
tag and data at the consuming wait. A failed fill retains the previous line.

```sh
cargo test --offline --test v1_fetched_cache_admission --test v1_fetched_cache_rtl
python3 scripts/synthesize_core.py --v1-cache
```

Both reference engines supply the expected issue and publication cycles,
registers, remaining tag leases, cache directory, and memory for the
differential cases. The fixtures exercise both wait modes, dirty eviction,
stale epochs and generations, partial writeback and ingress failures,
deadline expiry, and overlap with ordinary inbound DMA. The success
fixture also runs with 8 KiB of local SRAM. Full-capacity coarse synthesis
checks the shared service ports, directory and replacement memories, and
the two private fill payloads. Device timing and fit require board validation.
