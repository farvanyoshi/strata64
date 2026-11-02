# Source audit and architecture decisions

This ledger distinguishes **R** retained PDF rule, **C** clarification where the
proposal omitted a necessary detail, and **D** deliberate deviation/restriction.
Each decision is normative through its linked specification, not an informal
suggestion. Prototype behavior is not automatically chosen merely because code
already exists. No pending user choice is required for this baseline.

## Decisions

| ID | Kind | PDF basis | Decision and reason | Normative home |
|---|---|---|---|---|
| 01 | R | §§4–5 | Eight slots2M/2I/2F/X/B, four contexts, register banks, ACT32/SSB16/t16/d8 retained | machine M1–2 |
| 02 | C | §§5,8 | One512 KiB local store per core shared by contexts; disjoint ownership/cache regions avoid pretending four contexts have four stores | machine M1; memory G1 |
| 03 | C | §6 | Allocate163 entries with typed descriptors; unused encodings/bits/types illegal, preserving the two literal examples | instructions; isa.json |
| 04 | D | §6.1 vs existing implementation | Direct even predicate destination plus optional mode L replaces unfinished pair-index layout; p1 exists but is not a compare-pair destination | instructions I1 |
| 05 | C | §6.1 | Immediate L signed34/62, descriptor L explicitly distinct; memory scaled short post/long byte post/offset,FMA/DMA operands fully packed | instructions I3–4; catalog formats |
| 06 | C | §6.3 | Full64 constants require multiple ops, not impossible signed62 representation | machine M3 |
| 07 | D | §§6.2,9.1 | WAW exceptions only proved complementary guards or homogeneous componentwise predicate reductions; guard false `.unc` writes included; poisoned reductions force both outputs clear | machine M4; instructions I1 |
| 08 | C | §7 | Core-cycle latency versus per-thread opportunity, pre-issue reads, physical destination binding and explicit9-scalar/5-vector/3-branch writeback ports plus wait paths; includes implicit post destinations | machine M4; system H1 |
| 09 | D | §7.2 | Forbid any new pending-destination write until previous readiness, stronger than merely ordered landing; simplifies restart and finite verification | machine M4 |
| 10 | C | §§7.3,13 | Four **core** cycles for bprep, explicit tokens/generations, duplicate selection, real buffers and handoff; no physical-host-time aging | machine M6 |
| 11 | C | §6.2 fetch claim | Bank-crossing fetch required; an aligned64-byte read alone cannot cover every48-byte unaligned bundle | machine M6 |
| 12 | C | §8 | Little endian, natural alignment, nonwrapping ranges, separate local/global/code address units; global region encoding fixed | machine M1; memory G1 |
| 13 | C | §§8.3,8.9 | Global reads sample external linearization; stores/atomics use async tags, memory-side total order and explicit fence | memory G1/W1 |
| 14 | C | §8.4 | T wait starts at execution, completion deadline inclusive, early data hidden, interrupted wait retains deadline | memory W1 |
| 15 | D | §8.4 security prose | T is not automatic constant-time execution, isolation or general side-channel immunity | system H1/V1 |
| 16 | C | §§8.2,8.6 | DMA directions,2D signed stride,list formats, bounds, zero sizes, memmove snapshots and leases fully defined | memory D1 |
| 17 | C | §§8,13 | Inbound DMA publication at consuming wait preserves deterministic local visibility; external writes may precede wait and cannot roll back | memory D1/W1 |
| 18 | C | §8.6 | Deterministic cache indexing/victims/LRU/RR, fill/flush failures, pin limits, dirty invalidation and per-set4-cycle reservations | memory C1 |
| 19 | R | §8.8 | Default128 KiB,4-way,64-byte LRU; unknown sites tier D, no implicit fills | memory C1; system C1 |
| 20 | C | §8.9 | Mailbox FIFO depth16, release/acquire semantics, ack versus consumption and explicit ownership transfer | memory B1 |
| 21 | D | §9 general guarding | Resource commands/waits/calls/loop control are unguarded or explicitly restricted; false guarding cannot create ambiguous tag state | catalog; instructions I5 |
| 22 | C | §§9.3,10 | Bit-exact NaNs, subnormals, signed zeros, conversions, lane order, reduction tree, integer wrap and dot order | numerics N1–3 |
| 23 | D | §10.1 | Approximation becomes one bit-exact quantization oracle, not any answer within2^-12; no blanket full-precision-one-refinement claim | numerics N4 |
| 24 | C | §10.2 | AES/SHA register packing and rounds pinned to specific standards; CRC complement/byte order and malformed varints defined | numerics X1–2 |
| 25 | C | §11.2 | Poison arithmetic gives zero payload; mov/sel copy; memory addresses and irreversible uses fault; numeric NaN is separate | instructions I2 |
| 26 | D | §§9.2,11 | Speculative ld/st families are eight-byte only in v1; byte/vector recovery expands explicitly | instructions I3; memory S1–2 |
| 27 | C | §11.3 | ACT tracks physical identity+address+width, oldest eviction, all visible local writes; ld.c address mismatch reloads | memory S1 |
| 28 | D | §§11.4,13.1 | Commit fixed16, actual drain bound16; no six-cycle promise. Dedicated multi-pumped commit capacity and visibility leases stated | memory S2/D1; system T1 |
| 29 | C | §12 | Mapping bound at issue, stage injection under new RRB, no final rotation, zero-trip guard, EC meaning and nested saves | machine M5 |
| 30 | C | §12.4 |128-syllable tagged loop buffer, no correctness-size bound, deterministic misses/no added cycles, survives calls/faults | machine M6 |
| 31 | C | §13.1 | Causes/priority/privilege/trap bank/window/eret and double fault specified; async external errors deferred, not falsely known at issue | system S1/T1 |
| 32 | D | §13.2 | Outstanding resources suspended at trap entry; calls close them. Interrupts preserve wait deadline and remaining explicit delays | system T1 |
| 33 | C | §13.3 | Shared resource verification and exact owner/wakeup/idle rules; F and T independent of scheduler choice | system H1 |
| 34 | D | §9.4 | Calls link b0 only; arbitrary register-linked calls remain outside v1. Prepared branches and direct-call trampolines suffice for declared targets | instructions I5; system V1 |
| 35 | C | §§5,7.4 | Full bare-metal ABI, RRB0 at calls, stack/frame/global pointers, rotating preservation and typed signatures | system A1 |
| 36 | C | §§7.4,8 ifetch | Dynamic code never executable merely from DMA; stopped verified atomic installation/epoch/control maps required | system E1 |
| 37 | D | §7.4 trust claims | Return whitelist proves legal destinations, not exact nesting; verifier is timing/resource proof, not source/memory correctness | system V1 |
| 38 | C | §7.5 | Full architecture has STRATA04 namespace, exact SHA-256 bindings; legacy scalar layout not silently upgraded | system E1 |
| 39 | C | §§15–16 | Mandatory matching profiles for profile-dependent production optimization; conservative bootstrap/correct fallback permitted | system C1 |
| 40 | R | §16.3 | Matrix tiles,multiway branches,register transactions reserved outside base; no invented opcode promise | README; conformance |

