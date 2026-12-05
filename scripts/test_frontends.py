#!/usr/bin/env python3
"""Actual installed C/Rust frontend output and an independent integer oracle."""
from pathlib import Path
import random, subprocess, sys
from v1_mc_parity import check_emission
root=Path(__file__).resolve().parents[1]
build=root/'build';build.mkdir(exist_ok=True)
def cmd(*args):
    return subprocess.run(args,cwd=root,check=True,text=True,capture_output=True).stdout
cmd('cargo','build','--offline')
source_c='unsigned long kernel(unsigned long a, unsigned long b) { return a < b ? a * 7 + (b ^ a) : b * 11 - (a | b); }\n'
source_rs='#![no_std]\n#[unsafe(no_mangle)] pub extern "C" fn kernel(a:u64,b:u64)->u64 { if a < b { a.wrapping_mul(7).wrapping_add(b ^ a) } else { b.wrapping_mul(11).wrapping_sub(a | b) } }\n'
for ext,src in [('c',source_c),('rs',source_rs)]:
    (build/f'frontend.{ext}').write_text(src)
    cmd('target/debug/strata','compile',f'build/frontend.{ext}','kernel',f'build/frontend-{ext}.elf')
rng=random.Random(64);cases=[(0,0),(0,1),(1,0),(2**64-1,2**64-1),(2**64-1,1),(1,2**64-1)]
cases += [(rng.randrange(2**64),rng.randrange(2**64)) for _ in range(40)]
for a,b in cases:
    expected=((a*7+(b^a)) if a<b else (b*11-(a|b))) & (2**64-1)
    for ext in ['c','rs']:
        for engine in ['run','interpret']:
            out=cmd('target/debug/strata',engine,f'build/frontend-{ext}.elf','--arg',str(a),'--arg',str(b))
            actual=int(out.split('r8=')[1].split()[0]);assert actual==expected,(engine,ext,a,b,expected,actual)
print(f'PASS: C and Rust frontends, {len(cases)*4} independent-oracle comparisons across both engines')


