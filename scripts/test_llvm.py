#!/usr/bin/env python3
"""Typed LLVM backend semantic and rejection tests against independent oracles."""
from pathlib import Path
from baseline import command as baseline_command
import json, subprocess
root=Path(__file__).resolve().parents[1]
def cmd(*args,ok=True):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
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
cases.append(('packed','''#include <stdint.h>
struct __attribute__((packed)) S { uint8_t a; uint32_t b; };
uint64_t kernel(uint64_t base,uint64_t value){volatile struct S *p=(volatile struct S*)(uintptr_t)base;p->a=3;p->b=(uint32_t)value;return (uint64_t)p->b+p->a;}
''',[(128,0),(128,0xffffffff),(128,0x81234567)],lambda a,b:(b&0xffffffff)+3))

forward_source=next(c[1] for c in cases if c[0]=='move').replace('__builtin_memmove(p+2,p,n)','__builtin_memmove(p,p+2,n)')
def forward_oracle(a,n):
    data=bytearray(k*3+1 for k in range(16));data[:n]=data[2:2+n];return sum(data)
cases.append(('forward',forward_source,[(128,n) for n in [0,1,8,12]],forward_oracle))
cases.append(('copy','''#include <stdint.h>
uint64_t kernel(uint64_t base,uint64_t n){uint8_t *p=(uint8_t*)(uintptr_t)base;__builtin_memset(p+32,5,16);__builtin_memcpy(p,p+32,n);uint64_t s=0;for(uint64_t i=0;i<n;i++)s+=p[i];return s;}
''',[(128,n) for n in [0,1,8,16]],lambda a,n:n*5))

for name,source,inputs,oracle in cases:
    (root/f'build/typed-{name}.c').write_text(source)
    cmd('target/debug/strata','compile-llvm',f'build/typed-{name}.c','kernel',f'build/typed-{name}.elf','--profile','rtl-scalar-core-test')
    for args in inputs:
        for engine in ['run','interpret']:
            out=cmd('target/debug/strata',engine,f'build/typed-{name}.elf','--arg',str(args[0]),'--arg',str(args[1]),'--dump-local','build/typed-observed.bin').stdout
            actual=int(out.split('r8=')[1].split()[0]);assert actual==oracle(*args),(name,engine,args,actual,oracle(*args));positive+=1
            data=(root/'build/typed-observed.bin').read_bytes()
            if name=='memory':assert data[args[0]:args[0]+args[1]*8]==b''.join((k*7+3).to_bytes(8,'little') for k in range(args[1]))
            if name=='packed':assert data[args[0]:args[0]+5]==bytes([3])+(args[1]&0xffffffff).to_bytes(4,'little')
            if name=='copy':assert data[args[0]:args[0]+args[1]]==bytes([5])*args[1] and data[args[0]+32:args[0]+48]==bytes([5])*16
            if name=='forward':
                original=bytearray(k*3+1 for k in range(16));original[:args[1]]=original[2:2+args[1]]
                assert data[args[0]:args[0]+16]==original
            if name=='move':
                original=bytearray(k*3+1 for k in range(16));original[2:2+args[1]]=original[:args[1]]
                assert data[args[0]:args[0]+16]==original

# More than the old bridge's register limit: every volatile load remains live.
ir='define i64 @kernel(ptr %p) {\nentry:\n'+''.join(f'%v{i} = load volatile i64, ptr %p, align 8\n' for i in range(80))
ir+='%s1 = add i64 %v0, %v1\n'+''.join(f'%s{i} = add i64 %s{i-1}, %v{i}\n' for i in range(2,80))+'ret i64 %s79\n}\n'
(root/'build/typed-pressure.ll').write_text(ir)
cmd('target/debug/strata','compile-llvm','build/typed-pressure.ll','kernel','build/typed-pressure.elf','--profile','rtl-scalar-core')
assembly='{ movi r1 = 128 ; movi r2 = 7 }\n{ st.lsd [r1] = r2 }\n{ movi r8 = 128 }\n'+(root/'build/typed-pressure.s').read_text()
(root/'build/typed-pressure-boot.s').write_text(assembly);cmd('target/debug/strata','asm','build/typed-pressure-boot.s','build/typed-pressure-boot.elf','--profile','rtl-scalar-core')
for engine in ['run','interpret']:
    out=cmd('target/debug/strata',engine,'build/typed-pressure-boot.elf').stdout;assert out.startswith('r8=560 '),out;positive+=1
