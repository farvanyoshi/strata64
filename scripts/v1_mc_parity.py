"""Exercise the opt-in V1 emission paths with the same inputs as each V1 compiler fixture."""
from pathlib import Path
import subprocess


def check_emission(arguments, root):
    args = list(arguments)
    output_index = {"compile-v1": 4, "compile-units-v1": 3}[args[1]]
    expected = Path(args[output_index])
    for backend in ("mc", "machine"):
        alternative = expected.with_suffix(f".{backend}.elf")
        args[output_index] = alternative
        result = subprocess.run(
            [*args, "--v1-backend", backend], cwd=root, capture_output=True, text=True
        )
        assert result.returncode == 0, (args, result.stdout, result.stderr)
        assert expected.read_bytes() == alternative.read_bytes(), (
            f"{backend} bytes differ for {args}"
        )
        alternative.unlink()
