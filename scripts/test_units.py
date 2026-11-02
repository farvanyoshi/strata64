#!/usr/bin/env python3
"""Separate C/Rust/LLVM translation units: independent oracles and failures."""
from pathlib import Path
from baseline import command as baseline_command
import json,subprocess,time
root=Path(__file__).resolve().parents[1]
tool=str(root/'target/debug/strata')
def cmd(*args,ok=True):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if ok and p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p
cmd('cargo','build','--offline')
work=root/'build/units';work.mkdir(parents=True,exist_ok=True)
def write(name,text):
    p=work/name;p.write_text(text);return p
fixtures={
 'mixed':[root/'examples/units-main.c',root/'examples/units-leaf.c',root/'examples/units-mix.rs'],
 'statics':[
 write('statics-main.c','typedef unsigned long U; extern U left(U),right(U); U kernel(U a,U b){U x=left(a);return x+right(b)+left(b); }'),
 write('statics-left.c','typedef unsigned long U; static volatile U state=3; __attribute__((noinline)) static U helper(U x){return x+(++state);} U left(U x){return helper(x);}'),
 write('statics-right.c','typedef unsigned long U; static volatile U state=20; __attribute__((noinline)) static U helper(U x){return x+(++state);} U right(U x){return helper(x);}')],
 'pointer':[
 write('pointer-main.c','typedef unsigned long U; extern void fill(unsigned char*,U,U); U kernel(U a,U n){unsigned char p[9]={0};fill(p,a,n);U s=0;for(U i=0;i<9;i++)s+=p[i];return s;}'),
 write('pointer-fill.c','typedef unsigned long U; void fill(unsigned char*p,U a,U n){for(U i=0;i<n;i++)p[i]=(unsigned char)(a+i);}')],
 'rust_entry':[
 write('rust-main.rs','#![no_std]\nunsafe extern "C" {fn helper(a:u64,b:u64)->u64; static mut counter:u64;}\n#[unsafe(no_mangle)] pub unsafe extern "C" fn kernel(a:u64,b:u64)->u64 {unsafe {helper(a,b).wrapping_add(counter)}}'),
 write('rust-helper.c','typedef unsigned long U; U counter=9; U helper(U a,U b){counter++;return a*b+counter;}')],
 'recursive':[
 write('recursive-main.ll','declare i64 @even(i64)\ndeclare i64 @odd(i64)\ndefine i64 @kernel(i64 %a,i64 %b){%x=call i64 @even(i64 %a)\n%y=call i64 @odd(i64 %b)\n%t=mul i64 %x,10\n%r=add i64 %t,%y\nret i64 %r}\n'),
 write('recursive-even.ll','declare i64 @odd(i64)\ndefine i64 @even(i64 %n){%z=icmp eq i64 %n,0\nbr i1 %z,label %done,label %body\nbody:\n%less=sub i64 %n,1\n%r=call i64 @odd(i64 %less)\nret i64 %r\ndone:\nret i64 1}\n'),
 write('recursive-odd.ll','declare i64 @even(i64)\ndefine i64 @odd(i64 %n){%z=icmp eq i64 %n,0\nbr i1 %z,label %done,label %body\nbody:\n%less=sub i64 %n,1\n%r=call i64 @even(i64 %less)\nret i64 %r\ndone:\nret i64 0}\n')],
}
mask=(1<<64)-1
def oracle(name,a,b):
    if name.startswith('mixed'):return (4*(a+b)+20)&mask
    if name=='statics':return (a+2*b+30)&mask
    if name=='pointer':return sum((a+i)&255 for i in range(b))
    if name=='rust_entry':return (a*b+20)&mask
    if name=='recursive':return (10 if a%2==0 else 0)+b%2
fixtures['mixed_reverse']=fixtures['mixed'][::-1]
arguments={'mixed':[(0,0),(6,7),(mask,2)],'mixed_reverse':[(6,7)],'statics':[(0,0),(6,7),(mask,mask)],'pointer':[(0,0),(250,9),(7,1)],'rust_entry':[(0,0),(6,7),(mask,3)],'recursive':[(0,0),(3,2),(6,7)]}
comparisons=0;records=[]
for name,inputs in fixtures.items():
    for inline in [False,True]:
        if inline and name=='recursive':continue
        output=work/f'{name}-{inline}.elf';start=time.monotonic()
        cmd(tool,'compile-units','kernel',str(output),*map(str,inputs),'--profile','rtl-scalar-core',*(['--inline'] if inline else []))
        elapsed=round(time.monotonic()-start,4)
        assert all(output.with_suffix(s).exists() for s in ['.s','.o','.map'])
        assert 'global\t_start' in cmd(tool,'symbols',str(output.with_suffix('.o'))).stdout
        linked=work/'relinked.elf';cmd(tool,'link',str(output.with_suffix('.o')),'-o',str(linked))
        assert linked.read_bytes()==output.read_bytes()
        for a,b in arguments[name]:
            cycles=None
            for engine in ['run','interpret']:
                text=cmd(tool,engine,str(output),'--arg',str(a),'--arg',str(b)).stdout
                assert int(text.split('r8=')[1].split()[0])==oracle(name,a,b),(name,inline,a,b,text)
                total=int(text.split('cycles=')[1].split()[0]);assert cycles is None or cycles==total
                cycles=total;comparisons+=1
            records.append({'case':name,'inline':inline,'arguments':[a,b],'cycles':cycles,'code_bytes':output.stat().st_size-4096,'compile_seconds':elapsed})
