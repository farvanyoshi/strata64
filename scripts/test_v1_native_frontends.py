#!/usr/bin/env python3
"""Exercise the standalone STRATA compiler targets and verified image path."""

import argparse
import os
from pathlib import Path
import re
import tempfile

from acceptance_runner import atomic_json
from build_v1_native_frontends import BUILD as TOOLCHAIN, PATCHES, TRIPLE, digest
from test_v1_binary32 import dot, mixed_abi
from test_v1_control import BUILD, STRATA, call
from test_v1_native import check_stack_arguments
from test_v1_workload_compiler import KERNELS, SOURCES


FRONTEND = ("--v1-frontend", "native")
LAYOUT = "e-p:64:64-i64:64-i32:32-i16:16-i8:8-n32:64-S256"


def provider(name, variable):
    path = Path(os.environ.get(variable, TOOLCHAIN / "bin" / name))
    assert path.is_file(), f"build the native STRATA {name} first"
    return path


def rust_sysroot():
    return Path(os.environ.get("STRATA_V1_NATIVE_RUST_SYSROOT", TOOLCHAIN / "rust-sysroot"))


def tool_identity(path):
    # rustc itself is a launcher. Bind its driver and the LLVM library used by
    # each compiler, including when an alternate provider is selected.
    path = path.resolve(strict=True)
    dependencies = call("ldd", path).stdout
    libraries = {}
    for name, library in re.findall(r"^[ \t]*(lib(?:LLVM|rustc_driver)\S*)\s+=>\s+(.+?)\s+\(",
                                    dependencies, re.MULTILINE):
        libraries[name] = digest(Path(library))
    return {"sha256": digest(path), "libraries": libraries}


def native_inputs(clang_only=False):
    inputs = {"clang": tool_identity(provider("clang", "STRATA_V1_NATIVE_CLANG"))}
    if not clang_only:
        inputs["rustc"] = tool_identity(provider("rustc", "STRATA_V1_NATIVE_RUSTC"))
        libraries = rust_sysroot() / "lib/rustlib" / TRIPLE / "lib"
        inputs["rust_sysroot"] = {
            name: digest(libraries / name) for name in ("libcore.rmeta", "libcompiler_builtins.rmeta")
        }
    return inputs


def check_target(ir):
    assert f'target triple = "{TRIPLE}"' in ir
    assert f'target datalayout = "{LAYOUT}"' in ir


def reject_target_changes(work, output):
    original = output.read_bytes()
    for triple, layout, message in [
        ("powerpc64le-unknown-linux-gnu", LAYOUT, "native V1 input requires the strata64-unknown-none triple"),
        (TRIPLE, LAYOUT.replace("S256", "S128"), "native V1 input requires the exact STRATA data layout"),
    ]:
        wrong = work / "wrong-target.ll"
        wrong.write_text(
            f'target triple = "{triple}"\ntarget datalayout = "{layout}"\n'
            'define i64 @entry() { ret i64 56 }\n'
        )
        result = call(STRATA, "compile-v1", wrong, "entry", output, *FRONTEND, success=False)
        assert message in result.stderr, result.stderr
        assert original == output.read_bytes()
        result = call(STRATA, "compile-units-v1", "entry", output,
                      work / "native-clang.ll", wrong, *FRONTEND, success=False)
        assert message in result.stderr, result.stderr
        assert original == output.read_bytes()


def check_conservative_retry(work, source, clang):
    # Force a frontend-specific failure without depending on which optimized
    # applications happen to exceed the verifier's current analysis budget.
    wrapper = work / "clang-with-bad-o3-ir"
    wrapper.write_text(f"""#!/usr/bin/env python3
from pathlib import Path
import subprocess
import sys
args = sys.argv[1:]
if "-O3" in args:
    Path(args[args.index("-o") + 1]).write_text("invalid native LLVM IR")
else:
    subprocess.run([{str(clang.resolve())!r}, *args], check=True)
""")
    wrapper.chmod(0o755)
    output = work / "native-retry.elf"
    result = call(STRATA, "compile-v1", source, "entry", output, "--native-calls", *FRONTEND,
                  env={**os.environ, "STRATA_V1_NATIVE_CLANG": str(wrapper)})
    assert "V1 native frontend retried at -O1" in result.stderr, result.stderr
    for engine in ("interpret-v1", "simulate-v1"):
        assert "r8=351" in call(STRATA, engine, output).stdout.split()
    return digest(output)


