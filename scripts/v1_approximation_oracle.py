#!/usr/bin/env python3
"""Generate and verify one contiguous binary32 approximation shard with MPFR."""
import argparse
import ctypes as C
import hashlib
import json
import os
from pathlib import Path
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mpfr", type=Path, required=True, help="path to a Linux libmpfr.so")
    parser.add_argument("--first", type=lambda x: int(x, 0), required=True)
    parser.add_argument("--count", type=lambda x: int(x, 0), required=True)
    args = parser.parse_args()
    if not (0 <= args.first < args.first + args.count <= 2**32):
        parser.error("shard must be a nonempty interval of 32-bit encodings")
    root = Path(__file__).resolve().parents[1]
    library = args.mpfr.resolve(strict=True)
    oracle = Oracle(library)
    with tempfile.TemporaryDirectory(prefix="strata64-approximation-") as temporary:
        cases = Path(temporary) / "shard.bin"
        try:
            with cases.open("wb") as file:
                for bits in range(args.first, args.first + args.count):
                    inputs = struct.unpack("<f", struct.pack("<I", bits))[0]
                    file.write(struct.pack("<4I", bits, *oracle.evaluate(inputs, bits)))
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