# The one-unit driver reproduces the existing codegen path exactly.
cmd(tool,'compile-calls','examples/arithmetic.c','kernel',str(work/'single.elf'),'--profile','rtl-scalar-core')
cmd(tool,'compile-units','kernel',str(work/'single-units.elf'),'examples/arithmetic.c','--profile','rtl-scalar-core')
assert (work/'single.elf').read_bytes()==(work/'single-units.elf').read_bytes()
bad_cases=[
 ('unresolved',['declare i64 @absent()\ndefine i64 @kernel(){%v=call i64 @absent()\nret i64 %v}'],'unresolved'),
 ('duplicate',['define i64 @kernel(){ret i64 1}','define i64 @kernel(){ret i64 2}'],'multiply defined'),
 ('return_type',['declare i32 @f()\ndefine i64 @kernel(){%v=call i32 @f()\n%r=zext i32 %v to i64\nret i64 %r}','define i64 @f(){ret i64 1}'],'incompatible'),
 ('argument_type',['declare i64 @f(i32)\ndefine i64 @kernel(){%v=call i64 @f(i32 3)\nret i64 %v}','define i64 @f(i64 %x){ret i64 %x}'],'incompatible'),
 ('global_type',['@g=external global i32\ndefine i64 @kernel(){%x=load i32,ptr @g\n%r=zext i32 %x to i64\nret i64 %r}','@g=global i64 7'],'incompatible'),
 ('symbol_kind',['declare i64 @f()\ndefine i64 @kernel(){%r=call i64 @f()\nret i64 %r}','@f=global i64 7'],'incompatible'),
 ('convention',['declare fastcc i64 @f()\ndefine i64 @kernel(){%r=call fastcc i64 @f()\nret i64 %r}','define i64 @f(){ret i64 1}'],'incompatible'),
 ('big_endian',['define i64 @kernel(){ret i64 1}','target datalayout="E-p:64:64"\ndefine i64 @unused(){ret i64 2}'],'little-endian'),
 ('pointer32',['define i64 @kernel(){ret i64 1}','target datalayout="e-p:32:32"\ndefine i64 @unused(){ret i64 2}'],'64-bit'),
 ('alignment',['define i64 @kernel(){ret i64 1}','target datalayout="e-p:64:64-i64:32"\n@g=global i64 1'],'incompatible'),
 ('floating',['define double @kernel(double %x,double %y){%r=fdiv double %x,%y\nret double %r}'],'scalar'),
 ('call_byval',['declare i64 @f(ptr)\ndefine i64 @kernel(){%p=alloca i64\nstore i64 7,ptr %p\n%v=call i64 @f(ptr byval(i64) %p)\nret i64 %v}','define i64 @f(ptr %p){%v=load i64,ptr %p\nret i64 %v}'],'aggregate'),
 ('call_bundle',['define i64 @f(i64 %x){ret i64 %x}\ndefine i64 @kernel(){%r=call i64 @f(i64 7) ["deopt"(i32 0)]\nret i64 %r}'],'operand bundles'),
]
bad_output=work/'rejected.elf'
for name,sources,diagnostic in bad_cases:
    files=[write(f'bad-{name}-{n}.ll',text) for n,text in enumerate(sources)]
    # A failed compile leaves a prior successful artifact set untouched.
    paths=[bad_output.with_suffix(ext) for ext in ['.elf','.s','.o','.map']]
    for p in paths:p.write_bytes(b'prior artifact\n')
    p=cmd(tool,'compile-units','kernel',str(bad_output),*map(str,files),ok=False)
    assert p.returncode and diagnostic in p.stderr,(name,p.stdout,p.stderr)
    assert all(p.read_bytes()==b'prior artifact\n' for p in paths)
    assert not list(work.glob('.strata-tmp-*'))
invalid=write('invalid.c','this is not C;')
p=cmd(tool,'compile-units','kernel',str(bad_output),str(invalid),ok=False)
assert p.returncode and 'frontend' in p.stderr and not list(work.glob('.strata-tmp-*'))
p=cmd(tool,'compile-units','kernel',str(bad_output),str(fixtures['mixed'][0]),'--profile','rtl-i1',ok=False)
assert p.returncode and 'local-memory' in p.stderr
source=write('preserve.ll','define i64 @kernel(){ret i64 1}')
p=cmd(tool,'compile-units','kernel',str(source.with_suffix('.s')),str(source),ok=False)
assert p.returncode and 'overwrite' in p.stderr
(root/'build/units-test-report.json').write_text(json.dumps({'result':'pass','oracle_comparisons':comparisons,'rejections':len(bad_cases)+3,'records':records,'checks':['mixed_C_Rust_C_calls','cross_unit_globals','internal_name_collisions','borrowed_stack_storage','cross_unit_mutual_recursion','inline_and_call_ABIs','relink_identical_bytes','failed_build_preserves_outputs','temporary_cleanup']},indent=2)+'\n')
print(f'PASS: {comparisons} separate-unit oracle comparisons and {len(bad_cases)+3} rejection cases')