def test_v1_frontends():
    """Compile checked scalar V1 images and compare with an independent oracle."""
    import hashlib
    import json
    import os
    import re
    import tempfile

    c = """
volatile unsigned long seed = 7;
volatile unsigned short answer;
static __attribute__((noinline)) unsigned long add_four(unsigned long x) { return x + 4; }

long entry(void) {
    volatile unsigned long local = add_four(seed);
    unsigned long accumulator = 0;
    for (unsigned i = 0; i < 6; ++i) accumulator += local + i;
    answer = accumulator;
    return accumulator;
}
"""
    rust = """
#![no_std]

static mut SEED: u32 = 0xfedcba98;
static mut ANSWER: u64 = 0;

#[unsafe(no_mangle)]
pub extern "C" fn entry() -> u64 {
    let mut word = unsafe { core::ptr::read_volatile(&raw const SEED) } as u64;
    for i in 0..5 {
        word = word.wrapping_mul(7) ^ i;
        unsafe { core::ptr::write_volatile(&raw mut ANSWER, word) };
    }
    unsafe { core::ptr::read_volatile(&raw const ANSWER) }
}
"""
    rust_result = 0xfedcba98
    for i in range(5):
        rust_result = ((rust_result * 7) ^ i) & (2**64 - 1)

    driver = root / 'target/debug/strata'
    records = []
    with tempfile.TemporaryDirectory(dir=build) as scratch:
        directory = Path(scratch)
        abi_check = None
        for extension, source, oracle in [
            ('c', c, sum(7 + 4 + i for i in range(6))),
            ('rs', rust, rust_result),
        ]:
            path = directory / f'program.{extension}'
            path.write_text(source)
            for allocator in ('spill-all', 'block-local', 'global'):
                image = directory / f'{extension}-{allocator}.elf'
                args = (driver, 'compile-v1', path, 'entry', image, '--regalloc', allocator)
                cmd(*args)
                check_emission(args, root)
                assert json.loads(cmd(driver, 'verify-v1', image))['verified']
                info = cmd(driver, 'inspect-v1', image)
                assert '1 calls, 1 returns' in info, info
                observed = cmd(driver, 'interpret-v1', image)
                assert observed == cmd(driver, 'simulate-v1', image)
                assert int(re.search(r'r8=(\d+)', observed)[1]) == oracle
                records.append({
                    'frontend': extension,
                    'allocator': allocator,
                    'result': oracle,
                    'cycles': int(re.search(r'(\d+) core cycles', observed)[1]),
                    'image_bytes': image.stat().st_size,
                    'image_sha256': hashlib.sha256(image.read_bytes()).hexdigest(),
                })
                if extension == 'c' and allocator == 'block-local':
                    abi_check = image

        checked = subprocess.run(
            ['cargo', 'test', '--offline', '--test', 'v1_compiler', '--', '--ignored',
             'compiled_v1_bootstrap_preserves_abi_and_fixed_transfer_timing'],
            env={**os.environ, 'STRATA_V1_COMPILER_FIXTURE': str(abi_check)},
            cwd=root, check=True, text=True, capture_output=True,
        )
        assert 'compiled_v1_bootstrap_preserves_abi_and_fixed_transfer_timing ... ok' in checked.stdout

        output = directory / 'preserve.elf'
        original = abi_check.read_bytes()
        output.write_bytes(original)
        for source, diagnostic in [
            ('define i64 @entry(i64 %x) { ret i64 %x }', 'must take no arguments'),
            ('define i32 @entry() { ret i32 7 }', 'must return a 64-bit integer or void'),
            ('declare i64 @missing()\ndefine i64 @entry() { %v = call i64 @missing()\n ret i64 %v }',
             'unresolved external call'),
            ('@idx = global i64 0\ndefine i64 @entry() {\n %a = alloca [270000 x i8], align 32\n'
             ' %i = load volatile i64, ptr @idx\n %p = getelementptr [270000 x i8], ptr %a, i64 0, i64 %i\n'
             ' store volatile i8 3, ptr %p\n ret i64 0\n }', 'frame exceeds reserved stack'),
        ]:
            invalid = directory / 'invalid.ll'
            invalid.write_text(source)
            failure = subprocess.run([driver, 'compile-v1', invalid, 'entry', output], cwd=root,
                                     text=True, capture_output=True)
            assert failure.returncode and diagnostic in failure.stderr, failure.stderr
            assert output.read_bytes() == original
        assert not list(directory.glob('.strata-tmp-*'))
    report = {'cases': records, 'abi_trace_and_memory_checked': True, 'rejections': 4, 'mc_identical_images': len(records), 'machine_identical_images': len(records)}
    (build / 'v1-scalar-compiler-report.json').write_text(json.dumps(report, indent=2) + '\n')
    print('PASS: verified STRATA04 C and Rust scalar compilation, 12 oracle runs, ABI and timing checks, and 4 rejections')


test_v1_frontends()

subprocess.run(["python3", "scripts/test_v1_native.py"], cwd=root, check=True)

subprocess.run(["python3", "scripts/test_v1_control.py"], cwd=root, check=True)
subprocess.run(["python3", "scripts/test_v1_workload_compiler.py"], cwd=root, check=True)

subprocess.run(["python3", "scripts/test_v1_binary32.py"], cwd=root, check=True)

subprocess.run(["python3", "scripts/test_v1_dma_matrix.py"], cwd=root, check=True)

cache_rtl = [
    f"rtl/strata_{name}.sv"
    for name in (
        "dma_cache_tags", "sc_config", "sc_directory", "sc_dirty_order", "sc_geometry", "sc_lookup",
        "sc_lookup_pipe", "sc_order_state", "sc_probe", "sc_reservations",
        "sc_tag_bank", "sc_transaction", "sc_ways", "sc_writeback",
    )
]

