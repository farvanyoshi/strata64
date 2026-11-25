#!/usr/bin/env python3
"""Compile scalar C/Rust fixtures and compare the verified loop variants."""
import argparse
import json
import os
from pathlib import Path
import tempfile

from acceptance_runner import atomic_json, digest
from test_v1_control import BUILD, ROOT, STRATA, call
from v1_mc_parity import check_emission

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


def vector_rtl(work, images):
    run = call("cargo", "test", "--offline", "--test", "v1_fetched_rtl", "--", "--ignored",
               "--nocapture", "fetched_vector_hardware_matches_native_frontends",
               env={**os.environ, "STRATA_V1_LOOP_FIXTURES": str(work)})
    rows = []
    for line in run.stdout.splitlines():
        if line.startswith("V1_VECTOR_RTL "):
            _, label, length, cycles = line.split()
            image = label.removesuffix("-native") + "-vector"
            rows.append({"kernel": label, "length": int(length.removeprefix("n=")),
                         "cycles": int(cycles.removeprefix("cycles=")),
                         "image_sha256": images[image]["image_sha256"]})
    assert run.stdout.count("test fetched_vector_hardware_matches_native_frontends ... ok") == 1
    assert len(rows) == 6 and {(row["kernel"], row["length"]) for row in rows} == {
        (name, n) for name in ("map_mul-c-native", "dot-rs-native") for n in (0, 8, 9)
    }
    return rows


def dma(work):
    reports = {}
    for language in ("c", "rs"):
        for kernel, mode in [
            ("matrix", "dma"), ("matrix", "off"), ("short_range", "dma"),
            ("wrapped_range", "dma"), ("other_layout", "dma"),
        ]:
            label = f"{kernel}-{language}-{mode}"
            image = work / f"{label}.elf"
            args = (STRATA, "compile-v1", SOURCES / f"matrix.{language}", kernel, image,
                    "--regalloc", "global", "--v1-frontend", "native", "--v1-loop-opt", mode)
            result = call(*args)
            if mode == "dma":
                outcome = "selected" if kernel == "matrix" else "retained scalar"
                assert f"V1 DMA {outcome} {kernel}" in result.stderr, result.stderr
                if kernel == "matrix" and language == "c":
                    check_emission(args, ROOT)
            reports[label] = {"image_sha256": digest(image), "diagnostics": result.stderr.splitlines()}
    image = work / "serial.elf"
    call(STRATA, "compile-v1", SOURCES / "serial.c", "serial", image,
         "--v1-frontend", "native", "--regalloc", "global", "--v1-loop-opt", "dma")
    reports["serial"] = {"image_sha256": digest(image)}
    result = call("cargo", "test", "--offline", "--test", "v1_loop_opt", "--", "--ignored",
                  "--nocapture", "dma_panels", env={**os.environ, "STRATA_V1_LOOP_FIXTURES": str(work)})
    for line in result.stdout.splitlines():
        if line.startswith("V1_DMA_METRIC "):
            label, measurements = line.removeprefix("V1_DMA_METRIC ").split(" ", 1)
            reports[label].update(json.loads(measurements))
    assert all("cycles" in reports[label] for label in ("serial", "matrix-c-dma", "matrix-rs-dma"))
    return reports


