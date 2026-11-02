# Control-flow acceptance and measurements — v0.11

All 29 acceptance stages pass, including 83 Rust integration tests and both RTL lints. The four-mode suite performs 912 independent result comparisons, 42 compiled fetched-RTL executions and 6 compiled callee-fault repair/retry cases. Separate ISA tests cover 31 prepared programs, 32 counted programs, four full-capacity counted runs, and eight shared control fault scenarios.

Prepared control, counted-loop preservation/buffering and compiler integration gates pass. Typed commands and the standalone backend default to `all`; native calls remain opt-in and allocation remains block-local. The legacy text compiler is unchanged.

The table uses block-local allocation at the final input listed in the JSON report. Arguments are seeded before execution, so cycles exclude the optional boot argument bundle used by RTL comparisons. Frames sum static function frames, not recursion depth. Code is encoded bytes, traffic is explicit local-memory bytes including frames, and compile time includes frontend/emission/verification.

| Fixture | Baseline → all cycles | Change | Code bytes | Frame bytes | Local traffic bytes | Compile seconds |
|---|---:|---:|---:|---:|---:|---:|
| memory | 1625 → 1334 | -17.9% | 1212 → 1264 | 160 → 160 | 2448 → 2416 | 0.0931 → 0.1098 |
| nested_calls | 2976 → 2858 | -4.0% | 1704 → 1944 | 224 → 288 | 4440 → 5120 | 0.1046 → 0.1260 |
| borrowed | 1073 → 977 | -8.9% | 1184 → 1220 | 160 → 160 | 1528 → 1600 | 0.0907 → 0.1106 |
| recursive | 1106 → 1139 | +3.0% | 1068 → 1236 | 160 → 160 | 1664 → 2024 | 0.0847 → 0.1078 |
| mutual | 1106 → 1143 | +3.3% | 1948 → 2252 | 288 → 288 | 1664 → 2024 | 0.1069 → 0.1976 |
| phi_cycles | 637 → 667 | +4.7% | 576 → 1120 | 96 → 192 | 1200 → 1568 | 0.0441 → 0.0509 |
| pressure | 3834 → 5212 | +35.9% | 8288 → 14632 | 1088 → 2368 | 8424 → 12216 | 0.1755 → 0.2904 |
| rust_memory | 1269 → 1299 | +2.4% | 4296 → 4648 | 384 → 448 | 1704 → 1960 | 0.2213 → 0.2128 |

The C memory fixture is the designated strict control-overhead improvement: all three allocators reduce cycles and actually use the loop buffer. PHI-heavy and pressure cases show regressions from conservative exit staging and normalization; those results are retained. Profitability selection, coalescing and live-range splitting remain future work.

The JSON report includes all four modes and all three allocators, static spill counts, dynamic slot reservations and per-case fetch counters. Reference utilization divides issued operations by cycles × 8; implemented scalar utilization uses cycles × 5. Counts include false guards and nops and exclude L syllables; they do not measure useful-work throughput. `FETCHES` counts primary/preparation bundle requests and selected loop hits, including startup/retry primary requests.

Warm restart checks additionally inspect cleared branch/LC/preparation state and every loop valid bit before a repeated execution.

Every new RTL comparison checks scalar/branch registers, LC, normalized preparation entries, all tagged loop words, full local memory including stack, exact issue PCs/cycles and totals. Fault comparisons also check saved cause/PC/issue/drain timing. Full-size runs compare all 512 KiB, while reduced runs compare all 1 KiB.

Fallback evidence includes an unsafe emitted schedule rejected by the driver, optimized code-capacity overflow rejected by the standalone verifier, and ordinary lowering with diagnostics for unknown trips, unsupported exits and irreducible CFGs. Old artifact fingerprints are invalid; rebuild scheduled files.

The refreshed coarse core synthesis checks both synchronous read paths in each of sixteen instruction SRAM banks, explicit preparation/loop storage, no latches and no unresolved structures. Resource counts are macro/word-level counts. FPGA frequency, fit, power and physical board execution remain unmeasured.
