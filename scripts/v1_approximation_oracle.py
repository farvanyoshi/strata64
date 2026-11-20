#!/usr/bin/env python3
"""Generate and verify one contiguous binary32 approximation shard with MPFR."""
import argparse
import ctypes as C
import hashlib
import json
import os
from pathlib import Path
import re
import struct
import subprocess
import tempfile


# MPFR's public mpfr_t structure on 64-bit Linux with native GMP limbs.
class Number(C.Structure):
    _fields_ = [
        ("precision", C.c_long),
        ("sign", C.c_int),
        ("exponent", C.c_long),
        ("limbs", C.POINTER(C.c_ulong)),
    ]


class Oracle:
    def __init__(self, path):
        library = C.CDLL(str(path))
        pointer = C.POINTER(Number)

        def bind(name, result, *arguments):
            function = getattr(library, "mpfr_" + name)
            function.restype = result
            function.argtypes = arguments
            return function

        self.version = bind("get_version", C.c_char_p)().decode()
        self.clear = bind("clear", None, pointer)
        self.set_float = bind("set_flt", C.c_int, pointer, C.c_float, C.c_int)
        self.get_float = bind("get_flt", C.c_float, pointer, C.c_int)
        self.get_double = bind("get_d", C.c_double, pointer, C.c_int)
        self.log2_constant = bind("const_log2", C.c_int, pointer, C.c_int)
        self.precision = bind("set_prec", None, pointer, C.c_long)
        self.divide = bind("ui_div", C.c_int, pointer, C.c_ulong, pointer, C.c_int)
        self.rsqrt = bind("rec_sqrt", C.c_int, pointer, pointer, C.c_int)
        self.exp2 = bind("exp2", C.c_int, pointer, pointer, C.c_int)
        self.numbers = [Number() for _ in range(3)]
        init = bind("init2", None, pointer, C.c_long)
        init(self.numbers[0], 24)
        for bound in self.numbers[1:]:
            init(bound, 128)

    def close(self):
        for number in self.numbers:
            self.clear(number)

    def exponent_table(self):
        source, lower, upper = self.numbers
        for i in range(256):
            self.set_float(source, i / 256, 0)
            self.exp2(lower, source, 3)
            self.exp2(upper, source, 2)
            rounded = self.get_double(lower, 0)
            assert rounded == self.get_double(upper, 0)
            yield rounded
        self.log2_constant(lower, 3)
        self.log2_constant(upper, 2)
        assert self.get_double(lower, 0) == self.get_double(upper, 0) == float.fromhex("0x1.62e42fefa39efp-1")

    def evaluate(self, inputs, bits):
        source, lower, upper = self.numbers
        self.set_float(source, inputs, 0)

        def interval(operation):
            for precision in (128, 256, 512, 1024, 2048):
                self.precision(lower, precision)
                self.precision(upper, precision)
                operation(lower, 3)  # RNDD
                operation(upper, 2)  # RNDU
                lo = float_bits(self.get_float(lower, 0))
                hi = float_bits(self.get_float(upper, 0))
                if lo == hi:
                    return lo
            raise RuntimeError(f"unresolved independent interval at {bits:#010x}")

        if bits & 0x7fff_ffff > 0x7f80_0000:
            return (0x7fc0_0000,) * 3
        reciprocal = interval(lambda dest, rounding: self.divide(dest, 1, source, rounding))
        if bits == 0x8000_0000:
            root = 0xff80_0000
        elif bits > 0x8000_0000:
            root = 0x7fc0_0000
        else:
            root = interval(lambda dest, rounding: self.rsqrt(dest, source, rounding))
        # MPFR's exponent range is finite. These two exact implications also
        # avoid forming astronomically large or small powers in the oracle.
        if inputs >= 128:
            exponential = 0x7f80_0000
        elif inputs <= -150:
            exponential = 0
        else:
            exponential = interval(lambda dest, rounding: self.exp2(dest, source, rounding))
        return reciprocal, root, exponential


def float_bits(x):
    return struct.unpack("<I", struct.pack("<f", x))[0]


def input_float(bits):
    return struct.unpack("<f", struct.pack("<I", bits))[0]


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def cargo_test(root, name, environment):
    result = subprocess.run(
        ["cargo", "test", "--offline", "--release", "--lib",
         name, "--", "--ignored", "--nocapture"],
        cwd=root, check=True, env={**os.environ, **environment},
        stdout=subprocess.PIPE, text=True,
    )
    print(result.stdout, end="")
    return result.stdout


# Ranges are half-open. Mask bits select vrcp, vrsq and vexp2 respectively.
DOMAIN = [
    (3, 1, 0x7f80_0000),
    (4, 0x3280_0001, 0x4300_0000),
    (4, 0xb280_0001, 0xc316_0000),
]


COMMON_SOURCES = (
    "scripts/v1_approximation_oracle.py", "src/v1/cycle/numerical_audit.rs",
)
ENGINE_SOURCES = {
    "cycle": ("src/v1/cycle/floating.rs", "src/v1/cycle/exp2.rs"),
    "functional": ("src/v1/functional/mod.rs", "src/v1/functional/float.rs",
                   "src/v1/functional/exp2.rs", "src/v1/functional/vector.rs"),
}


