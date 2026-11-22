#!/usr/bin/env python3
"""Build the offline Rust core sysroot for STRATA's freestanding IR frontend."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "runtime/targets/strata64-v1.json"
CRATES = ("core", "compiler_builtins")


def rustc(*args):
    return subprocess.check_output(["rustc", *args], text=True).strip()


def build():
    library = Path(rustc("--print", "sysroot")) / "lib/rustlib/src/rust/library"
    if not (library / "core/src/lib.rs").is_file() or not (library / "vendor").is_dir():
        raise SystemExit("install the matching Rust rust-src component with vendored library sources")
    build_dir = ROOT / "build"
    build_dir.mkdir(exist_ok=True)
    target_bytes = TARGET.read_bytes()
    identity = hashlib.sha256(target_bytes + rustc("-vV").encode() + Path(__file__).read_bytes())
    for path in sorted(library.rglob("*")):
        if path.is_file():
            identity.update(str(path.relative_to(library)).encode() + b"\0")
            identity.update(hashlib.sha256(path.read_bytes()).digest())
    identity = identity.hexdigest()
    destination = build_dir / f"v1-rust-sysroot-{identity}"
    installed_lib = Path("lib/rustlib") / TARGET.stem / "lib"
    if not destination.is_dir():
        with tempfile.TemporaryDirectory(prefix="v1-sysroot-", dir=build_dir) as temporary:
            work = Path(temporary)
            (work / "src").mkdir()
            (work / "src/lib.rs").write_text("#![no_std]\n")
            (work / "Cargo.toml").write_text(
                '[package]\nname = "strata_v1_sysroot_seed"\nversion = "0.0.0"\n'
                'edition = "2024"\n\n[workspace]\n'
            )
            target_dir = work / "artifacts"
            subprocess.run(
                ["cargo", "-Zjson-target-spec", "-Zbuild-std=core", "build", "--offline",
                 "--target", str(TARGET), "--target-dir", str(target_dir), "--lib", "--release",
                 "--config", 'source.crates-io.replace-with="rust-src-vendor"',
                 "--config", f"source.rust-src-vendor.directory={json.dumps(str(library / 'vendor'))}"],
                cwd=work, env={**os.environ, "RUSTC_BOOTSTRAP": "1"}, check=True,
            )
            staged = work / "sysroot"
            (staged / installed_lib).mkdir(parents=True)
            for crate in CRATES:
                [artifact] = (target_dir / TARGET.stem / "release/deps").glob(f"lib{crate}-*.rlib")
                shutil.copyfile(artifact, staged / installed_lib / artifact.name)
            (staged / TARGET.name).write_bytes(target_bytes)
            try:
                staged.rename(destination)
            except OSError:
                if not destination.is_dir():
                    raise
    with tempfile.TemporaryDirectory(prefix="v1-sysroot-link-", dir=build_dir) as temporary:
        link = Path(temporary) / "sysroot"
        link.symlink_to(destination.name)
        link.replace(build_dir / "v1-rust-sysroot")
    print("V1 freestanding Rust IR sysroot ready")


if __name__ == "__main__":
    build()
