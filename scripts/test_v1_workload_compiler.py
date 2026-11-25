#!/usr/bin/env python3
"""Compile each reference workload from both frontends and run both V1 engines."""
import json
import os
import shutil
from pathlib import Path
import tempfile
from time import perf_counter
from v1_mc_parity import check_emission

from acceptance_runner import atomic_json, digest
from test_v1_control import BUILD, ROOT, STRATA, call


KERNELS = ("dot", "matmul", "varint", "crc", "aes", "dma_copy", "pointer_chase")
SOURCES = ROOT / "examples/v1-workloads"


def fetched_crypto(directory, images):
    run = call(
        "cargo", "test", "--offline", "--test", "v1_fetched_rtl", "--",
        "--ignored", "--nocapture", "fetched_crypto_matches_compiled_c_and_rust_workloads",
        env={**os.environ, "STRATA_V1_WORKLOAD_DIR": str(directory)},
    )
    rows = []
    for line in run.stdout.splitlines():
        if line.startswith("V1_CRYPTO_WORKLOAD "):
            _, image, size, cycles = line.split()
            rows.append({"image": image, "input_size": int(size.removeprefix("n=")),
                         "cycles": int(cycles.removeprefix("cycles=")),
                         "image_sha256": images[image]["image_sha256"]})
    assert run.stdout.count("test fetched_crypto_matches_compiled_c_and_rust_workloads ... ok") == 1
    assert len(rows) == 16 and {(row["image"], row["input_size"]) for row in rows} == {
        (f"{kernel}-{lang}", size) for lang in ("c", "rs")
        for kernel, sizes in (("crc", (0, 7, 8, 9, 15)), ("aes", (0, 1, 2))) for size in sizes
    }
    return rows


def fetched_varint(directory, images):
    run = call(
        "cargo", "test", "--offline", "--test", "v1_fetched_x_rtl", "--",
        "--ignored", "--nocapture", "fetched_x_runs_compiled_c_and_rust_varint",
        env={**os.environ, "STRATA_V1_WORKLOAD_DIR": str(directory)},
    )
    rows = []
    for line in run.stdout.splitlines():
        if line.startswith("V1_X_WORKLOAD "):
            _, image, scenario, cycles = line.split()
            rows.append({"image": image, "scenario": scenario,
                         "cycles": int(cycles.removeprefix("cycles=")),
                         "image_sha256": images[image]["image_sha256"]})
    assert run.stdout.count("test fetched_x_runs_compiled_c_and_rust_varint ... ok") == 1
    assert len(rows) == 8 and {(row["image"], row["scenario"]) for row in rows} == {
        (f"varint-{lang}", scenario) for lang in ("c", "rs")
        for scenario in ("empty", "mixed", "truncated", "overflow")
    }
    return rows


def fetched_vectors(directory, images):
    run = call(
        "cargo", "test", "--offline", "--test", "v1_fetched_f_rtl", "--",
        "--ignored", "--nocapture", "fetched_typed_vectors_run_compiled_dot_and_matrix",
        env={**os.environ, "STRATA_V1_WORKLOAD_DIR": str(directory)},
    )
    rows = []
    for line in run.stdout.splitlines():
        if line.startswith("V1_F_WORKLOAD "):
            _, image, scenario, cycles = line.split()
            rows.append({"image": image, "scenario": scenario,
                         "cycles": int(cycles.removeprefix("cycles=")),
                         "image_sha256": images[image]["image_sha256"]})
    assert run.stdout.count("test fetched_typed_vectors_run_compiled_dot_and_matrix ... ok") == 1
    assert len(rows) == 12 and {(row["image"], row["scenario"]) for row in rows} == {
        (f"{kernel}-{lang}", scenario) for lang in ("c", "rs")
        for kernel, cases in (("dot", ("terms-0", "terms-8", "terms-31")),
                              ("matmul", ("rows-0-depth-3", "rows-1-depth-0", "rows-2-depth-3")))
        for scenario in cases
    }
    return rows