def clang_gate(work, clang):
    c = work / "native-clang.c"
    c.write_text("""
#include <stdint.h>
#ifndef __strata64__
#error incorrect frontend architecture
#endif
#if !__STRATA_V1__ || __STDC_HOSTED__
#error incorrect frontend profile
#endif
_Static_assert(sizeof(void *) == 8, "pointer size");
_Static_assert(sizeof(long) == 8, "LP64");
_Static_assert((char)255 == 255, "unsigned char");
volatile int32_t value = -5;
__attribute__((noinline)) int32_t leaf(int32_t n, uint32_t u, char ch, _Bool flag) {
    return n + (int32_t)u + ch + flag;
}
uint64_t entry(void) {
    return (uint64_t)leaf(value, 100, (char)255, 1);
}
""")
    common = [clang, f"--target={TRIPLE}", "-ffreestanding", "-nostdlibinc"]
    ir = work / "native-clang.ll"
    call(*common, "-S", "-emit-llvm", c, "-o", ir)
    text = ir.read_text()
    check_target(text)
    signature = next(line for line in text.splitlines() if line.startswith("define") and "@leaf(" in line)
    assert "signext i32 @leaf(" in signature, signature
    assert re.findall(r"\b(i\d+) (?:noundef )?(signext|zeroext)", signature) == [
        ("i32", "signext"), ("i32", "zeroext"), ("i8", "zeroext"), ("i1", "zeroext")
    ], signature
    rejected = call(*common, "-c", c, "-o", work / "unsupported.o", success=False)
    assert "unable to interface with target" in rejected.stderr, rejected.stderr
    output = work / "native-clang.elf"
    call(STRATA, "compile-v1", c, "entry", output, "--native-calls", *FRONTEND)
    for engine in ("interpret-v1", "simulate-v1"):
        assert "r8=351" in call(STRATA, engine, output).stdout.split()
    reject_target_changes(work, output)
    return {output.name: digest(output), "native-retry.elf": check_conservative_retry(work, c, clang)}


def rust_gate(work, rustc):
    sysroot = rust_sysroot()
    source = work / "native-rust.rs"
    source.write_text("""
#![no_std]
#[cfg(not(all(target_arch = "strata64", target_os = "none", target_pointer_width = "64")))]
compile_error!("incorrect target configuration");
#[unsafe(no_mangle)]
pub extern "C" fn probe(n: i32, u: u32, ch: core::ffi::c_char, flag: bool) -> i32 {
    n + u as i32 + ch as i32 + flag as i32
}
""")
    cfg = call(rustc, "--target", TRIPLE, "--print", "cfg").stdout.splitlines()
    assert 'target_arch="strata64"' in cfg and 'target_arch="powerpc64"' not in cfg
    ir = work / "native-rust.ll"
    call(rustc, "--target", TRIPLE, "--sysroot", sysroot, "--edition=2024", "--crate-type=lib",
         "--emit=llvm-ir", "-Copt-level=2", source, "-o", ir)
    text = ir.read_text()
    check_target(text)
    signature = next(line for line in text.splitlines() if line.startswith("define") and "@probe(" in line)
    assert "signext i32 @probe(" in signature, signature
    assert re.findall(r"\b(i\d+) (?:noundef )?(signext|zeroext)", signature) == [
        ("i32", "signext"), ("i32", "zeroext"), ("i8", "zeroext"), ("i1", "zeroext")
    ], signature
    dot(work, FRONTEND)
    mixed_abi(work, FRONTEND, "STRATA_V1_NATIVE_RUST_SYSROOT")
    return {name: digest(work / name) for name in ("dot-c.elf", "dot-rs.elf", "mixed.elf")}


