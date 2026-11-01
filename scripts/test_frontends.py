#!/usr/bin/env python3
"""Actual installed C/Rust frontend output and an independent integer oracle."""
from pathlib import Path
import random, subprocess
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
