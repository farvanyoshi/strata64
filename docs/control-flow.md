# Prepared control and counted-loop compilation (v0.12)

The typed LLVM backend supports four control-flow strategies. `all` is the
default after the software/RTL and full regression gates. Call ABI and register
allocation defaults remain unchanged: native calls require `compile-native` or
`--native-calls`; block-local allocation remains the default.

| Mode | Lowering |
|---|---|
| `baseline` | v0.10 direct transfers and software loop tests |
| `prepared` | Co-issued target preparation and eligible register branches |
| `counted` | Proven counted loops and compiler-managed LC preservation |
| `all` | Both optimizations |

```sh
make build backend
target/debug/strata compile-native examples/memory_kernel.c kernel build/control.elf \
  --profile rtl-scalar-core-test --control-flow all --regalloc global
target/debug/strata run build/control.elf --arg 128 --arg 10 \
  --dump-control build/control.state --trace build/control.csv
python3 scripts/test_control_flow.py
```

The same option is accepted by `compile-llvm`, `compile-calls`, `compile-native`,
`compile-units`, and standalone `strata-llc`. The legacy Rust text compiler's
`compile` and `schedule` paths are unchanged.

## Recognition and preservation

LoopSimplify, rotation and LCSSA run before allocation. LoopInfo and ScalarEvolution
must prove a nonwrapping, unsigned unit-stride induction, an exact loop-invariant
back-edge count, and a single exiting latch. Unsupported loops retain ordinary
lowering and emit an assembly diagnostic, including irreducible components,
unknown trip counts and unsupported exits. Trip materialization must be safe at
the preheader. Entry guards preserve zero-trip behavior; LC receives the number
of remaining back-edges only on the entered path.

Trip-count uses participate in allocation even when they exist only for emitted
control operations. A value computed outside its setup block cannot receive an
unpreserved block-local home. Source induction updates and observable effects
remain in order. The v0.11 staged option captures exit inputs before header inputs and retains
full staging. The v0.12 default separates final exits from back-edges, so exit
values are copied once before any final header changes; nonfinal iterations
apply parallel header transfers and execute `br.cloop`. Loops without exit PHIs
retain staged lowering. Each selected edge retains capture-before-apply semantics.
See loop-exits.md for `--loop-exits staged|split`.

LC is caller-clobbered. A loop with a real call or an accelerated child receives
a private eight-byte preservation slot in the checked frame. Parent LC is saved
before child entry and restored on its exit; calls save/restore the innermost
active accelerated loop. Recursive invocations use distinct checked frames.
Intrinsics implemented through disjoint scalar scratch registers do not clobber
LC. No architectural loop-depth stack is introduced.

## Preparation and independent verification

A private sequence of label and bundle records holds actual emitted operations
after allocation. Placement remains within straight-line regions, never moves an
existing effect, and uses their minimum core-cycle distances, including explicit
latency waits. Preparations occupy available B slots; no maturation nops are
inserted. `b1` holds call destinations, `b2` caller continuations and `b3` ordinary
branch destinations. Call-destination placement takes priority. Ordinary branches
change only with a dominating preparation at least four core cycles earlier.
Native returns use any matching ready entry and retain the legal-return whitelist.

Both standalone emission and the Rust driver independently assemble and decode
final bytes for verification. A lowering, capacity or scheduling failure triggers
fresh baseline emission from the original IR, with a recorded diagnostic. A failing
baseline remains an error. Standalone verification finds the local `strata` binary
or one on PATH; `--verify-tool` and `--verify-profile` select them explicitly.
The driver also supports `STRATA_VERIFY_TOOL`. LLVM development headers are still
required only to build the backend; build the Rust verifier before using it.

The reduced-profile capacity fixture exceeds instruction capacity after
optimization and successfully re-emits its baseline. A deliberately unsafe
schedule tests the independent driver fallback. These checks do not make
annotations authoritative or weaken the verifier.

## Debugging and fetch measurements

`--dump-control` reports branch registers, preparation tokens/ages/first-bundle
payloads, LC, all 128 tagged loop words, the selected interval and fetch counters.
Early preparation data remains hidden in this normalized snapshot. CSV writes use
`rN`, `bK`, or `LC` (internal trace IDs 0..63, 64..71 and 72 respectively).

`FETCHES primary preparation loop_hits` counts bundle requests, rather than
individual bank reads. Primary requests include startup and verified fault retries.
Accepted preparation issues increment the preparation counter. A loop hit records
a selected complete bundle that suppresses primary SRAM reads, with preparation
handoff taking priority. Each primary/preparation request reads the sixteen banks
through its own synchronous port. Counters do not measure physical power.

The loop buffer has 4096 payload bits, 4096 full-PC tag bits and 128 validity bits.
The eight preparation payloads use 3072 bits, separately from their tags, ages,
lengths and validity. LC uses 64 bits; branch registers use 512 bits and the default
return bitmap 32768 bits. The implementation remains a single-context scalar
subset. Frequency, fit, power and physical-board execution are unmeasured.

Full measurements, including regressions, are in `reports/control-flow-test-report.json`.
Counts include predicated-off operations and nops but exclude extension syllables.
Reference slot utilization divides issued operations by core cycles times eight;
implemented scalar slot utilization uses five (2 M + 2 I + 1 B). Neither is a
useful-work throughput or security measure. Frames are sums of static function
frames, rather than recursive peak stack use; spills count SSA frame homes.

Warm-restart tests inspect cleared branch/LC/preparation state and every loop
valid bit before re-execution, then compare the second execution against fresh
reference traces and request counters. Stopped host clocks do not age preparation.
