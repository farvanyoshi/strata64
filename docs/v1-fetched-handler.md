# Fetched V1 supervisor dispatch

The [handler profile](../profiles/rtl-v1-handler-fetch.json) builds on the
synchronous trap-record profile. The trusted loader projects one verified
image at reset PC zero and can load one declared supervisor region.
The region begins at its approved handler entry. The projection supplies
the bounds of both regions and the verified trap-stack range. Fetch,
native returns, and handler entry use the corresponding bounds. An
ordinary stopped-state load clears prior instruction permissions and
control buffers.

`mov.rs TVEC` selects zero or the declared entry at a quiet boundary.
With TVEC zero, the original host service path remains available. With
a handler selected, the core drains earlier fixed effects, captures the
physical user register bank and its original fault, then fetches from
the supervisor region. The first handler issue is one cycle after
drain. Its new bank has r4 and r7 set to the trap stack bounds, p0 set,
and the remaining registers cleared. Supervisor code can read the saved
PC, cause, address, detection cycle and ready cycle through special registers.

The user keeps its ACT records, buffered stores, loop contents and prepared
targets. Handler loads use committed memory, and handler control cannot
consume or invalidate a user's preparation. Prepared targets continue to
age with modeled time. A second fault records DoubleFault and freezes the
context without redispatch. The saved user bank and original fault remain
available for inspection. This terminal-handler profile implements neither
instruction-level repair nor `eret`.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_handler_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-handler
python3 scripts/check.py --native-frontends
```

The fixtures compare both register banks, ordered issues and writebacks,
saved records and full local memory against both reference engines.
They cover an open store epoch, rotated physical destinations, handler
native calls, a suspended prepared target, a double fault, and the
disabled-vector fallback. The synthesis report records the user shadow
register payload and fixed trap fetch boundary. The storage count reflects whether synthesis retains a word for the
immutable scalar r0.
