# Fetched scalar core

`strata_scalar_core` wraps `strata_scalar_issue` with a synchronous instruction store and stopped-state host loading. It implements the 39 instructions listed in `profiles/rtl-scalar-core.json`, including native/prepared transfers and LC. There are two M lanes, two I lanes and one B lane. Unsupported operations, including predicated-off ones, are rejected by the software target verifier.

## Loading protocol

1. Assert reset for a clock edge, then deassert it. `running` must be false before loading.
2. Present verified code syllables using `code_address`, `code_data`, and `code_write`, one syllable per clock edge. Code addresses are syllable indices, not bytes.
3. Load every return-target bitmap word, including zero entries, from the matching `.targets.hex` and verify the image manifest before starting. Initialize any local memory the program may read, using the 64-bit `local_address`, `local_data`, and `local_write` port. Local host addresses are **64-bit word indices**. SRAM is not reset or automatically zeroed; the testbench explicitly initializes it.
4. Set `program_words` to the executable syllable count and pulse `start`. The first synchronous instruction fetch occurs on this edge, and execution starts on the following edge with architectural cycle zero. This startup fetch is excluded from execution-cycle reports and included in primary-fetch request counters.
5. Observe `halted`, `fault`, `running`, `pc`, `cycle`, and `pipeline_busy`. Wait for `running` to clear before modifying memory or restarting. Start requests during execution are ignored. Host code and local writes during execution are ignored.

The exported image manifest records the word count and target descriptor fingerprint; the host must validate it and use parameters matching the selected profile. The RTL does not implement the verifier, authentication, a physical loader transport, or an AXI interface. Loading unverified instructions is outside its execution contract.

Both parameter capacities must be powers of two; CODE_WORDS >= 32 and LOCAL_BYTES >= 16. Defaults are 32768 code words (128 KiB) and 524288 local bytes (512 KiB). The test configuration uses CODE_WORDS=1024 and LOCAL_BYTES=1024 and has a distinct ELF profile.

## Instruction delivery

The store has sixteen independently addressed 32-bit banks. On a primary request, every bank synchronously fetches the row needed by the next bundle; banks below the next PC's low four bits fetch the following row. Reordering these sixteen bank outputs produces twelve consecutive syllables from any alignment, including a bundle crossing a 64-byte boundary. The stop bit selects bundle length. Declared code limits and missing stop bits produce terminal fetch faults.

The execution stage exposes its next PC combinationally. Not-taken branches continue at one bundle per cycle; taken unprepared branches retain exactly two empty cycles even when the target data is already available. Nop durations include their own issue cycle. Fetching continues at issue edges and the bank outputs remain stable during bubbles. There is no branch prediction. Version 0.11 adds eight prepared first-bundle buffers on independent second synchronous read ports and a sixteen-bank, 128-syllable tagged counted-loop buffer. A complete hit suppresses primary SRAM reads; misses retain the advertised transfer timing. Selected data is latched before current-issue fills or branch-register writes can invalidate it.

## Execution and writeback

Registers read one pre-issue snapshot. One-cycle integer and compare results write on that cycle's edge. A local load captures raw SRAM data at issue, converts byte offset/width during the next stage, and writes its destination at the third edge. Stores use explicit byte enables and become visible to subsequent bundles after one edge.

Low multiply results use a three-cycle path; signed/unsigned high halves use four cycles. Separate pipeline paths prevent a later low multiply from overwriting an earlier high-half result. New operations may issue every cycle. These paths include architectural latency padding; no device clock frequency is claimed for the arithmetic critical paths.

In-flight operations write back during branch/nop bubbles. The verifier checks RAW/WAW safety, quiet halt, mutually exclusive same-bundle writes and total future writeback budgets; the hardware does not stall for hazards. The flop/multiport register-file mapping and SRAM port implementation still need FPGA-specific work.

## Faults and debugging