for profile, flags in (
    ("--v1", []),
    ("--v1-vector", ["-GV1_VECTOR=1"]),
    ("--v1-crypto", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1"]),
    ("--v1-x", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1"]),
    ("--v1-typed-vectors", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1"]),
    ("--v1-ieee", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1", "-GV1_FP=1"]),
    ("--v1-full-f", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1", "-GV1_FP=1", "-GV1_APPROX=1"]),
    ("--v1-base", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                   "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1"]),
    ("--v1-rotating", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                       "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_ROTATE=1"]),
    ("--v1-store-buffer", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                           "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_ROTATE=1", "-GV1_SSB=1"]),
    ("--v1-poison", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                      "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_ROTATE=1",
                      "-GV1_SSB=1", "-GV1_POISON=1"]),
    ("--v1-act", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                  "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_ROTATE=1",
                  "-GV1_SSB=1", "-GV1_POISON=1", "-GV1_ACT=1"]),
    ("--v1-trap-record", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                          "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_ROTATE=1",
                          "-GV1_SSB=1", "-GV1_POISON=1", "-GV1_ACT=1", "-GV1_TRAP=1"]),
    ("--v1-handler", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                      "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_ROTATE=1",
                      "-GV1_SSB=1", "-GV1_POISON=1", "-GV1_ACT=1", "-GV1_TRAP=1", "-GV1_HANDLER=1"]),
    ("--v1-repair", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                     "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_ROTATE=1",
                     "-GV1_SSB=1", "-GV1_POISON=1", "-GV1_ACT=1", "-GV1_TRAP=1",
                     "-GV1_HANDLER=1", "-GV1_REPAIR=1"]),
    ("--v1-eret", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                   "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_ROTATE=1",
                   "-GV1_SSB=1", "-GV1_POISON=1", "-GV1_ACT=1", "-GV1_TRAP=1",
                   "-GV1_HANDLER=1", "-GV1_REPAIR=1", "-GV1_ERET=1"]),
    ("--v1-async", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                    "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_ASYNC=1"]),
    ("--v1-dma-get", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                      "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_DMA=1"]),
    ("--v1-dma-put", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                      "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_DMA=1", "-GV1_DMA_PUT=1"]),
    ("--v1-dma-list", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                       "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_DMA=1",
                       "-GV1_DMA_PUT=1", "-GV1_DMA_LIST=1"]),
    ("--v1-dma-copy", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                       "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_DMA=1",
                       "-GV1_DMA_PUT=1", "-GV1_DMA_LIST=1", "-GV1_DMA_COPY=1"]),
    ("--v1-ifetch", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                     "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_DMA=1",
                     "-GV1_DMA_PUT=1", "-GV1_DMA_LIST=1", "-GV1_DMA_COPY=1", "-GV1_IFETCH=1"]),
    ("--v1-ifetch-activate", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                              "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_DMA=1",
                              "-GV1_DMA_PUT=1", "-GV1_DMA_LIST=1", "-GV1_DMA_COPY=1",
                              "-GV1_IFETCH=1", "-GV1_IFETCH_ACTIVATE=1"]),
    ("--v1-cache", ["-GV1_VECTOR=1", "-GV1_CRYPTO=1", "-GV1_X=1", "-GV1_F=1",
                     "-GV1_FP=1", "-GV1_APPROX=1", "-GV1_BASE=1", "-GV1_DMA=1",
                     "-GV1_DMA_PUT=1", "-GV1_DMA_LIST=1", "-GV1_DMA_COPY=1",
                     "-GV1_IFETCH=1", "-GV1_CACHE=1"]),
):
    extra_sources = cache_rtl if profile == "--v1-cache" else []
    subprocess.run(
        ["verilator", "--lint-only", "-Wall", "-Wno-UNUSEDPARAM", "-Irtl",
         "--top-module", "strata_scalar_core", "-GV1_ENCODING=1", *flags,
         "rtl/strata_scalar_core.sv", "rtl/strata_scalar_issue.sv", "rtl/strata_binary32.sv",
         "rtl/strata_crc32c.sv", "rtl/strata_aes_round.sv", "rtl/strata_sha256.sv",
         "rtl/strata_x_integer.sv", "rtl/strata_mask_permute.sv", "rtl/strata_f_issue.sv",
         "rtl/strata_vector_integer.sv", "rtl/strata_f32_reduce.sv", "rtl/strata_ieee_pipeline.sv",
         "rtl/strata_ieee_vector.sv", "rtl/strata_float_convert.sv", "rtl/strata_bf16_dot.sv",
         "rtl/strata_f32_reciprocal.sv", "rtl/strata_f32_exp2.sv", "rtl/strata_store_buffer.sv",
         "rtl/strata_act.sv", "rtl/strata_async_port.sv", "rtl/strata_dma_inbound.sv",
         "rtl/strata_dma_two_tags.sv", "rtl/strata_dma_service_split.sv", "rtl/strata_dma_geometry.sv",
         "rtl/strata_dma_read_window.sv", "rtl/strata_dma_write_progress.sv",
         "rtl/strata_dma_list_geometry.sv", "rtl/strata_dma_list_target.sv",
         "rtl/strata_dma_list_cursor.sv", "rtl/strata_dma_lists.sv", "rtl/strata_dma_copy_geometry.sv",
         "rtl/strata_ifetch_geometry.sv", "rtl/strata_ifetch_split.sv", "rtl/strata_ifetch_load_guard.sv",
         "rtl/strata_ifetch_append_guard.sv", *extra_sources],
        cwd=root, check=True,
    )
    subprocess.run(["python3", "scripts/synthesize_core.py", profile], cwd=root, check=True)

