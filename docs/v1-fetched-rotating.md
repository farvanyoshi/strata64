# Fetched V1 rotation and loop control

The [rotating profile](../profiles/rtl-v1-rotating-fetch.json) extends the base
integer and local-memory profile with `loop.set`, `br.ctop`, and the
single-context user-accessible special registers. It retains reference issue,
fetch and writeback timing.

All five issue classes select operands and physical destinations through the
pre-issue RRB. Scalar indices 32–63, vector indices 16–31 and predicate
indices 8–15 rotate modulo their respective bank sizes. Each pipeline
carries the physical destination chosen at issue, including ordinary loads,
gathers, post-increment bases, multiplies, X-class operations and all F-slot
writeback latencies. Comparison pairs map each predicate independently, so
the pair can span the end and start of the physical stage bank.

Quiet `loop.set` initializes LC and EC, resets the six-bit RRB, and activates
physical p8 while clearing p9–p15. A taken `br.ctop` rotates once and injects
the next stage predicate at the physical position of old logical p15. While
LC is nonzero it injects a true predicate and decrements LC. Once LC reaches
zero it injects false during the EC drain. Fallthrough retains the last
mapping. The existing tagged loop fetch path serves rotating backedges at
one cycle across both misses and hits. Native calls and returns require RRB
zero. A fault in a bundled operation cancels that branch's counter, rotation
and predicate changes while older writes drain to their original destinations.

The trusted loader allows reads of special register IDs 0–15, 23 and 30.
It allows writes to LC, EC, RRB and aliases b0–b7 at standalone quiet
boundaries. An LC alias write enables loop-buffer filling, and a branch
alias write invalidates that register's preparation. CYCLE, ISSUE and
PROFILE_ID are the architectural counters and the generated reference
profile identity. Supervisor dispatch, dynamic privilege transitions and
the suspended-state repair window are future profile extensions.

## Reproducing the evidence

```sh
cargo test --locked --test v1_fetched_rotation_rtl -- --nocapture
python3 scripts/synthesize_core.py --v1-rotating
python3 scripts/check.py --native-frontends
```

The fixtures cover the EC epilogue, all 64 RRB values, wrapped comparison pairs,
both counter aliases, cycle and issue counts, simultaneous five-class execution
and in-flight writes across rotation. The fault fixture checks the suspended
physical mapping and the completion of an older multiply. The comparison
includes exact writebacks, full local memory, the loop buffer and fetch counts
from both reference engines. Coarse synthesis checks the counter widths and
inherited independent memory ports. It records no board timing or fit.
