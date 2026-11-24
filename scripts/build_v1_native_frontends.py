#!/usr/bin/env python3
"""Build pinned native STRATA LLVM-IR frontends from local source archives."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "build/native-frontends"
PATCHES = ROOT / "toolchains/native"
TRIPLE = "strata64-unknown-none"
LLVM_SOURCE = "llvm-project-22.1.8.src"
RUST_SOURCE = "rustc-1.98.1-src"
SOURCES = {
    LLVM_SOURCE: "922f1817a0df7b1489272d18134ee0087a8b068828f87ac63b9861b1a9965888",
    RUST_SOURCE: "be1816e7f6c40abb90245ad6e024bed2a7e88d7dda4561e4d5470207df616b9f",
}


def run(args, **options):
    return subprocess.run(args, check=True, **options)


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def prepare_tree(name, archive, patch):
    if not archive.is_file() or digest(archive) != SOURCES[name]:
        raise SystemExit(f"missing or mismatched pinned archive {archive}; see docs/v1-native-frontends.md")
    destination = BUILD / "upstream" / name
    if destination.exists():
        # Resuming an incremental build requires the exact current overlay.
        run(["patch", "--batch", "--force", "--fuzz=0", "-p1", "--reverse", "--dry-run",
             "-i", patch], cwd=destination)
    else:
        with tempfile.TemporaryDirectory(dir=destination.parent) as directory:
            run(["tar", "--extract", "--file", archive, "--no-same-owner", "--directory", directory])
            extracted = Path(directory) / name
            run(["patch", "--batch", "--forward", "--fuzz=0", "-p1", "-i", patch], cwd=extracted)
            extracted.rename(destination)
    return destination


def publish_link(link, target):
    target = target.resolve(strict=True)
    link.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=link.parent) as directory:
        pending = Path(directory) / link.name
        pending.symlink_to(target)
        pending.replace(link)


def build_llvm(tree, jobs):
    output = tree.parent / "llvm-build"
    run([
        "cmake", "-S", tree / "llvm", "-B", output, "-G", "Ninja",
        "-DCMAKE_BUILD_TYPE=Release",
        "-DCMAKE_C_COMPILER=clang", "-DCMAKE_CXX_COMPILER=clang++",
        "-DCMAKE_C_FLAGS_RELEASE=-O1 -DNDEBUG",
        "-DCMAKE_CXX_FLAGS_RELEASE=-O1 -DNDEBUG",
        "-DLLVM_USE_LINKER=lld",
        "-DLLVM_ENABLE_PROJECTS=clang",
        "-DLLVM_TARGETS_TO_BUILD=X86",
        "-DLLVM_EXPERIMENTAL_TARGETS_TO_BUILD=Strata64",
        "-DLLVM_BUILD_LLVM_DYLIB=ON", "-DLLVM_LINK_LLVM_DYLIB=ON",
        "-DLLVM_INCLUDE_TESTS=OFF", "-DCLANG_INCLUDE_TESTS=OFF",
        "-DLLVM_INCLUDE_BENCHMARKS=OFF", "-DLLVM_INCLUDE_EXAMPLES=OFF",
        "-DLLVM_ENABLE_BINDINGS=OFF",
    ])
    run(["cmake", "--build", output, "--parallel", str(jobs), "--target",
         "clang", "clang-resource-headers", "llvm-config", "llvm-dis"])
    publish_link(BUILD / "bin/clang", output / "bin/clang")
    return output


def build_rust(tree, llvm, jobs):
    rustup = shutil.which("rustup")
    if rustup:
        rustc = subprocess.check_output([rustup, "which", "rustc"], text=True).strip()
        cargo = subprocess.check_output([rustup, "which", "cargo"], text=True).strip()
    else:
        rustc = shutil.which("rustc")
        cargo = shutil.which("cargo")
    if not rustc or not cargo:
        raise SystemExit("a host Rust compiler and Cargo are required to bootstrap rustc")
    version = subprocess.check_output([rustc, "-vV"], text=True).splitlines()
    host = next(line.removeprefix("host: ") for line in version if line.startswith("host: "))
    if host != "x86_64-unknown-linux-gnu":
        raise SystemExit("the pinned native frontend build requires an x86_64 Linux host")
    llvm_config = llvm / "bin/llvm-config"
    libdir = Path(subprocess.check_output([llvm_config, "--libdir"], text=True).strip())
    library = (libdir / "libLLVM.so").resolve(strict=True)
    # LLVM's CMake install creates this link, but llvm-config also expects it in
    # the development tree when rustc asks for the shared library.
    publish_link(libdir / "libLLVM-22.so", library)
    output = tree.parent / "rust-build"
    config = tree.parent / "rust-bootstrap.toml"
    config.write_text(
        'change-id = "ignore"\n'
        '[build]\n'
        f'rustc = {json.dumps(rustc)}\ncargo = {json.dumps(cargo)}\n'
        f'build-dir = {json.dumps(str(output))}\njobs = {jobs}\n'
        'vendor = true\ndocs = false\nsubmodules = false\n'
        '[llvm]\nlink-shared = true\n'
        '[rust]\nchannel = "dev"\ndownload-rustc = false\ncodegen-tests = false\nllvm-tools = false\n'
        'debug-assertions = false\noptimize = 1\ndebuginfo-level = 0\n'
        f'[target.{host}]\nllvm-config = {json.dumps(str(llvm_config))}\n'
    )
    library_path = [str(libdir)]
    if os.environ.get("LD_LIBRARY_PATH"):
        library_path.append(os.environ["LD_LIBRARY_PATH"])
    run(["python3", "x.py", "--config", config, "build", "--stage", "1", "compiler/rustc"],
        cwd=tree, env={**os.environ, "CARGO_NET_OFFLINE": "true",
                       "LD_LIBRARY_PATH": os.pathsep.join(library_path)})
    compiler = output / host / "stage1/bin/rustc"
    # Bootstrap treats LLVM supplied via llvm-config as a system library and
    # omits it from the sysroot. Put the private DSO on rustc's own runtime path.
    publish_link(compiler.parent.parent / "lib" / library.name, library)
    build_metadata_sysroot(tree, compiler)
    publish_link(BUILD / "bin/rustc", compiler)


def build_metadata_sysroot(tree, compiler):
    """Install decision/type metadata and MIR for source-to-IR no_std builds."""
    with tempfile.TemporaryDirectory(dir=BUILD) as directory:
        staged = Path(directory) / "sysroot"
        libraries = staged / "lib/rustlib" / TRIPLE / "lib"
        libraries.mkdir(parents=True)
        common = [
            compiler, "--target", TRIPLE, "--edition=2024", "--crate-type=rlib",
            "--emit=metadata", "-Cpanic=abort", "-Copt-level=3",
            "-Zforce-unstable-if-unmarked", "-Zalways-encode-mir",
        ]
        core = libraries / "libcore.rmeta"
        run([*common, "--crate-name", "core", "-o", core, tree / "library/core/src/lib.rs"])
        builtins = libraries / "libcompiler_builtins.rmeta"
        run([
            *common, "--crate-name", "compiler_builtins", "--extern", f"core={core}",
            "--cfg", 'feature="compiler-builtins"', "--cfg", 'feature="unmangled-names"',
            "-o", builtins, tree / "library/compiler-builtins/compiler-builtins/src/lib.rs",
        ])
        identity = hashlib.sha256((digest(core) + digest(builtins)).encode()).hexdigest()
        destination = BUILD / f"rust-sysroot-{identity}"
        try:
            staged.rename(destination)
        except OSError:
            if not destination.is_dir():
                raise
        publish_link(BUILD / "rust-sysroot", destination)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--llvm-archive", type=Path,
                        default=BUILD / "upstream" / f"{LLVM_SOURCE}.tar.xz")
    parser.add_argument("--rust-archive", type=Path,
                        default=BUILD / "upstream" / f"{RUST_SOURCE}.tar.xz")
    parser.add_argument("--clang-only", action="store_true")
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 1, 8))
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    (BUILD / "upstream").mkdir(parents=True, exist_ok=True)
    llvm_tree = prepare_tree(LLVM_SOURCE, args.llvm_archive.resolve(), PATCHES / "llvm-22.1.8.patch")
    llvm = build_llvm(llvm_tree, args.jobs)
    if not args.clang_only:
        rust_tree = prepare_tree(RUST_SOURCE, args.rust_archive.resolve(), PATCHES / "rust-1.98.1.patch")
        build_rust(rust_tree, llvm, args.jobs)


if __name__ == "__main__":
    main()
