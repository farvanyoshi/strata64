#!/usr/bin/env python3
"""Compile ordinary C and Rust dot products through fixed-width LLVM vectors."""
from pathlib import Path
import os
import subprocess
import tempfile

from test_v1_control import BUILD, ROOT, STRATA, call

SOURCES = ROOT / "examples/v1-f32-dot"


def main():
    with tempfile.TemporaryDirectory(dir=BUILD) as scratch:
        work = Path(scratch)
        # These are IR producers. Neither host assembler nor host executable
        # participates in the STRATA image, and the backend validates layout.
        for suffix, command in [
            ("c", ["clang", "--target=x86_64-unknown-linux-gnu", "-mavx", "-O3",
                   "-ffreestanding", "-ffp-contract=off", "-S", "-emit-llvm"]),
            ("rs", ["rustc", "--crate-type", "lib", "--edition=2024", "-C", "opt-level=3",
                    "-C", "panic=abort", "-C", "target-feature=+avx", "--emit=llvm-ir"]),
        ]:
            ir = work / f"dot-{suffix}.ll"
            call(*command, SOURCES / f"dot.{suffix}", "-o", ir)
            assert "fmul <8 x float>" in ir.read_text()
            call(STRATA, "compile-v1", ir, "entry", work / f"dot-{suffix}.elf",
                 "--regalloc", "global", "--v1-backend", "machine", "--native-calls")
        subprocess.run(
            ["cargo", "test", "--offline", "--test", "v1_compiler", "--",
             "--ignored", "compiled_ordinary_binary32_dot_preserves_order_and_tails"],
            cwd=ROOT, env={**os.environ, "STRATA_V1_DOT_FIXTURES": str(work)}, check=True,
        )
    print("V1 binary32 dot: 24 compiled scenarios in both reference engines")


if __name__ == "__main__":
    main()