for name in ['arena_kernel.c','memory_kernel.rs']:
    cmd('target/debug/strata','compile-llvm','examples/'+name,'kernel','build/typed-runtime.elf','--profile','rtl-scalar-core')
    inputs=[(0,8),(1,1),(16,8),(32,32),(16,3),(524288,8)] if name.endswith('.c') else [(128,0),(128,1),(128,10)]
    for a,b in inputs:
        expected=(a*7 if a>0 and a<100 and b in [1,8,32] else 0) if name.endswith('.c') else sum(i*7+3 for i in range(b))
        for engine in ['run','interpret']:
            out=cmd('target/debug/strata',engine,'build/typed-runtime.elf','--arg',str(a),'--arg',str(b)).stdout
            assert int(out.split('r8=')[1].split()[0])==expected,(name,a,b,out,expected);positive+=1

bad=[
 ('floating','define double @kernel(double %a,double %b){\n %r=fdiv double %a,%b\n ret double %r\n}\n'),
 ('atomic','define i64 @kernel(ptr %p){\n %r=load atomic i64,ptr %p acquire,align 8\n ret i64 %r\n}\n'),
 ('dynamic','define i64 @kernel(i64 %n){\n %p=alloca i8,i64 %n\n %r=ptrtoint ptr %p to i64\n ret i64 %r\n}\n'),
 ('recursive','define i64 @kernel(i64 %a){\n %r=call i64 @kernel(i64 %a)\n ret i64 %r\n}\n'),
 ('external','declare i64 @missing(i64)\ndefine i64 @kernel(i64 %a){\n %r=call i64 @missing(i64 %a)\n ret i64 %r\n}\n'),
 ('layout','target datalayout="E-p:64:64"\ndefine i64 @kernel(i64 %a){\n ret i64 %a\n}\n'),
 ('vector','define <2 x i64> @kernel(<2 x i64> %a){\n ret <2 x i64> %a\n}\n'),
 ('invalid','define i64 @kernel(){\n ret i32 7\n}\n')
]
bad += [
 ('huge_frame','define i64 @kernel(){\n %p=alloca [4096 x i8]\n %r=ptrtoint ptr %p to i64\n ret i64 %r\n}\n'),
 ('byval','define i64 @kernel(ptr byval(i64) %p){\n %r=load i64,ptr %p\n ret i64 %r\n}\n'),
 ('indirect','define i64 @kernel(ptr %fn,i64 %a){\n %r=call i64 %fn(i64 %a)\n ret i64 %r\n}\n'),
 ('abi_layout','target datalayout="e-p:64:64-i64:32"\ndefine i64 @kernel(ptr %p){\n %r=load i64,ptr %p,align 4\n ret i64 %r\n}\n'),
 ('layout_query_signature','declare i32 @__strata_frame_base()\ndefine i64 @kernel(){\n %a=call i32 @__strata_frame_base()\n %r=zext i32 %a to i64\n ret i64 %r\n}\n')
]

for name,text in bad:
    (root/'build/typed-bad.ll').write_text(text);out=root/'build/typed-bad.s';out.unlink(missing_ok=True)
    p=cmd('build/strata-llc','build/typed-bad.ll','kernel','build/typed-bad.s','1024',ok=False)
    assert p.returncode!=0 and not out.exists(),(name,p.stdout,p.stderr)
report={'positive_comparisons':positive,'rejections':len(bad),'result':'pass','backend_version':cmd('build/strata-llc','--version').stdout.strip()}
(root/'build/llvm-test-report.json').write_text(json.dumps(report,indent=2)+'\n')
print(f'PASS: LLVM TargetMachine, {positive} oracle comparisons and {len(bad)} rejection cases')