def freeze_gate(work):
    source = work / "freeze.ll"
    source.write_text(f'''
target triple = "{TRIPLE}"
target datalayout = "{LAYOUT}"
@data = internal global i64 51, align 8
define i64 @entry() noinline optnone {{
    %loaded = load volatile i64, ptr @data, align 8
    %value = freeze i64 %loaded
    %poison_stable = freeze i64 poison
    %undef_stable = freeze i64 undef
    %poison_diff = sub i64 %poison_stable, %poison_stable
    %undef_diff = xor i64 %undef_stable, %undef_stable
    %same = add i64 %poison_diff, %undef_diff
    %result = add i64 %value, %same
    ret i64 %result
}}
''')
    image = work / "freeze.elf"
    call(STRATA, "compile-v1", source, "entry", image, "--native-calls", *FRONTEND)
    for engine in ("interpret-v1", "simulate-v1"):
        assert "r8=51" in call(STRATA, engine, image).stdout.split()
    return digest(image)


def workload_gate(work):
    directory = work / "reference-workloads"
    directory.mkdir()
    images = {}
    fallbacks = {}
    for language in ("c", "rs"):
        source = SOURCES / f"workloads.{language}"
        mode = "baseline" if language == "c" else "counted"
        for kernel in KERNELS:
            image = directory / f"{kernel}-{language}.elf"
            result = call(STRATA, "compile-v1", source, kernel, image, *FRONTEND,
                          "--regalloc", "global", "--control-flow", mode)
            images[image.name] = digest(image)
            if result.stderr:
                fallbacks[image.name] = result.stderr.strip()
    output = call("cargo", "test", "--offline", "--test", "v1_workloads", "--",
                  "--ignored", "--nocapture", "compiled_reference_workloads",
                  env={**os.environ, "STRATA_V1_WORKLOAD_DIR": str(directory)})
    cases = [line for line in output.stdout.splitlines() if line.startswith("COMPILED_WORKLOAD ")]
    assert len(cases) == 54 and len(set(cases)) == len(cases)
    return {"images": images, "scenarios": len(cases), "control_diagnostics": fallbacks}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--clang-only", action="store_true")
    args = parser.parse_args()
    inputs = native_inputs(args.clang_only)
    clang = provider("clang", "STRATA_V1_NATIVE_CLANG")
    workloads = None
    stack_arguments = None
    with tempfile.TemporaryDirectory(dir=BUILD) as scratch:
        work = Path(scratch)
        images = clang_gate(work, clang)
        images["freeze.elf"] = freeze_gate(work)
        versions = {"clang": call(clang, "--version").stdout.splitlines()[0]}
        if not args.clang_only:
            rustc = provider("rustc", "STRATA_V1_NATIVE_RUSTC")
            versions["rustc"] = call(rustc, "--version").stdout.strip()
            images.update(rust_gate(work, rustc))
            stack_arguments = check_stack_arguments(work, FRONTEND)
            workloads = workload_gate(work)
    assert inputs == native_inputs(args.clang_only), "native toolchain changed during the tests"
    result = {
        "triple": TRIPLE,
        "data_layout": LAYOUT,
        "tools": inputs,
        "versions": versions,
        "images": images,
        "reference_workloads": workloads,
        "stack_arguments": stack_arguments,
        "dot_scenarios": 0 if args.clang_only else 24,
        "mixed_abi": not args.clang_only,
        "completed_both_frontends": not args.clang_only,
        "patches": {path.name: digest(path) for path in sorted(PATCHES.glob("*.patch"))},
    }
    report = "v1-native-clang-target-report.json" if args.clang_only else "v1-native-frontend-target-report.json"
    atomic_json(BUILD / report, result)
    print("PASS: native STRATA Clang and scalar freeze" if args.clang_only else
          "PASS: native Clang and rustc, mixed ABI, 24 dot cases and 54 reference workload cases")


if __name__ == "__main__":
    main()
