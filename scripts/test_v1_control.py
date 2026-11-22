#!/usr/bin/env python3
"""Compare compiled scalar control flow under all four V1 scheduling modes."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
from time import perf_counter
from v1_mc_parity import check_emission

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "build"
STRATA = ROOT / "target/debug/strata"
MODES = ("baseline", "prepared", "counted", "all")
ALLOCATORS = ("spill-all", "block-local", "global")

SIMPLE = """
typedef unsigned long U;
static volatile U data[2] = {TRIPS, 7};
U entry(void) {
    U n = data[0];
    for (U i = 0; i < n; ++i) data[1] = data[1] * 3 + i;
    return data[1];
}
"""
NESTED = """
typedef unsigned long U;
volatile U data[3] = {2, 2, 7};
extern void leaf(void);
U entry(void) {
    U n = data[0], m = data[1];
    for (U i = 0; i < n; ++i) {
        for (U j = 0; j < m; ++j) leaf();
        data[2] += i;
    }
    return data[2];
}
"""
LEAF = """
extern volatile unsigned long data[3];
void leaf(void) {
    for (unsigned long k = 0; k < 2; ++k) data[2] += k + 1;
}
"""
RUST = """
#![no_std]
static mut DATA: [u64; 2] = [6, 7];
#[unsafe(no_mangle)]
pub extern "C" fn entry() -> u64 {
    let p = (&raw mut DATA).cast::<u64>();
    let n = unsafe { p.read_volatile() };
    let sum = unsafe { p.add(1) };
    for i in 0..n {
        unsafe { sum.write_volatile(sum.read_volatile().wrapping_mul(3) + i) };
    }
    unsafe { sum.read_volatile() }
}
"""
PHI = """
@data = global [2 x i64] [i64 5, i64 0], align 16
define i64 @entry() {
entry:
  %n = load volatile i64, ptr @data, align 8
  br label %header
header:
  %i = phi i64 [0, %entry], [%next, %loop]
  %a = phi i64 [3, %entry], [%b, %loop]
  %b = phi i64 [1, %entry], [%sum, %loop]
  %more = icmp ult i64 %i, %n
  br i1 %more, label %loop, label %exit
loop:
  %sum = add i64 %a, %b
  %next = add nuw i64 %i, 1
  br label %header
exit:
  %first = mul i64 %a, 3
  %second = mul i64 %b, 5
  %ab = add i64 %first, %second
  %result = add i64 %ab, %i
  store volatile i64 %result, ptr getelementptr ([2 x i64], ptr @data, i64 0, i64 1)
  ret i64 %result
}
"""
UNPROVEN = """
static volatile unsigned long data[2] = {0, 3};
unsigned long entry(void) {
    while (data[1]) data[1] -= 1;
    return data[1];
}
"""


def call(*args, env=None, success=True):
    result = subprocess.run(args, cwd=ROOT, env=env, capture_output=True, text=True)
    assert (result.returncode == 0) == success, (args, result.stdout, result.stderr)
    return result


def recurrence(count):
    value = 7
    for i in range(count):
        value = value * 3 + i
    return value


def main():
    with tempfile.TemporaryDirectory(dir=BUILD) as temporary:
        directory = Path(temporary)
        cases = []

        def compile_case(label, mode, allocator, expected, data_offset, *sources, native=True):
            paths = [directory / source for source in sources]
            name = f"{label}-{allocator}-{mode}"
            image = directory / f"{name}.elf"
            flags = ["--regalloc", allocator, "--control-flow", mode]
            start = perf_counter()
            if len(paths) == 1:
                if native:
                    flags.append("--native-calls")
                args = (STRATA, "compile-v1", paths[0], "entry", image, *flags)
            else:
                args = (STRATA, "compile-units-v1", "entry", image, *paths, *flags)
            result = call(*args)
            elapsed = perf_counter() - start
            check_emission(args, ROOT)
            cases.append({
                "name": name, "case": label, "mode": mode, "allocator": allocator,
                "result": expected, "data_offset": data_offset, "image": str(image),
                "compile_seconds": round(elapsed, 6),
                "image_sha256": hashlib.sha256(image.read_bytes()).hexdigest(),
                "diagnostic": result.stderr.strip(),
            })
            return image

        (directory / "simple.c").write_text(SIMPLE.replace("TRIPS", "6"))
        for allocator in ALLOCATORS:
            for mode in MODES:
                compile_case("simple", mode, allocator, recurrence(6), 40, "simple.c")

        (directory / "nested.c").write_text(NESTED)
        (directory / "leaf.c").write_text(LEAF)
        nested_result = 7 + 2 * 2 * sum(range(1, 3)) + sum(range(2))
        for mode in MODES:
            compile_case("nested", mode, "block-local", nested_result, 48, "nested.c", "leaf.c")
        for trips in (0, 1):
            source = f"trips{trips}.c"
            (directory / source).write_text(SIMPLE.replace("TRIPS", str(trips)))
            compile_case(f"trips{trips}", "all", "block-local", recurrence(trips), 40, source)
        (directory / "phi.ll").write_text(PHI)
        a, b = 3, 1
        for _ in range(5):
            a, b = b, a + b
        for allocator in ALLOCATORS:
            compile_case("phi", "all", allocator, 3*a + 5*b + 5, 40, "phi.ll", native=False)
        (directory / "loop.rs").write_text(RUST)
        compile_case("rust", "all", "block-local", recurrence(6), 40, "loop.rs", native=False)
        (directory / "unproven.c").write_text(UNPROVEN)
        compile_case("unproven", "counted", "block-local", 0, 40, "unproven.c")
        assert "V1 counted fallback" in cases[-1]["diagnostic"]

        manifest = directory / "cases.json"
        manifest.write_text(json.dumps([
            {field: case[field] for field in ("name", "mode", "result", "data_offset", "image")}
            for case in cases
        ]))
        run = call(
            "cargo", "test", "--offline", "--test", "v1_compiler", "--",
            "--ignored", "--nocapture", "compiled_v1_control_modes",
            env={**os.environ, "STRATA_V1_CONTROL_FIXTURES": str(manifest)},
        )
        assert "compiled_v1_control_modes ... ok" in run.stdout
        metrics = {}
        for line in run.stdout.splitlines():
            if line.startswith("V1_CONTROL "):
                name, captured = line.removeprefix("V1_CONTROL ").split(" ", 1)
                metrics[name] = json.loads(captured)
        assert len(metrics) == len(cases)
        for case in cases:
            case.update(metrics[case["name"]])
            case.pop("image")
        by_id = {(c["case"], c["allocator"], c["mode"]): c for c in cases}
        for allocator in ALLOCATORS:
            baseline, prepared, counted, combined = [
                by_id["simple", allocator, mode] for mode in MODES
            ]
            assert prepared["fast_branches"] > 0 and prepared["cycles"] < baseline["cycles"]
            assert counted["loop_hits"] > 0 and counted["cycles"] < baseline["cycles"]
            assert combined["fast_branches"] > 0 and combined["loop_hits"] > 0
            assert combined["cycles"] < baseline["cycles"]
            assert by_id["phi", allocator, "all"]["counted_issues"] > 0
        nested = by_id["nested", "block-local", "all"]
        assert nested["fast_calls"] > 0 and nested["fast_returns"] > 0
        assert nested["counted_sites"] >= 2 and nested["counter_saves"] > 0
        assert nested["counter_saves"] == nested["counter_restores"]
        assert nested["cycles"] < by_id["nested", "block-local", "baseline"]["cycles"]
        assert by_id["trips0", "block-local", "all"]["counted_issues"] == 0
        assert by_id["trips1", "block-local", "all"]["taken_backedges"] == 0
        assert by_id["rust", "block-local", "all"]["loop_hits"] > 0

        # Return a candidate accepted by the prototype assembler that writes
        # into V1's undeclared trap range. Baseline still uses the real backend.
        backend = directory / "backend"
        backend.write_text(
            "#!/usr/bin/env python3\n"
            "import os, sys\n"
            "from pathlib import Path\n"
            "if sys.argv[sys.argv.index('--control-flow') + 1] == 'prepared':\n"
            "    Path(sys.argv[3]).write_text('{ movi r1 = 520192 }\\n"
            "{ st.lsd [r1] = r0 }\\n{ halt }\\n')\n"
            "else:\n"
            "    real = os.environ['STRATA_REAL_LLC']\n"
            "    os.execv(real, [real, *sys.argv[1:]])\n"
        )
        backend.chmod(0o700)
        recovered = directory / "verified-baseline.elf"
        result = call(
            STRATA, "compile-v1", directory / "simple.c", "entry", recovered, "--native-calls",
            "--control-flow", "prepared", "--v1-backend", "assembly",
            env={**os.environ, "STRATA_LLC": str(backend), "STRATA_REAL_LLC": str(BUILD / "strata-llc")},
        )
        assert "V1 control-flow fallback" in result.stderr and "deployment ownership" in result.stderr
        assert recovered.read_bytes() == (directory / "simple-block-local-baseline.elf").read_bytes()

        malformed = directory / "bad-mc-backend"
        malformed.write_text(
            "#!/usr/bin/env python3\n"
            "import sys\n"
            "from pathlib import Path\n"
            "Path(sys.argv[3]).write_bytes(b'STRMC001')\n"
        )
        malformed.chmod(0o755)
        original = recovered.read_bytes()
        rejected = call(
            STRATA, "compile-v1", directory / "simple.c", "entry", recovered,
            "--v1-backend", "mc", success=False,
            env={**os.environ, "STRATA_LLC": str(malformed)},
        )
        assert "truncated V1 MC record" in rejected.stderr
        assert recovered.read_bytes() == original

        for args in (("--control-flow", "bogus"), ("--control-flow",),
                     ("--control-flow", "all", "--control-flow", "counted")):
            original = recovered.read_bytes()
            call(STRATA, "compile-v1", directory / "simple.c", "entry", recovered,
                 *args, success=False)
            assert recovered.read_bytes() == original

    summary = {
        "cases": cases,
        "fallback_verified": True,
        "mc_identical_images": len(cases),
        "machine_identical_images": len(cases),
        "mc_malformed_output_preserved": True,
        "option_rejections": 3,
        "slot_utilization": "encoded operation slots in issued bundles divided by eight slots per core cycle",
    }
    (BUILD / "v1-control-compiler-report.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(f"PASS: {len(cases)} compiled V1 controls in both engines, with warm transfers, loop-buffer hits and verified fallback")


if __name__ == "__main__":
    main()
