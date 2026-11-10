#!/usr/bin/env python3
"""Compile a C++ standard-library consumer under default and private LLVM roots."""
from pathlib import Path
import os,subprocess,tempfile
from build_llvm import include_arguments
source='#include <cstdlib>\n#include <iterator>\n#include <string>\nint main(){return std::abs(-1)-1;}\n'
with tempfile.TemporaryDirectory() as directory:
    custom=Path(directory)
    (custom/'strata-private-llvm-probe.h').write_text('#define STRATA_PRIVATE_HEADER 1\n')
    for include in [Path('/usr/include'),custom]:
        text=source if include!=custom else '#include <strata-private-llvm-probe.h>\n'+source
        subprocess.run([os.environ.get('CXX','clang++'),'-std=c++17','-x','c++','-fsyntax-only',*include_arguments(include),'-'],input=text,text=True,check=True)
print('LLVM C++ header-order regression: default and private include roots compile')