def main():
    images = {}
    with tempfile.TemporaryDirectory(dir=BUILD) as temporary:
        directory = Path(temporary)
        for language in ("c", "rs"):
            source = SOURCES / f"workloads.{language}"
            for kernel in KERNELS:
                label = f"{kernel}-{language}"
                image = directory / f"{label}.elf"
                start = perf_counter()
                mode = "baseline" if language == "c" else "counted"
                args = (STRATA, "compile-v1", source, kernel, image,
                        "--regalloc", "global", "--control-flow", mode)
                result = call(*args)
                elapsed = perf_counter() - start
                check_emission(args, ROOT)
                images[label] = {
                    "source": str(source.relative_to(ROOT)),
                    "requested_control_flow": mode,
                    "diagnostic": result.stderr.strip(),
                    "source_sha256": digest(source),
                    "image_sha256": digest(image),
                    "image_bytes": image.stat().st_size,
                    "compile_seconds": round(elapsed, 6),
                    "cases": {},
                }

        output = call(
            "cargo", "test", "--offline", "--test", "v1_workloads", "--",
            "--ignored", "--nocapture", "compiled_reference_workloads",
            env={**os.environ, "STRATA_V1_WORKLOAD_DIR": str(directory)},
        )
        for line in output.stdout.splitlines():
            if line.startswith("COMPILED_WORKLOAD "):
                name, metrics = line.removeprefix("COMPILED_WORKLOAD ").split(" ", 1)
                kernel, language, scenario = name.split("-", 2)
                samples = images[f"{kernel}-{language}"]["cases"]
                assert scenario not in samples
                samples[scenario] = json.loads(metrics)
        samples = [case for image in images.values() for case in image["cases"].values()]
        assert len(samples) == 54 and all(image["cases"] for image in images.values())
        assert sum(case["fault"] == "Varint" for case in samples) == 2

        fetched_crypto_rows = fetched_crypto(directory, images)
        fetched_varint_rows = fetched_varint(directory, images)
        fetched_vector_rows = fetched_vectors(directory, images)

        invalid = directory / "invalid.ll"
        output_path = directory / "retained.elf"
        output_path.write_bytes(b"keep prior output")
        invalid.write_text("""
            declare i64 @__strata_v1_f32x8_sum(i64)
            define i64 @entry() {
                %result = call i64 @__strata_v1_f32x8_sum(i64 32)
                ret i64 %result
            }
        """)
        result = call(STRATA, "compile-v1", invalid, "entry", output_path, success=False)
        assert "invalid V1 builtin declaration or call" in result.stderr
        assert output_path.read_bytes() == b"keep prior output"

        valid = directory / "v1-only.ll"
        valid.write_text("""
            declare i64 @__strata_v1_crc32c(i64, i64)
            define i64 @entry() {
                %result = call i64 @__strata_v1_crc32c(i64 0, i64 0)
                ret i64 %result
            }
        """)
        result = call(STRATA, "compile-llvm", valid, "entry", output_path, success=False)
        assert "unresolved external call" in result.stderr
        assert output_path.read_bytes() == b"keep prior output"

        verified = BUILD / "v1-compiled-workloads"
        verified.mkdir(exist_ok=True)
        for label, evidence in images.items():
            name = f"{label}.elf"
            staged = directory / name
            assert digest(staged) == evidence["image_sha256"]
            shutil.copyfile(staged, verified / name)

    report = {
        "verified_images": images,
        "fetched_crypto_rtl": fetched_crypto_rows,
        "fetched_varint_rtl": fetched_varint_rows,
        "fetched_typed_vector_rtl": fetched_vector_rows,
        "scenarios": len(samples),
        "engines": ["functional", "cycle"],
        "allocator": "global",
        "rejections": 2,
        "mc_identical_images": len(images),
        "machine_identical_images": len(images),
        "differential_state_trace_and_memory_checked": True,
    }
    atomic_json(BUILD / "v1-workload-compiler-report.json", report)
    print(f"V1 workload compiler: {len(images)} C/Rust images, {len(samples)} scenarios in both engines")
    print(f"V1 fetched crypto RTL: {len(fetched_crypto_rows)} compiled scenarios")
    print(f"V1 fetched X RTL: {len(fetched_varint_rows)} compiled varint scenarios")
    print(f"V1 fetched typed-vector RTL: {len(fetched_vector_rows)} compiled dot and matrix scenarios")


if __name__ == "__main__":
    main()
