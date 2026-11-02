#!/usr/bin/env python3
"""Direct-call ABI oracle tests: frames, live values, pointers and recursion."""
from pathlib import Path
from baseline import command as baseline_command
import json,subprocess
root=Path(__file__).resolve().parents[1]
def cmd(*args,ok=True):
 p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
 if ok and p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
 return p
cmd('cargo','build','--offline')
(root/'build').mkdir(exist_ok=True)
fixtures={
'nested':'''#include <stdint.h>
__attribute__((noinline)) uint64_t leaf(uint64_t a,uint64_t b){return a*7+b;}
__attribute__((noinline)) uint64_t mid(uint64_t a,uint64_t b){uint64_t x=leaf(a,b);return x+leaf(b,a);}
uint64_t kernel(uint64_t a,uint64_t b){uint64_t live=(a^b)+11;uint64_t x=mid(a,b);return live+x+mid(b,a);}
''',
'pointer':'''#include <stdint.h>
__attribute__((noinline)) uint64_t bump(volatile uint64_t *p,uint64_t v){*p+=v;return *p;}
uint64_t kernel(uint64_t a,uint64_t b){volatile uint64_t local=a;uint64_t first=bump(&local,b);uint64_t second=bump(&local,first);return local+second;}
''',
'eight':'''#include <stdint.h>
__attribute__((noinline)) uint64_t f(uint64_t a,uint64_t b,uint64_t c,uint64_t d,uint64_t e,uint64_t f,uint64_t g,uint64_t h){return a+2*b+3*c+4*d+5*e+6*f+7*g+8*h;}
uint64_t kernel(uint64_t a,uint64_t b){return f(a,b,3,4,5,6,7,8)+f(b,a,8,7,6,5,4,3);}
''',
'heap':'''#include "../runtime/strata.h"
__attribute__((noinline)) uint64_t helper(uint8_t *p,uint64_t n){volatile uint64_t pad[8];for(uint64_t i=0;i<8;i++)pad[i]=i;uint64_t s=0;for(uint64_t i=0;i<n;i++)s+=p[i];return s+pad[7];}
uint64_t kernel(uint64_t n,uint64_t unused){strata_arena a;if(!strata_arena_init(&a,__strata_global_end(),__strata_frame_base()))return 999;uint8_t*p=strata_alloc(&a,n,8);if(!p)return 0;strata_memset(p,9,n);return helper(p,n);}
'''}
# Relative include in build/heap.c resolves to project/runtime.
inputs={'nested':[(0,0),(6,7),(19,23)],'pointer':[(0,1),(3,7),(100,17)],'eight':[(0,0),(6,7)],'heap':[(0,0),(16,0),(40,0)]}
fixtures.update({
 'narrow':'''#include <stdint.h>
__attribute__((noinline)) int32_t f(int16_t a,int32_t b){return (int32_t)a+b;}
uint64_t kernel(uint64_t a,uint64_t b){return (uint64_t)(int64_t)f((int16_t)a,(int32_t)b);}
''',
 'pointer_result':'''#include <stdint.h>
__attribute__((noinline)) uint8_t *f(uint8_t *p,uint64_t n){return p+n;}
uint64_t kernel(uint64_t base,uint64_t n){uint8_t*p=(uint8_t*)(uintptr_t)base;*f(p,n)=7;return p[n];}
''',
 'zero_args':'''#include <stdint.h>
__attribute__((noinline)) uint64_t f(void){static volatile uint64_t counter;return ++counter;}
uint64_t kernel(uint64_t a,uint64_t b){return f()+f();}
'''})
inputs.update({'narrow':[(65535,7),(32768,0),(65535,0)],'pointer_result':[(128,0),(128,7)],'zero_args':[(0,0)]})

fixtures['void_result']='''#include <stdint.h>
__attribute__((noinline)) void f(volatile uint64_t *p,uint64_t value){*p=value;}
uint64_t kernel(uint64_t a,uint64_t b){volatile uint64_t local=a;f(&local,b);return local;}
'''
inputs['void_result']=[(3,7)]

def oracle(name,a,b):
 if name=='nested':return ((a^b)+11+16*(a+b))&((1<<64)-1)
 if name=='pointer':return 4*(a+b)
 if name=='eight':return 3*(a+b)+sum(k*k for k in range(3,9))+sum(k*(11-k) for k in range(3,9))
 if name=='heap':return 9*a+7 if a else 0
 if name=='narrow':return (((a&65535)-(65536 if a&32768 else 0))+b)&((1<<64)-1)
 if name=='pointer_result':return 7
 if name=='zero_args':return 3
 if name=='void_result':return b
