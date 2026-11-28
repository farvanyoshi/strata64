# Standalone STRATA-64 frontends

The source overlays add `strata64-unknown-none` as an LLVM architecture
and as a Clang and Rust frontend target. The frontends emit LLVM IR with
64-bit little-endian pointers and a 32-byte stack alignment. The shared
STRATA compiler lowers that IR to an independently verified STRATA04 image.

Clang uses an LP64 data model with unsigned plain `char` and matching
`core::ffi::c_char` in Rust. Both frontends preserve the signed or unsigned
extension of scalar integer parameters and results narrower than 64 bits.
The checked V1 backend handles native calls, local pointers, frame layout,
and scalar binary32 and supported vector operations. Native mode checks the
exact target and data layout before linkage or lowering. The C and Rust
compiler executables support LLVM IR output for this target. Machine-code
assembly and linking use the STRATA driver. The Rust sysroot contains
target-specific core and compiler-builtins metadata and MIR for source
compilation. Out-of-line Rust runtime calls require STRATA implementations.
Native interop covers fixed scalar parameters and results, local pointers, and
void results. The V1 calling convention assigns arguments after the first
eight to incoming stack words.

If native source lowering or verification fails, the driver retries once at
`-O1` with reduced loop unrolling.
It publishes an executable only after final-byte verification. Scalar LLVM
`freeze` preserves the emitted operand bits and chooses a stable zero for
literal `undef` or `poison`.

## Build

Use LLVM 22.1.8 and Rust 1.98.1 sources with the checked-in overlays.
The builder checks the release archive digests and builds locally on x86-64
Linux. It requires Clang, CMake, Ninja, LLD, GNU patch, and a compatible host
Rust compiler and Cargo. The Rust build uses the vendored source crates
and the patched LLVM build.

Download the archives from the upstream releases into
`build/native-frontends/upstream/` or pass the two archive paths
explicitly to the builder. [LLVM project release](https://github.com/llvm/llvm-project/releases/tag/llvmorg-22.1.8) · [Rust source archive](https://static.rust-lang.org/dist/rustc-1.98.1-src.tar.xz)

```sh
make build backend
make v1-native-frontends
python3 scripts/test_v1_native_frontends.py
```

For the C gate alone, pass `--clang-only` to both the builder
and the native frontend test. Run `python3 scripts/check.py --native-frontends`
to include both native frontends in the full acceptance suite. The gate checks
the target configuration, narrow integer ABI, 24 binary32 dot scenarios, mixed
C/Rust calls and output preservation on rejected inputs. It runs all 14
reference workload images across 54 scenarios in the two reference engines. The
[target report](../reports/v1-native-frontend-target-report.json) records the
compiler, runtime library and image digests.

Source trees and build products live under
`build/native-frontends/`. The builder can resume with the same source
archives and overlays.

## Compile

```sh
build/native-frontends/bin/clang --target=strata64-unknown-none \
  -ffreestanding -S -emit-llvm kernel.c -o kernel.ll
target/debug/strata compile-v1 kernel.c entry kernel.elf \
  --v1-frontend native --native-calls
target/debug/strata compile-units-v1 entry mixed.elf kernel.c helper.rs \
  --v1-frontend native
```

The Rust compiler also accepts `--target strata64-unknown-none` directly.
Pass `--sysroot build/native-frontends/rust-sysroot` and `--emit=llvm-ir`
when invoking it outside the STRATA driver. Set `STRATA_V1_NATIVE_CLANG`,
`STRATA_V1_NATIVE_RUSTC`, or `STRATA_V1_NATIVE_RUST_SYSROOT` to use other
paths to the patched compilers and matching sysroot.
