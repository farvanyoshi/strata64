#!/usr/bin/env python3
"""Check direct V1 C/Rust compilation, mixed ABI, and ordered binary32 results."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

from test_v1_control import BUILD, ROOT, STRATA, call

SOURCES = ROOT / "examples/v1-f32-dot"
FRONTEND = ("--v1-frontend", "freestanding")


def mixed_abi(work, frontend=FRONTEND, sysroot_variable="STRATA_V1_RUST_SYSROOT"):
    entry = work / "entry.c"
    rust = work / "cross_abi.rs"
    entry.write_text("""
#include <stdint.h>
#if !__STRATA_V1__ || __STDC_HOSTED__
#error incorrect frontend profile
#endif
typedef struct { _Alignas(32) uint64_t values[2]; } packet;
_Static_assert(sizeof(packet) == 32 && _Alignof(packet) == 32, "packet ABI");
extern uint32_t rust_bridge(const packet *, int32_t, uint32_t, char);
__attribute__((noinline)) int32_t c_signed(int32_t x) { return x + 1; }
uint64_t entry(void) {
    packet data = {{3, 7}};
    return rust_bridge(&data, -3, UINT32_C(0x80000000), (char) 0xff);
}
""")
    rust.write_text("""
#![no_std]
#[cfg(any(not(strata_v1), not(target_os = "none")))]
compile_error!("incorrect frontend profile");
#[repr(C, align(32))]
pub struct Packet([u64; 2]);
const _: () = assert!(core::mem::size_of::<Packet>() == 32);
unsafe extern "C" { fn c_signed(x: i32) -> i32; }
#[unsafe(no_mangle)]
pub extern "C" fn rust_bridge(data: &Packet, signed: i32, unsigned: u32, ch: core::ffi::c_char) -> u32 {
    let term = (unsafe { c_signed(signed) }) as i64;
    ((unsigned as i64) + term + data.0[0] as i64 + data.0[1] as i64 + ch as i64) as u32
}
""")
    output = work / "mixed.elf"
    call(STRATA, "compile-units-v1", "entry", output, entry, rust, *frontend)
    expected = 0x8000_0000 - 2 + 3 + 7 + 255
    for engine in ("interpret-v1", "simulate-v1"):
        assert f"r8={expected}" in call(STRATA, engine, output).stdout.split()

    # The unsigned result is observable in the physical result register.
    original = output.read_bytes()
    incompatible = work / "incompatible.c"
    incompatible.write_text(entry.read_text().replace("extern uint32_t", "extern int32_t"))
    missing_sysroot = ("missing native STRATA Rust core" if frontend[-1] == "native"
                       else "missing or mismatched V1 Rust sysroot")
    for sources, env, message in [
        ((incompatible, rust), None, "incompatible V1 result extension"),
        ((entry, rust), {**os.environ, sysroot_variable: str(work / "missing")},
         missing_sysroot),
    ]:
        error = call(STRATA, "compile-units-v1", "entry", output, *sources, *frontend,
                     env=env, success=False)
        assert message in error.stderr, error.stderr
        assert output.read_bytes() == original
    error = call(STRATA, "compile-v1", entry, "entry", output,
                 "--v1-frontend", "unknown", success=False)
    assert "expected V1 frontend compatibility, freestanding, or native" in error.stderr
    assert output.read_bytes() == original


def dot(work, frontend):
    for suffix in ("c", "rs"):
        call(STRATA, "compile-v1", SOURCES / f"dot.{suffix}", "entry", work / f"dot-{suffix}.elf",
             "--regalloc", "global", "--native-calls", *frontend)
    subprocess.run(
        ["cargo", "test", "--offline", "--test", "v1_compiler", "--",
         "--ignored", "compiled_ordinary_binary32_dot_preserves_order_and_tails"],
        cwd=ROOT, env={**os.environ, "STRATA_V1_DOT_FIXTURES": str(work)}, check=True,
    )


def main():
    subprocess.run(["python3", "scripts/build_v1_rust_sysroot.py"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory(dir=BUILD) as scratch:
        work = Path(scratch)
        dot(work, FRONTEND)
        mixed_abi(work)
        report = {
            "dot_scenarios": 24,
            "mixed_abi_cases": 1,
            "rejections": 3,
            "engines": ["functional", "cycle"],
            "sysroot_libraries": sorted(
                p.name for p in (BUILD / "v1-rust-sysroot/lib/rustlib/strata64-v1/lib").glob("*.rlib")
            ),
            "target_sha256": hashlib.sha256(
                (ROOT / "runtime/targets/strata64-v1.json").read_bytes()
            ).hexdigest(),
            "image_sha256": {
                filename: hashlib.sha256((work / filename).read_bytes()).hexdigest()
                for filename in ("dot-c.elf", "dot-rs.elf", "mixed.elf")
            },
        }
        (BUILD / "v1-freestanding-frontend-report.json").write_text(json.dumps(report, indent=2) + "\n")
    print("V1 freestanding frontends: 24 binary32 scenarios, mixed C/Rust ABI, and three rejections")


if __name__ == "__main__":
    main()