comparisons=0
for name,source in fixtures.items():
 (root/f'build/calls-{name}.c').write_text(source)
 cmd('target/debug/strata','compile-calls',f'build/calls-{name}.c','kernel',f'build/calls-{name}.elf','--profile','rtl-scalar-core')
 text=(root/f'build/calls-{name}.s').read_text();assert 'L_return_dispatch:' in text and 'L_function_1:' in text
 for a,b in inputs[name]:
  for engine in ['run','interpret']:
   out=cmd('target/debug/strata',engine,f'build/calls-{name}.elf','--arg',str(a),'--arg',str(b)).stdout
   assert int(out.split('r8=')[1].split()[0])==oracle(name,a,b),(name,a,b,out,oracle(name,a,b));comparisons+=1
recursive='''@counter = global i64 5
define i64 @kernel(i64 %n) {
entry:
 %old=load volatile i64,ptr @counter,align 8
 %next=add i64 %old,1
 store volatile i64 %next,ptr @counter,align 8
 %zero=icmp eq i64 %n,0
 br i1 %zero,label %done,label %recurse
recurse:
 %less=sub i64 %n,1
 %nested=call i64 @kernel(i64 %less)
 br label %done
done:
 %value=load volatile i64,ptr @counter,align 8
 ret i64 %value
}
'''
(root/'build/calls-recursive.ll').write_text(recursive)
cmd('target/debug/strata','compile-calls','build/calls-recursive.ll','kernel','build/calls-recursive.elf','--profile','rtl-scalar-core')
for n in [0,1,5,20]:
 for engine in ['run','interpret']:
  out=cmd('target/debug/strata',engine,'build/calls-recursive.elf','--arg',str(n)).stdout;assert out.startswith(f'r8={n+6} '),out;comparisons+=1
mutual='''define i64 @even(i64 %n){
 %zero=icmp eq i64 %n,0
 br i1 %zero,label %done,label %body
body:
 %less=sub i64 %n,1
 %r=call i64 @odd(i64 %less)
 ret i64 %r
done:
 ret i64 1
}
define i64 @odd(i64 %n){
 %zero=icmp eq i64 %n,0
 br i1 %zero,label %done,label %body
body:
 %less=sub i64 %n,1
 %r=call i64 @even(i64 %less)
 ret i64 %r
done:
 ret i64 0
}
define i64 @kernel(i64 %a,i64 %b){
 %x=call i64 @even(i64 %a)
 %y=call i64 @odd(i64 %b)
 %t=mul i64 %x,10
 %r=add i64 %t,%y
 ret i64 %r
}
'''
(root/'build/calls-mutual.ll').write_text(mutual)
cmd('target/debug/strata','compile-calls','build/calls-mutual.ll','kernel','build/calls-mutual.elf','--profile','rtl-scalar-core')
for a,b in [(0,0),(6,7),(5,4)]:
 for engine in ['run','interpret']:
  out=cmd('target/debug/strata',engine,'build/calls-mutual.elf','--arg',str(a),'--arg',str(b)).stdout
  assert out.startswith(f'r8={(10 if a%2==0 else 0)+(b%2)} '),out;comparisons+=1
# Indirect, external and musttail calls remain explicit errors, with no partial assembly.
bad=[('indirect','define i64 @kernel(ptr %fn,i64 %a){\n%r=call i64 %fn(i64 %a)\nret i64 %r\n}\n'),('external','declare i64 @missing()\ndefine i64 @kernel(){\n%r=call i64 @missing()\nret i64 %r\n}\n'),('musttail','define i64 @leaf(i64 %a){ret i64 %a}\ndefine i64 @kernel(i64 %a){\n%r=musttail call i64 @leaf(i64 %a)\nret i64 %r\n}\n')]
for name,text in bad:
 (root/'build/calls-bad.ll').write_text(text);(root/'build/calls-bad.s').unlink(missing_ok=True)
 p=cmd('build/strata-llc','build/calls-bad.ll','kernel','build/calls-bad.s','1024','--calls',ok=False);assert p.returncode and not (root/'build/calls-bad.s').exists(),name
(root/'build/calls-test-report.json').write_text(json.dumps({'result':'pass','oracle_comparisons':comparisons,'rejections':len(bad),'scope':'direct scalar calls; explicit branch continuations and checked stack'},indent=2)+'\n')
print(f'PASS: {comparisons} direct-call oracle comparisons and {len(bad)} rejection cases')
