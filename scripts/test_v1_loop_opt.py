#!/usr/bin/env python3
"""Compile scalar C/Rust fixtures and compare the verified loop variants."""
import json
import os
from pathlib import Path
import tempfile

from acceptance_runner import atomic_json, digest
from test_v1_control import BUILD, ROOT, STRATA, call

SOURCES = ROOT / "examples/v1-loop-opt"


def vector(work):
    reports = {}
    for language in ("c", "rs"):
        for kernel in ("map_add", "map_sub", "map_mul", "dot", "misaligned", "overlap"):
            for mode in ("off", "vector"):
                label = f"{kernel}-{language}-{mode}"
                image = work / f"{label}.elf"
                result = call(STRATA, "compile-v1", SOURCES / f"vector.{language}", kernel, image,
                              "--regalloc", "global", "--v1-frontend", "native",
                              "--v1-loop-opt", mode)
                if mode == "vector":
                    outcome = "retained scalar" if kernel in ("misaligned", "overlap") else "selected"
                    assert f"V1 vector {outcome} {kernel}" in result.stderr, result.stderr
                reports[label] = {"image_sha256": digest(image), "diagnostics": result.stderr.splitlines()}
    result = call("cargo", "test", "--offline", "--test", "v1_loop_opt", "--", "--ignored",
                  "--nocapture", "binary32", env={**os.environ, "STRATA_V1_LOOP_FIXTURES": str(work)})
    for line in result.stdout.splitlines():
        if line.startswith("V1_LOOP_METRIC "):
            label, measurements = line.removeprefix("V1_LOOP_METRIC ").split(" ", 1)
            reports[label].update(json.loads(measurements))
    assert all("cycles" in result for result in reports.values())
    return reports


def main():
    with tempfile.TemporaryDirectory(dir=BUILD) as directory:
        report = {"binary32": vector(Path(directory)), "binary32_scenarios": 248}
    atomic_json(BUILD / "v1-loop-opt-report.json", report)
    print("PASS: 248 binary32 vectorization scenarios in both reference engines")


if __name__ == "__main__":
    main()
