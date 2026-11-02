# Counted-loop exit measurements — v0.12

The gate covers 1968 staged/split result-oracle checks, 90 compiled RTL programs, 12 callee-fault repair variants, and 15 malformed-option rejections. Each strategy uses all three allocators; independent model state, full local memory, issue timing and normalized control snapshots match fetched RTL.

Block-local results below use the final input listed in the machine-readable reports. Baseline is the original non-counted v0.10 lowering; staged is the v0.11 all-mode strategy. Traffic counts explicit local bytes including private frames. Frames are static function-frame sums; peak recursion depth is separate.

| Fixture | Baseline cycles | Staged → split cycles | Staged → split local bytes | Code bytes | Frame bytes |
|---|---:|---:|---:|---:|---:|
| memory | 1625 | 1334 → 1285 | 2416 → 2208 | 1264 → 1284 | 160 |
| nested_calls | 2976 | 2858 → 2737 | 5120 → 4688 | 1944 → 1984 | 288 |
| borrowed | 1073 | 977 → 977 | 1600 → 1600 | 1220 → 1220 | 160 |
| recursive | 1106 | 1139 → 1064 | 2024 → 1784 | 1236 → 1256 | 160 |
| mutual | 1106 | 1143 → 1068 | 2024 → 1784 | 2252 → 2292 | 288 |
| phi_cycles | 637 | 667 → 543 | 1568 → 1184 | 1120 → 1140 | 192 |
| pressure | 3834 | 5212 → 4248 | 12216 → 9624 | 14632 → 14652 | 2368 |
| rust_memory | 1269 | 1299 → 1262 | 1960 → 1848 | 4648 → 4668 | 448 |

The PHI-cycle, pressure and C-memory fixtures strictly reduce cycles and traffic under every allocator. No-exit-PHI loops retain identical executable bytes. Baseline and prepared-only modes also retain identical bytes. Frames do not grow. All-mode pressure still costs more than the original non-counted baseline; this result is retained rather than described as a universal improvement.

The optimization uses existing LC reads, complementary predicates and branches. It does not change the ISA, profile fingerprints, RTL, ABI defaults or register pool. Split final exits avoid applying header PHIs on the final iteration. Staged lowering remains selectable with `--loop-exits staged`; final-byte verification and baseline fallback remain mandatory.

Full mode/allocator reports include code size, static spill counts, local traffic, core cycles, compilation time, slot utilization and fetch counters. Hardware frequency, fit, power and board execution remain unmeasured; existing v0.11 hardware synthesis applies to the unchanged RTL.