def modes(work):
    combined = work / "combined.elf"
    common = ("--regalloc", "global", "--v1-frontend", "native")
    call(STRATA, "compile-v1", SOURCES / "matrix.c", "matrix", combined,
         *common, "--v1-loop-opt", "all")
    assert combined.read_bytes() == (work / "matrix-c-dma.elf").read_bytes()

    source = SOURCES / "vector.c"
    args = (STRATA, "compile-units-v1", "map_mul", combined, source, *common)
    result = call(*args, "--v1-loop-opt", "vector")
    assert "V1 vector selected map_mul" in result.stderr
    prior = combined.read_bytes()
    for options in (("--v1-loop-opt", "unknown"), ("--v1-loop-opt", "off", "--v1-loop-opt", "vector")):
        call(*args, *options, success=False)
        assert combined.read_bytes() == prior

    # Inject a bad private record after successful optimized lowering. The
    # final-byte verifier still owns acceptance of the fallback image.
    wrapper = work / "backend-with-bad-optimized-output"
    backend = Path(os.environ.get("STRATA_LLC", ROOT / "build/strata-llc")).resolve()
    wrapper.write_text(f"""#!/usr/bin/env python3
from pathlib import Path
import subprocess
import sys
args = sys.argv[1:]
subprocess.run([{str(backend)!r}, *args], check=True)
if args[args.index('--v1-loop-opt') + 1] == 'vector':
    Path(args[2]).write_bytes(b'invalid MC record')
""")
    wrapper.chmod(0o755)
    result = call(*args, "--v1-loop-opt", "vector", env={**os.environ, "STRATA_LLC": str(wrapper)})
    assert "V1 loop optimization fallback to off" in result.stderr, result.stderr
    call(STRATA, "verify-v1", combined)
    return True


def affine(work):
    optimized = ("row_major", "reverse_rows", "padded_panels", "reverse_panels", "runtime_stride")
    declined = ("short_affine", "runtime_short", "nonlinear")
    images = {}
    for language in ("c", "rs"):
        for kernel, mode in [
            *((name, "dma") for name in (*optimized, *declined)),
            ("row_major", "off"), ("runtime_stride", "off"),
        ]:
            label = f"{kernel}-{language}-{mode}"
            image = work / f"affine-{label}.elf"
            args = (STRATA, "compile-v1", SOURCES / f"affine.{language}", kernel, image,
                    "--regalloc", "global", "--v1-frontend", "native", "--v1-loop-opt", mode)
            result = call(*args)
            if mode == "dma":
                outcome = "selected" if kernel in optimized else "retained scalar"
                assert f"V1 DMA {outcome} {kernel}" in result.stderr, result.stderr
                assert "fallback to off" not in result.stderr, result.stderr
            if language == "c" and mode == "dma" and kernel in ("row_major", "runtime_stride"):
                check_emission(args, ROOT)
            images[label] = {"image_sha256": digest(image), "diagnostics": result.stderr.splitlines()}
    result = call("cargo", "test", "--offline", "--test", "v1_loop_opt", "--", "--ignored",
                  "--nocapture", "affine_dma", env={**os.environ, "STRATA_V1_LOOP_FIXTURES": str(work)})
    cases = 0
    for line in result.stdout.splitlines():
        if line.startswith("V1_AFFINE_METRIC "):
            label, measurements = line.removeprefix("V1_AFFINE_METRIC ").split(" ", 1)
            image, choice = label.rsplit("-", 1)
            images[image].setdefault("measurements", {})[choice] = json.loads(measurements)
        elif line.startswith("V1_AFFINE_SCENARIOS "):
            cases = int(line.split()[-1])
    assert cases == 124
    for language in ("c", "rs"):
        for kernel, choices in (("row_major", ("0",)), ("runtime_stride", ("0", "1"))):
            for choice in choices:
                fast = images[f"{kernel}-{language}-dma"]["measurements"][choice]
                slow = images[f"{kernel}-{language}-off"]["measurements"][choice]
                assert fast["cycles"] < slow["cycles"]
                assert fast["transfer_bytes"] == 192 < slow["transfer_bytes"]
    return {"scenarios": cases, "images": images, "engines": ["functional", "cycle"],
            "optimized_layouts": list(optimized), "scalar_fallbacks": list(declined)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--affine-only", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir=BUILD) as directory:
        work = Path(directory)
        if not args.affine_only:
            images = vector(work)
            report = {
                "binary32": images, "binary32_scenarios": 248,
                "fetched_vector_rtl": vector_rtl(work, images),
                "dma": dma(work), "dma_scenarios": 31,
                "mode_and_fallback_checks": modes(work),
            }
            atomic_json(BUILD / "v1-loop-opt-report.json", report)
            print("PASS: 248 binary32 and 31 DMA-loop scenarios in both reference engines")
        atomic_json(BUILD / "v1-affine-dma-report.json", affine(work))
        print("PASS: 124 affine DMA scenarios in both reference engines")


if __name__ == "__main__":
    main()
