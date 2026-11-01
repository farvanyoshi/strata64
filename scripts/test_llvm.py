#!/usr/bin/env python3
"""Typed LLVM backend semantic and rejection tests against independent oracles."""
from pathlib import Path
import json, subprocess
root=Path(__file__).resolve().parents[1]
def cmd(*args,ok=True):
    p=subprocess.run(args,cwd=root,text=True,capture_output=True)
    if ok and p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p
(root/'build').mkdir(exist_ok=True)
cmd('cargo','build','--offline')
if not (root/'build/strata-llc').exists():cmd('python3','scripts/build_llvm.py')
positive=0
cases=[
 ('memory',(root/'examples/memory_kernel.c').read_text(),[(128,n) for n in [0,1,2,10]],lambda base,n:(sum(i*7+3 for i in range(n))+(sum(i*7+3 for i in range(n))>>3))),
 ('narrow','''#include <stdint.h>
 uint64_t kernel(uint64_t a,uint64_t b){volatile int16_t x=(int16_t)a; volatile uint32_t y=(uint32_t)b; return (uint64_t)((int64_t)x + (int64_t)y);}
 ''',[(0,0),(65535,0),(32768,0),(65535,0xffffffff),(32767,123)],lambda a,b:((a&65535)-(65536 if a&32768 else 0)+(b&0xffffffff))&((1<<64)-1)),
 ('globals','''#include <stdint.h>
 static volatile const uint32_t table[4]={1,0xffffffff,17,123};
 uint64_t kernel(uint64_t a,uint64_t b){return table[a&3]+(uint64_t)b;}
 ''',[(i,7) for i in range(4)],lambda a,b:[1,0xffffffff,17,123][a&3]+b),
 ('move','''#include <stdint.h>
 uint64_t kernel(uint64_t base,uint64_t n){uint8_t *p=(uint8_t*)(uintptr_t)base;for(uint64_t i=0;i<16;i++)p[i]=(uint8_t)(i*3+1);__builtin_memmove(p+2,p,n);uint64_t s=0;for(uint64_t i=0;i<16;i++)s+=p[i];return s;}
 ''',[(128,n) for n in [0,1,8,12]],lambda a,n:sum(([i*3+1 for i in range(16)][:2]+[i*3+1 for i in range(n)]+[i*3+1 for i in range(16)][2+n:]))),
]
for name,source,inputs,oracle in cases:
    (root/f'build/typed-{name}.c').write_text(source)
    cmd('target/debug/strata','compile-llvm',f'build/typed-{name}.c','kernel',f'build/typed-{name}.elf','--profile','rtl-scalar-core-test')
    for args in inputs:
        for engine in ['run','interpret']:
            out=cmd('target/debug/strata',engine,f'build/typed-{name}.elf','--arg',str(args[0]),'--arg',str(args[1])).stdout
            actual=int(out.split('r8=')[1].split()[0]);assert actual==oracle(*args),(name,engine,args,actual,oracle(*args));positive+=1
# More than the old bridge's register limit: every volatile load remains live.
ir='define i64 @kernel(ptr %p) {\nentry:\n'+''.join(f'%v{i} = load volatile i64, ptr %p, align 8\n' for i in range(80))
ir+='%s1 = add i64 %v0, %v1\n'+''.join(f'%s{i} = add i64 %s{i-1}, %v{i}\n' for i in range(2,80))+'ret i64 %s79\n}\n'
(root/'build/typed-pressure.ll').write_text(ir)
cmd('target/debug/strata','compile-llvm','build/typed-pressure.ll','kernel','build/typed-pressure.elf','--profile','rtl-scalar-core')
assembly='{ movi r1 = 128 ; movi r2 = 7 }\n{ st.lsd [r1] = r2 }\n{ movi r8 = 128 }\n'+(root/'build/typed-pressure.s').read_text()
(root/'build/typed-pressure-boot.s').write_text(assembly);cmd('target/debug/strata','asm','build/typed-pressure-boot.s','build/typed-pressure-boot.elf','--profile','rtl-scalar-core')
for engine in ['run','interpret']:
    out=cmd('target/debug/strata',engine,'build/typed-pressure-boot.elf').stdout;assert out.startswith('r8=560 '),out;positive+=1
bad=[
 ('division','define i64 @kernel(i64 %a,i64 %b){\n %r=udiv i64 %a,%b\n ret i64 %r\n}\n'),
 ('atomic','define i64 @kernel(ptr %p){\n %r=load atomic i64,ptr %p acquire,align 8\n ret i64 %r\n}\n'),
 ('dynamic','define i64 @kernel(i64 %n){\n %p=alloca i8,i64 %n\n %r=ptrtoint ptr %p to i64\n ret i64 %r\n}\n'),
 ('recursive','define i64 @kernel(i64 %a){\n %r=call i64 @kernel(i64 %a)\n ret i64 %r\n}\n'),
 ('external','declare i64 @missing(i64)\ndefine i64 @kernel(i64 %a){\n %r=call i64 @missing(i64 %a)\n ret i64 %r\n}\n'),
 ('layout','target datalayout="E-p:64:64"\ndefine i64 @kernel(i64 %a){\n ret i64 %a\n}\n'),
 ('vector','define <2 x i64> @kernel(<2 x i64> %a){\n ret <2 x i64> %a\n}\n'),
 ('invalid','define i64 @kernel(){\n ret i32 7\n}\n')
]
for name,text in bad:
    (root/'build/typed-bad.ll').write_text(text);out=root/'build/typed-bad.s';out.unlink(missing_ok=True)
    p=cmd('build/strata-llc','build/typed-bad.ll','kernel','build/typed-bad.s','1024',ok=False)
    assert p.returncode!=0 and not out.exists(),(name,p.stdout,p.stderr)
report={'positive_comparisons':positive,'rejections':len(bad),'result':'pass','backend_version':cmd('build/strata-llc','--version').stdout.strip()}
(root/'build/llvm-test-report.json').write_text(json.dumps(report,indent=2)+'\n')
print(f'PASS: LLVM TargetMachine, {positive} oracle comparisons and {len(bad)} rejection cases')
