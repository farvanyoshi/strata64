# Native scalar calls: experimental contract

This contract extends the scalar subset, not the full ISA. Branch preparation,
arbitrary indirect calls, protected nesting and instruction-level traps are out
of scope. Existing dispatch calls remain available and defaults are unchanged.

## Encodings and timing

Eight 64-bit branch registers start at zero. Addresses are syllable offsets.
I21 `bget rD = bK` uses rd for rD, ra for bK (0..7), rb zero. I22
`bset bK = rS` uses rd for bK (0..7), ra for rS, rb zero. Both have latency
one and consume a unified writeback reservation; branch readiness is tracked.
Poisoned bset sources fault; bget clears scalar poison.

B5 `br.call b0 = label` uses a signed low-18-bit displacement from bundle end,
implicitly writes b0 with that end address at latency one, and transfers control.
B6 `br.ret b0` has all operand bits zero and reads b0. Both must be unguarded
standalone quiet bundles. They consume one cycle with a matching ready preparation entry, or three including two bubbles otherwise; prepared-control.md defines the v0.11 preparation rule.
Extensions and reserved operand bits are rejected. Native target entries and
continuations require quiet incoming state even via an ordinary branch: no
pending register writes, async tags, store epoch or commit. ACT entries are
not in-flight effects and retain their existing invalidation rules.

## Verified control flow

Call targets and continuations are derived from final decoded bytes. A
continuation is the bundle immediately after a call and must exist. Each return
is analyzed against every continuation, conservatively, without a verifier call
stack. Native returns without any legal continuation are rejected. Runtime return
addresses outside the exact continuation set fault with Cause::Fetch before
effects. This proves target/timing safety, not nesting integrity or memory safety.
Substitution of another legal continuation is outside the guarantee.

Native ELF metadata contains those exact canonical sets; it cannot grant extra
targets. The loader verifies metadata and bytes anew. Objects use Call18 RELA
type 3; the linker derives metadata after relocation and entry-prefix insertion.
Native-free ELF keeps the old layout. Native ELF has versioned, bounded metadata
and a page-aligned code segment after it. Fingerprint changes require rebuilding
prior scheduled files. VerifiedProgram binds words, profile and derived metadata;
word-based APIs remain verified adapters.

## ABI and hardware

Arguments r8..r15, result r8, downward aligned SP r7 remain unchanged. Frame
offsets 0/8 save caller SP/b0. Boot initializes globals/SP once, calls entry and
halts on return. Native functions use bget/bset to preserve b0; no continuation
dispatcher is emitted. Stack checks and caller-live spills are retained.

The fetched core has a return bitmap of one bit per code syllable, asynchronously
read before return issue. The trusted host loads the complete bitmap, including
zeros, alongside code. Writes are blocked while running/faulted. The manifest
binds code, metadata and profile but is not authentication. Debug/repair exposes
all branch registers; fault service preserves them and retries exact bytes.
The host-fed integer engine remains its existing subset.

## Rollout and allocation gate

compile-native / compile-units --native-calls opt in. Block-local remains the
default allocator. After native software/RTL conformance passed, version 0.10 added
--regalloc spill-all|block-local|global. Global allocation computes edge-aware
SSA liveness, deterministic interference coloring in r32..r59, spills call-live
values and preserves two-phase PHI transfers through frame temporaries. No
callee-saved allocation, coalescing, splitting or rotating allocation is implied.


## Persisted native format

STRATA02 retains the ELF64 single executable segment but places code at the
next 4096-byte boundary after metadata. Bytes 152/160/168 are u64 version 1,
call-target count and continuation count. At 176 are sorted unique u32 syllable
addresses: call targets followed by continuations. Padding is zero; the entire
layout must match canonical re-emission after independent verification. Counts
and offsets are bounded by code capacity. STRATA01 cannot carry native opcodes.
Objects retain ABI 1 with Call18 relocation type 3 and changed ISA fingerprints.

Images include full code-capacity/32 bitmap words in `.targets.hex`; each bit is
a legal return syllable. Manifests include code, metadata and bitmap FNV-1a
compatibility hashes and the exact target profile hash. These are not signatures.
The RTL target-address host port indexes 32-bit bitmap words, with the same
address-port width as code; out-of-range word writes are ignored. Reset/start
clears branch registers but does not clear permission SRAM: the host must reload
all bitmap words. Debug/repair b-register ports are separate from scalar ports.

Programs containing prepared or counted instructions use the STRATA03 format in
prepared-control.md, retaining exactly the same derived native return whitelist.
LC is caller-clobbered, with compiler preservation described in control-flow.md.
