# Prepared control and counted-loop contract

This extends the experimental scalar contract. It does not implement rotation,
EC/stage predicates, arbitrary indirect calls or protected call nesting. Compiler
defaults change only after all gates pass; baseline preserves v0.10 lowering.

## Instructions

B7 bprep bK=label writes bK at latency one and prepares its first bundle at
issue+4 core cycles. rd selects b0..b7; signed low12 displacement is relative to
bundle end. One L adds 28 high bits for signed40. Symbolic operands always reserve
that L, including local symbols. Prep40 RELA type4 patches both syllables.
B9 br.reg bK uses rd, reserves ra/rb, permits predicates, and costs 1 when its
own entry is ready or 3 otherwise. A taken branch requires a matching current
token; false guards consume 1 without a target check. bprep is unguarded.

Native call/ret retain operands, quiet points and the exact return whitelist.
They cost 1 if any ready entry matches the destination (lowest index wins), else
3. Ordinary direct br stays 3. Every accepted preparation resets age; bset, call
write to b0 and host b-register repair invalidate that slot. Decisions use the
pre-issue snapshot. Nops, bubbles, waits and drain advance age; host time does not.

I23 lc.get rD=LC reserves ra/rb. B8 lc.set LC=rA reserves rd/rb. Both latency1;
lc.get clears poison and poisoned lc.set faults. B10 br.cloop uses signed18,
reads LC and, if nonzero, decrements and branches in one cycle. Otherwise it
falls through in one cycle. lc.set/cloop are unguarded; cloop targets are
backward or self bundle starts. LC starts at zero. Counter writes use a unified
writeback reservation. Bundled faults cancel counter/preparation effects. Simultaneous operation faults select the first in the existing M/I/F/X/B syllable order; a failed register transfer cannot replace an earlier data fault.
For N iterations the compiler guards zero and loads N-1; the bottom branch
counts remaining back-edges. Full PDF loop.set remains deferred.

## Fetch state

Eight target entries hold 12 words plus PC, length, token, age and validity.
Second synchronous instruction-bank reads accept one prep per cycle, independent
of normal fetch. Completion before age4 stays hidden. Responses cannot resurrect
overwritten/invalidated slots. A handoff latch preserves selected data across
same-edge invalidation/eviction. No hidden arbitration stalls are permitted.

A 128-word direct-mapped loop buffer has full-PC tags/valid bits and 16 banks.
Accepted issues fill it after counted operation begins. A taken cloop selects
the active interval [target,bundle end). Buffer hits within that interval avoid
primary SRAM reads; misses use the ordinary synchronous path without extra
cycles. Tagged contents survive nesting/calls, with deterministic conflicts and
refill. Large bodies remain correct. Selected next data is latched before fills
can evict it. Restart/image replacement invalidates buffers; fault/resume retains
defined state. Counters count primary/preparation requests and loop-buffer hits,
not physical power. Primary requests include startup and verified host retries; only accepted next-bundle misses increment during ordinary execution. Preparation and loop-hit counts increment only on accepted issues. Cache state is available through read-only debug snapshots.

## Verification, ABI and rollout

Derive preparation/indirect targets and loop intervals from final bytes. Track
prep provenance on every incoming path and reject unproved register branches;
indirect entries are quiet. Analyze timing at the fastest transfer cost. STRATA03
carries exact canonical extended metadata; annotations grant no extra targets.
Native-free/native-only files retain STRATA01/02 with new fingerprints.

LC is caller-clobbered. Compiler frame slots save active counts around real
calls and accelerated child loops; recursion uses distinct checked frames. No
hardware loop stack is added. LC repair is trusted and allowed only at a saved
fault; repair cannot fabricate ready target state.

Compiler modes baseline/prepared/counted/all remain selectable. Normalize loops
before allocation, prove canonical unsigned unit-stride nonwrapping trip counts,
guard zero, and stage exit PHIs before back-edge PHI updates. Unknown/unsupported
loops retain ordinary lowering with remarks. Preparation placement stays inside
basic blocks, coissues in free B slots, uses b1/b2/b3 for calls/continuations/
ordinary branches, and inserts no aging-only nops. Final byte verification is
mandatory; unsafe/oversized optimizations fall back with a recorded reason.
Enable all by default only after conformance, measurements and synthesis pass.