Alignment, bounds and same-bundle overlapping local accesses involving a store are checked before applying any operation from that bundle. The whole current bundle is cancelled on fault; its PC remains visible. Earlier operations continue draining through their existing pipelines. Saved fault PC/cause/cycle and drained host service are implemented; instruction-level handler entry and interrupts remain unfinished. A new start resets register/predicate/pipeline state and restarts at PC zero; memory contents are retained.

The debug register port reads registers asynchronously and always reports r0 as zero. The local debug port reads one 64-bit word asynchronously. Debug reads do not change architectural cycle counts. They create real mapping requirements: the current synthesis macro has two synchronous compute read ports and one asynchronous debug port. It is not yet a guaranteed block-RAM mapping on a selected FPGA.

## Evidence

`scripts/test_core.py` loads the RTL SRAM through these host ports, executes the core without host-fed bundles, and compares registers, local bytes and exact issue timing with the Rust event model. It separately tests fault cancellation and drain behavior, and runs a full-size configuration with the last instruction and last local-store word in use. Valid programs are also independently checked by the Rust interpreter and integer-oracle suite. Host-serviced fault tests compare saved PC/cause, issue/drain cycles, resumed total cycles and all registers across RTL and both software engines for loads, low/high multiplies and mixed pending work. Async and speculative state preservation is tested in software only.

`scripts/synthesize_core.py` checks the full default capacities, sixteen instruction banks with two synchronous read ports each, explicit target/loop buffers, two synchronous local read ports, structural consistency and absence of latches. It preserves memories and word-level arithmetic; it does not map a device, close timing or validate physical hardware.

After trap_ready, repair registers with trap_register_write/trap_register/trap_value or local memory using the stopped host port. Pulse trap_resume to refetch the saved fault PC without resetting context. Code writes remain blocked while fault is saved. Host servicing and the resume fetch do not advance the architectural cycle counter. Fault codes: 1 data access, 2 fetch, 6 illegal instruction; software additionally supports 3 poison, 4 malformed varint and 5 deadline.


## Native control extension (0.9)

The fetched core adds eight 64-bit branch registers, bget/bset, native call/return
and a one-bit-per-syllable return bitmap (4 KiB at full capacity). The target host
ports are target_write, target_address (32-bit bitmap-word index, code-address
port width) and target_data. Load every word, including zeros, from the exported
.targets.hex before starting. Code and bitmap writes are accepted only while
stopped, not faulted and not starting. Reset/start clears branch registers but
permission SRAM is retained, making complete reload mandatory.

Return membership is asynchronously checked with full-width bounds before
issue, so legal native calls/returns use one cycle with a ready matching preparation entry and otherwise retain three, without hidden fetch stalls. The trusted software loader verifies bytes/metadata; hardware does not
authenticate the host or prove call nesting. Debug ports debug_branch_register/
debug_branch_value and repair ports trap_branch_write/trap_branch_register use
3-bit branch indices; repair shares trap_value and is admitted at trap_ready.
Saved branch registers survive faults/resume. Scalar repair interfaces remain.

The testbench loads the native bitmap with +native, seeds stale permissions with
+stale_bitmap and can initialize/dump full local memory with +all_memory. New
native/global tests compare all branch registers and complete stack memory.
The refreshed coarse report separately lists 32,768 permission bits and 512
branch-register bits. The asynchronous bitmap and multiport branch bank require
device-specific mapping; no clock frequency, fit or board result is claimed.

## Prepared/counted debug and repair (0.11)

The indexed preparation debug ports expose token validity, target PC, remaining
modeled age and the first complete bundle, hiding early payloads until ready.
The indexed loop debug ports expose full-PC tags/validity/data for all 128 words;
LC, active interval and three fetch counters have read-only outputs. `trap_counter_write`
shares `trap_value` and is admitted only at `trap_ready`. Branch repair invalidates
its preparation slot; scalar/counter repair cannot fabricate ready preparation.
Restart clears buffer validity, branch registers and LC. Fault/drain/resume retains
defined cache state; host servicing itself consumes no modeled cycles.

See prepared-control.md for the timing/encoding contract, control-flow.md for
measurements, and the current full-capacity coarse synthesis report for resources.
