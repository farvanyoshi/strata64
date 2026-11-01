#!/usr/bin/env python3
"""Build against installed LLVM 22, or headers privately extracted under build/deps.
No downloads or system package modifications are performed by this script.
"""
from pathlib import Path
import os,subprocess
root=Path(__file__).resolve().parents[1]
candidates=[Path(os.environ.get('LLVM_INCLUDE_DIR','/nonexistent')),Path('/usr/include'),Path('/usr/lib64/llvm22/include'),root/'build/deps/sysroot/usr/include']
include=next((p for p in candidates if (p/'llvm/Target/TargetMachine.h').exists()),None)
if include is None:raise SystemExit('LLVM 22 development headers required: install llvm-devel or set LLVM_INCLUDE_DIR. No automatic downloads.')
(root/'build').mkdir(exist_ok=True)
command=[os.environ.get('CXX','clang++'),'-std=c++17','-O1','-g','-fno-rtti','-Wall','-Wextra','-Werror','-Wno-unused-parameter','-isystem',str(include),str(root/'backend/strata-llc.cpp'),'-L'+os.environ.get('LLVM_LIB_DIR','/usr/lib64/llvm22/lib64'),'-lLLVM-22','-o',str(root/'build/strata-llc')]
subprocess.run(command,cwd=root,check=True)
subprocess.run([str(root/'build/strata-llc'),'--version'],check=True)
