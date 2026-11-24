#!/usr/bin/env python3
"""Build against installed LLVM 22, or headers privately extracted under build/deps.
No downloads or system package modifications are performed by this script.
"""
from pathlib import Path
import hashlib,json,os,subprocess
from build_v1_machine import generate as generate_machine
def include_arguments(include):
    # Preserve the C++ standard library's include_next search for C headers.
    return [] if include.resolve()==Path('/usr/include') else ['-isystem',str(include)]

def main():
    root=Path(__file__).resolve().parents[1]
    candidates=[Path(os.environ.get('LLVM_INCLUDE_DIR','/nonexistent')),Path('/usr/include'),Path('/usr/lib64/llvm22/include'),root/'build/deps/sysroot/usr/include']
    include=next((p for p in candidates if (p/'llvm/Target/TargetMachine.h').exists()),None)
    if include is None:raise SystemExit('LLVM 22 development headers required: install llvm-devel or set LLVM_INCLUDE_DIR. No automatic downloads.')
    build=root/'build'
    build.mkdir(exist_ok=True)
    catalog=(root/'isa/v1/isa.json').read_bytes()
    instructions=json.loads(catalog)['instructions']
    generate_machine(build,include,instructions)
    names=',\n'.join(json.dumps(row['name']) for row in instructions)
    classes=','.join(str(row['cls']) for row in instructions)
    identity=','.join(str(byte) for byte in hashlib.sha256(catalog).digest())
    profile=json.loads((root/'isa/v1/reference-profile.json').read_text())
    (build/'v1-mc-catalog.h').write_text(
        f'static constexpr llvm::StringRef V1MCNames[] = {{\n{names}\n}};\n'
        f'static constexpr unsigned V1MCClasses[] = {{{classes}}};\n'
        f'static constexpr unsigned V1MCCatalogHash[] = {{{identity}}};\n'
        f'static constexpr uint64_t V1ReferenceDramBytes = {profile["dram_bytes"]};\n'
    )
    # Do not promote the default C system root ahead of libstdc++: its
    # include_next <stdlib.h> must still find the later default C include path.
    include_flags=include_arguments(include)
    command=[os.environ.get('CXX','clang++'),'-std=c++17','-O1','-g','-fno-rtti','-Wall','-Wextra','-Werror','-Wno-unused-parameter',*include_flags,'-I',str(build),str(root/'backend/strata-llc.cpp'),'-L'+os.environ.get('LLVM_LIB_DIR','/usr/lib64/llvm22/lib64'),'-lLLVM-22','-o',str(root/'build/strata-llc')]
    subprocess.run(command,cwd=root,check=True)
    subprocess.run([str(root/'build/strata-llc'),'--version'],check=True)

if __name__=='__main__':main()
