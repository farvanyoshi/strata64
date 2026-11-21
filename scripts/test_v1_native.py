#!/usr/bin/env python3
"""Exercise verified V1 native calls through C, Rust and the final linker."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
from v1_mc_parity import check_emission

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "build"
STRATA = ROOT / "target/debug/strata"

ENTRY = """
extern unsigned long middle(volatile long *, int, unsigned, unsigned long,
                            unsigned long, unsigned long, unsigned long, unsigned long);
extern unsigned int extra(void);
volatile unsigned long seed = 4;

unsigned long entry(void) {
    unsigned long live = seed;
    volatile long value = 6;
    unsigned long result = middle(&value, -3, 0xfedcba98u, 4, 5, 6, 7, 8);
    return result + (unsigned long)value + live + extra();
}
"""
MIDDLE = """
extern unsigned long leaf(volatile long *, short);
volatile unsigned int large_word = 0xf1234567u;

unsigned long middle(volatile long *p, int delta, unsigned large, unsigned long a,
                     unsigned long b, unsigned long c, unsigned long d, unsigned long e) {
    unsigned long n = leaf(p, (short)delta);
    return (unsigned long)delta + large + a + b + c + d + e + n;
}

unsigned int extra(void) { return large_word; }
"""
LEAF = """
#![no_std]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn leaf(p: *mut i64, delta: i16) -> u64 {
    let new = unsafe { core::ptr::read_volatile(p) }.wrapping_add(delta as i64);
    unsafe { core::ptr::write_volatile(p, new) };
    0xf800 | (new as u16 as u64)
}
"""
RECURSIVE = """
volatile unsigned long depth = 5;
volatile unsigned long log_value = 0;
__attribute__((noinline))
static unsigned long rec(unsigned long n) {
    if (!n) return 7;
    unsigned long a = rec(n - 1);
    log_value = log_value * 11 + n;
    return a * 3 + n;
}
unsigned long entry(void) {
    unsigned long answer = rec(depth);
    return answer ^ log_value;
}
"""
EXHAUST = """
volatile unsigned long index = 123;
__attribute__((noinline)) static unsigned long deep(unsigned long n) {
    volatile unsigned char buf[65536];
    unsigned long i = index & 65535;
    buf[i] = n;
    if (!n) return buf[i];
    unsigned long child = deep(n - 1);
    return child + buf[i];
}
unsigned long entry(void) { return deep(5); }
"""


def call(*args, success=True, env=None):
    result = subprocess.run(args, cwd=ROOT, env=env, capture_output=True, text=True)
    assert (result.returncode == 0) == success, (args, result.stdout, result.stderr)
    return result.stdout if success else result.stderr


def expected_recursion():
    answer, log = 7, 0
    for n in range(1, 6):
        log = log * 11 + n
        answer = answer * 3 + n
    return answer ^ log


def check_image(image, expected, calls):
    assert json.loads(call(STRATA, "verify-v1", image))["verified"]
    assert f"{calls} returns." in call(STRATA, "inspect-v1", image)
    reference = call(STRATA, "interpret-v1", image)
    assert reference == call(STRATA, "simulate-v1", image)
    assert int(re.search(r"r8=(\d+)", reference)[1]) == expected
    return {
        "result": expected,
        "cycles": int(re.search(r"(\d+) core cycles", reference)[1]),
        "image_bytes": image.stat().st_size,
        "image_sha256": hashlib.sha256(image.read_bytes()).hexdigest(),
    }


def main():
    with tempfile.TemporaryDirectory(dir=BUILD) as temporary:
        directory = Path(temporary)
        for name, source in [("entry.c", ENTRY), ("middle.c", MIDDLE), ("leaf.rs", LEAF),
                             ("recursive.c", RECURSIVE), ("exhaust.c", EXHAUST)]:
            (directory / name).write_text(source)
        mixed = [directory / name for name in ("entry.c", "middle.c", "leaf.rs")]
        expected = -3 + 0xfedcba98 + sum(range(4, 9)) + 0xf803 + 3 + 4 + 0xf1234567
        cases = []
        for allocator in ("spill-all", "block-local", "global"):
            image = directory / f"mixed-{allocator}.elf"
            args = (STRATA, "compile-units-v1", "entry", image, *mixed, "--regalloc", allocator)
            call(*args)
            check_emission(args, ROOT)
            cases.append({"case": "mixed", "allocator": allocator,
                          **check_image(image, expected, 4)})
        image = directory / "recursive.elf"
        args = (STRATA, "compile-v1", directory / "recursive.c", "entry", image, "--native-calls")
        call(*args)
        check_emission(args, ROOT)
        cases.append({"case": "recursive", "allocator": "block-local",
                      **check_image(image, expected_recursion(), 3)})
        fault = directory / "exhaust.elf"
        args = (STRATA, "compile-v1", directory / "exhaust.c", "entry", fault, "--native-calls")
        call(*args)
        check_emission(args, ROOT)
        assert json.loads(call(STRATA, "verify-v1", fault))["verified"]
        for engine in ("interpret-v1", "simulate-v1"):
            assert "Data" in call(STRATA, engine, fault, success=False)

        observed = call(
            "cargo", "test", "--offline", "--test", "v1_compiler", "--", "--ignored",
            "compiled_v1_native_frames",
            env={**os.environ, "STRATA_V1_NATIVE_FIXTURES": str(directory)},
        )
        assert "compiled_v1_native_frames ... ok" in observed

        output = directory / "mixed-block-local.elf"
        original = output.read_bytes()
        bad = directory / "mismatch.ll"
        bad.write_text("define zeroext i32 @middle(ptr %p, i32 zeroext %d, i32 zeroext %n, "
                       "i64 %a, i64 %b, i64 %c, i64 %e, i64 %f) { ret i32 0 }\n")
        assert "incompatible external declaration" in call(
            STRATA, "compile-units-v1", "entry", output, mixed[0], bad, success=False)
        bad.write_text("define i64 @middle(ptr %p, i32 zeroext %d, i32 zeroext %n, "
                       "i64 %a, i64 %b, i64 %c, i64 %e, i64 %f) { ret i64 0 }\n")
        assert "incompatible V1 argument extension" in call(
            STRATA, "compile-units-v1", "entry", output, mixed[0], bad, success=False)
        assert "unresolved external call" in call(
            STRATA, "compile-units-v1", "entry", output, mixed[0], success=False)
        assert output.read_bytes() == original
        assert not list(directory.glob(".strata-tmp-*"))

    report = {
        "cases": cases,
        "abi_trace_and_memory_checked": True,
        "stack_exhaustion": {"cause": "Data", "engines": 2},
        "rejections": 3,
        "mc_identical_images": len(cases) + 1,
        "machine_identical_images": len(cases) + 1,
    }
    (BUILD / "v1-native-compiler-report.json").write_text(json.dumps(report, indent=2) + "\n")
    print("PASS: V1 native C/Rust units, nested and recursive frames, stack exhaustion, and signature rejection")


if __name__ == "__main__":
    main()
