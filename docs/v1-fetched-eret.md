# Checked supervisor return on fetched V1 RTL

The [checked-return profile](../profiles/rtl-v1-eret-fetch.json) supports
instruction retry after a local data fault and quiet alternate restart after
a synchronous trap. It uses one Mode F context and one declared supervisor
region. The profile admits ordinary local memory, scalar and selected vector
arithmetic, direct control, native calls, and physical saved-bank repair.

The trusted Icarus driver streams the verified code and complete native-return
and restart maps into a fresh instance. It assigns a nonzero execution epoch
and confirms that the instance started with that epoch. On dispatch it records
the original suspension. At `eret` the core verifies the encoding, privilege,
drained state, and the proposed user bundle address. It then holds the current
boundary for the host's decision.

The driver reads both physical register banks, repair controls, original fault
identity and current local SRAM words for tracked store destinations. The
builtin resume matcher checks those facts against one complete verified
alternative. The RTL consumes the grant for the matching epoch and core cycle
and restores the user bank on the accepted `eret` edge. The resumed bundle can
issue one core cycle later. A stale or denied grant preserves the paused
boundary and fetch count. Time spent reading or checking the capture leaves
the modeled cycle unchanged.

This profile depends on a trusted host and hardware transport. It bounds the
local capture to 4,096 distinct aligned eight-byte store destinations. Live
ACT, speculative stores, preparation tokens, comparison provenance, external
requests and interrupted waits require additional capture support. The
existing repair profile serves programs that exercise those supported
operations and end inside the handler. A disabled trap vector in the
checked-return profile stops at the saved fault.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_handler_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-eret
python3 scripts/check.py --native-frontends
```

The retry fixture drains an older scalar and vector result, repairs the
faulting address and preserves the handler's trap-stack publication. The
alternate fixture edits EPC and TSTATUS and disables TVEC before returning
through the original handler's contract. Both compare issue/writeback cycles,
physical registers, complete local memory and the original fault record with
the two reference engines. Separate checks cover mismatched capture, stale
epochs and cycles, and rejection of a profile requiring missing provenance.
The coarse synthesis report measures the 128-bit epoch and the restart-map
memory. Device timing and FPGA measurements follow hardware mapping.