## Coverage of all source sections

| PDF section/pages | Reviewed disposition |
|---|---|
|1 pp1–2 | Design principles retained; throughput/power/security predictions need measurement |
|2 pp2–3 | Historical motivation, not a binary or conformance requirement |
|3 pp3–5 | All listed accelerated families allocated; fleet statistics not copied as acceptance criteria |
|4 pp5–7 | Slot mix,pipelines,fetch and advertised initiation rates specified; physical attainability unmeasured |
|5 pp7–9 | Every named state item and reset/checkpoint/ownership rule specified |
|6 pp9–11 | Field map,bundles,extensions,operand capacity,compare conflict and both words covered |
|7 pp11–13 | Every listed latency class,reservations,LEQ,branches,verifier and portability covered |
|8.1–8.4 pp14–16 | Local/global separation,DMA,async and F/T protocol covered |
|8.5–8.9 pp16–20 | Full hierarchy,cache,placement,mailboxes,multicore visibility covered |
|9.1 pp20–21 | All integer families,predicate variants and special-register access covered |
|9.2 pp21–22 | All load widths/post forms,DMA,global/atomics,ifetch,speculation covered |
|9.3 p22 | Scalar/vector arithmetic,select,permute,extract,reduce,convert covered |
|9.4 p23 | Direct/register/call/return,prep,loop,set/check/nop covered |
|10 pp23–25 | Dot/approximation/CRC/hash/AES/SHA/varint/bit/string families covered |
|11 pp26–28 | Predication,poison,ACT,SSB,value speculation and limits covered |
|12 pp29–30 | Rotation,stage pipeline,counted loops,zero case and nested preservation covered |
|13 pp30–32 | Precise faults,async errors,interrupt waits,4 contexts and qualified guarantees covered |
|14 pp32–34 | Exact rotation model audited; numerical/ABI/zero-tail limits below |
|15 pp34–37 | Compiler/IR/profile contracts specified; backend implementation remains separate work |
|16 pp37–39 | Claims,known losses and reserved extensions explicitly outside completion assumptions |
|Sources p39 | Algorithm references pinned where normative; fleet/history sources remain motivation |