for component, dependencies in (
    ("dma_inbound", ()), ("dma_service_split", ()), ("dma_geometry", ()),
    ("dma_read_window", ()), ("dma_write_progress", ()), ("dma_list_cursor", ()),
    ("dma_list_geometry", ("dma_list_target",)),
    ("dma_lists", ("dma_list_cursor", "dma_list_target")),
    ("dma_copy_geometry", ("dma_list_target",)),
    ("ifetch_geometry", ("dma_list_target",)), ("ifetch_split", ()), ("ifetch_load_guard", ()),
    ("ifetch_append_guard", ()),
    ("dma_staging_slots", ("dma_two_tags", "dma_inbound", "dma_write_progress", "dma_lists",
                           "dma_list_cursor", "dma_list_target")),
):
    bench = f"build/{component}-unit.vvp"
    parameters = ["-Ptb_dma_inbound.LOCAL_BYTES=524288"] if component == "dma_inbound" else []
    module_sources = [] if component == "dma_staging_slots" else [f"rtl/strata_{component}.sv"]
    subprocess.run(["iverilog", "-g2012", "-s", f"tb_{component}", "-o", bench,
                    *parameters, *module_sources,
                    *(f"rtl/strata_{dependency}.sv" for dependency in dependencies),
                    f"rtl/tb_{component}.sv"], cwd=root, check=True)
    subprocess.run(["vvp", bench], cwd=root, check=True)

cache_dma_dependencies = [
    f"rtl/strata_{name}.sv"
    for name in ("dma_inbound", "dma_lists", "dma_list_cursor", "dma_list_target", "dma_write_progress")
]
for component, parameters in (
    ("sc_geometry", []),
    ("sc_config", []),
    ("sc_ways", []),
    ("sc_tag_bank", []),
    ("sc_directory", []),
    ("sc_order_state", ["-Ptb_sc_order_state.SET_BITS=11"]),
    ("sc_reservations", ["-Ptb_sc_reservations.SET_BITS=11"]),
    ("sc_lookup", []),
    ("sc_writeback", []),
    ("sc_transaction", ["-Ptb_sc_transaction.ENTRIES=2048"]),
    ("dma_cache_tags", ["-Ptb_dma_cache_tags.CACHE_ENTRIES=2048"]),
):
    bench = f"build/{component}-unit.vvp"
    subprocess.run(
        ["iverilog", "-g2012", "-Irtl", "-s", f"tb_{component}", "-o", bench,
         *parameters, *cache_rtl, *cache_dma_dependencies, f"rtl/tb_{component}.sv"],
        cwd=root, check=True,
    )
    subprocess.run(["vvp", bench], cwd=root, check=True)

subprocess.run(
    ["python3", "scripts/generate_rtl_exp2.py", "--check",
     "--audit", "build/v1-rtl-exp2-domain-report.json"], cwd=root, check=True,
)

if sys.argv[1:] == ["--native-frontends"]:
    subprocess.run(["python3", "scripts/test_v1_native_frontends.py"], cwd=root, check=True)
    subprocess.run(["python3", "scripts/test_v1_loop_opt.py"], cwd=root, check=True)
