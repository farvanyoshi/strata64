#!/usr/bin/env python3
"""Run compiled affine matrix tiles with two incoming DMA buffers."""
from pathlib import Path
import os
import tempfile

from test_v1_control import BUILD, ROOT, STRATA, call


def main():
    with tempfile.TemporaryDirectory(dir=BUILD) as temporary:
        work = Path(temporary)
        for suffix in ("c", "rs"):
            call(STRATA, "compile-v1", ROOT / "examples/v1-dma-matrix" / f"matrix.{suffix}",
                 "entry", work / f"dma_matrix-{suffix}.elf", "--regalloc", "global",
                 "--control-flow", "counted", "--v1-backend", "machine")
        result = call(
            "cargo", "test", "--offline", "--test", "v1_workloads", "--",
            "--ignored", "--nocapture", "compiled_dma_matrix",
            env={**os.environ, "STRATA_V1_WORKLOAD_DIR": str(work)},
        )
        assert result.stdout.count("COMPILED_WORKLOAD dma_matrix-") == 4
        print("V1 DMA matrix: empty and double-buffered runs passed in C and Rust")


if __name__ == "__main__":
    main()