def sweep(root, oracle, library, first, end, workers, engine):
    ranges = [(mask, max(lo, first), min(hi, end))
              for mask, lo, hi in DOMAIN if max(lo, first) < min(hi, end)]
    with tempfile.TemporaryDirectory(prefix="strata64-sweep-") as temporary:
        directory = Path(temporary)
        environment = {
            "STRATA_V1_NUMERIC_SWEEP": temporary,
            "STRATA_V1_NUMERIC_WORKERS": str(workers),
            "STRATA_V1_NUMERIC_ENGINE": engine,
        }
        table = directory / "table.bin"
        table.write_bytes(struct.pack("<256d", *oracle.exponent_table()))
        (directory / "ranges.txt").write_text("".join(f"{mask} {lo} {hi}\n" for mask, lo, hi in ranges))
        log = cargo_test(root, "v1_cycle_approximation_sweep", environment)
        completed = [tuple(map(int, row)) for row in re.findall(
            r"^V1_NUMERICAL_RANGE mask=(\d+) first=(\d+) end=(\d+) delegated=(\d+)$",
            log, re.MULTILINE,
        )]
        assert [row[:3] for row in completed] == ranges
        delegated = [tuple(map(int, line.split())) for line in
                     (directory / "unresolved.txt").read_text().splitlines()]
        assert len(set(delegated)) == len(delegated) == sum(row[3] for row in completed)
        witnesses = directory / "mpfr.txt"
        with witnesses.open("w") as output:
            for operation, bits in delegated:
                assert any(lo <= bits < hi and mask & (1 << operation) for mask, lo, hi in ranges)
                expected = oracle.evaluate(input_float(bits), bits)[operation]
                print(operation, bits, expected, file=output)
        log = cargo_test(root, "v1_cycle_approximation_midpoints", environment)
        assert f"V1_NUMERICAL_MPFR_DELEGATIONS cases={len(delegated)}" in log.splitlines()
        return {
            "engine": engine, "first": first, "end": end,
            "domain_sweep": ranges == DOMAIN,
            "numeric_comparisons": sum(mask.bit_count() * (hi - lo) for mask, lo, hi in ranges),
            "ranges": [{"mask": mask, "first": lo, "end": hi, "mpfr": hard}
                       for mask, lo, hi, hard in completed],
            "mpfr": oracle.version, "mpfr_sha256": sha(library),
            "table_sha256": sha(table), "witnesses_sha256": sha(witnesses),
            "source_sha256": {name: sha(root / name)
                              for name in (*COMMON_SOURCES, *ENGINE_SOURCES[engine])},
        }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mpfr", type=Path, required=True, help="path to a Linux libmpfr.so")
    parser.add_argument("--first", type=lambda x: int(x, 0))
    parser.add_argument("--count", type=lambda x: int(x, 0))
    parser.add_argument("--sweep", action="store_true", help="verify the nontrivial domain with directed enclosures")
    parser.add_argument("--engine", choices=ENGINE_SOURCES, default="cycle")
    parser.add_argument("--workers", type=int, default=min(os.cpu_count() or 1, 8))
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    if args.first is None and args.count is None and args.sweep:
        args.first, args.count = 0, 2**32
    if args.first is None or args.count is None or not (0 <= args.first < args.first + args.count <= 2**32):
        parser.error("shard must be a nonempty interval of 32-bit encodings")
    if (args.report is not None or args.engine != "cycle") and not args.sweep:
        parser.error("--report and --engine functional require --sweep")
    root = Path(__file__).resolve().parents[1]
    library = args.mpfr.resolve(strict=True)
    oracle = Oracle(library)
    if args.sweep:
        try:
            report = sweep(root, oracle, library, args.first, args.first + args.count, args.workers, args.engine)
        finally:
            oracle.close()
        output = json.dumps(report, indent=2, sort_keys=True)
        if args.report is not None:
            args.report.write_text(output + "\n")
        print(output)
        return
    with tempfile.TemporaryDirectory(prefix="strata64-approximation-") as temporary:
        cases = Path(temporary) / "shard.bin"
        try:
            with cases.open("wb") as file:
                for bits in range(args.first, args.first + args.count):
                    file.write(struct.pack("<4I", bits, *oracle.evaluate(input_float(bits), bits)))
        finally:
            oracle.close()
        subprocess.run(
            ["cargo", "test", "--offline", "--release", "--lib",
             "v1_approximation_mpfr_shard", "--", "--ignored", "--nocapture"],
            cwd=root, check=True, env={**os.environ, "STRATA_V1_APPROX_ORACLE": str(cases)},
        )
        with cases.open("rb") as expected, library.open("rb") as binary:
            print(json.dumps({
                "first": args.first, "count": args.count,
                "expected_sha256": hashlib.file_digest(expected, "sha256").hexdigest(),
                "mpfr": oracle.version,
                "mpfr_sha256": hashlib.file_digest(binary, "sha256").hexdigest(),
            }, sort_keys=True))


if __name__ == "__main__":
    main()