## Dot-product worked example: what its claim actually establishes

The PDF schedule uses LC=N-1, EC=4, vector bands16–19/20–23/24–28,
zero seeds physical22..25, stage p8/p11, issue-bound destinations, and no rotation
on final fallthrough. These choices give N loads/FMA pairs over N+3 loop bundles.
With three setup and sixteen cleanup/return cycles, its **microkernel schedule**
is N+22 for positive N=n/8 and a ready prepared return; otherwise N+24. For4096
floats this is534/536 core cycles before caller work, not a measured FPGA result.
It assumes one issuing context, not four-way interleave. Vector post-increment
uses compact scaled rb=1 (+32 bytes) and writes the base at latency1 while data
arrives at latency3. Delaying the base until the data would make its II=1 loop
illegal; giving every post-increment an L would expand its20-byte body to28.
The new format explicitly avoids both omissions in the original encoding draft. Each FMA counts16 FLOPs;
cleanup arithmetic and what counts as useful work must be stated in reports.

`scripts/audit_dot.py` checks rotation/seeds using unit values; the independent
`make check-spec` audit additionally uses differing signed lane values, physical
pending-destination/readiness checks and a scalar dot oracle for positive trips.
Neither is encoded full-vector execution or an IEEE implementation test. f32
rounding may make a cyclic-four-accumulator/tree result differ from sequential
C summation; a compiler needs explicit reassociation permission to use it.

Zero n needs a guard before subtracting1. n not a multiple of8 needs a scalar/
masked tail outside this kernel. The PDF register calling convention is a local
example, not ABI v1. Its final RRB is generally nonzero; **ABI v1 additionally
requires quiet RRB restoration before return** (one mov.rs instruction when no
other restoration is needed). Thus N+22 is not the cost of a fully ABI-conforming
call, and guards/frame/argument work add their actual instructions. Do not change
the simulator or weaken the ABI to force the example's advertised total.

## Compatibility and rationale

Full v1 preserves the published words and common scalar opcode numbers. It
intentionally does not claim old binaries are compatible: zero-payload poison,
full rotation, shared-context state, external read sampling, T zero rejection,
trap timing and core-wide CYCLE differ from prototype behavior/assumptions.
The existing profiles and generated scalar RTL constants are unchanged. The
full-reference JSON says `implemented:false`. Subsequent changes to this baseline
need an explicit revision, reason, migration note and renewed conformance evidence.
