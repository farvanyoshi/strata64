#!/usr/bin/env python3
"""Whole-function liveness/coloring against three strategies and integer oracles."""
from pathlib import Path
from baseline import command as baseline_command
import json,random,re,subprocess,time
root=Path(__file__).resolve().parents[1];tool=str(root/'target/debug/strata')
def cmd(*args,ok=True):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if ok and p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p
cmd('cargo','build','--offline')
if not (root/'build/reg-loop.ll').exists():cmd('python3','scripts/test_regalloc.py')
if not (root/'build/calls-recursive.ll').exists():cmd('python3','scripts/test_calls.py')
work=root/'build/global-alloc';work.mkdir(parents=True,exist_ok=True)
mask=(1<<64)-1
def write(name,text):
    p=work/name;p.write_text(text);return p
def constant(reg,value):
    value&=mask;v=value if value<(1<<63) else value-(1<<64)
    if -(1<<61)<=v<(1<<61):return f'{{ movi r{reg} = {v} }}\n'
    return f'{{ movi r{reg} = {value>>32} }}\n{{ movi r1 = 32 }}\n{{ shl r{reg} = r{reg}, r1 }}\n{{ movi r1 = {value&0xffffffff} }}\n{{ or r{reg} = r{reg}, r1 }}\n'
diamond=write('diamond.ll','''define i64 @kernel(i64 %a,i64 %b){
entry:
 %live=mul i64 %a,7
 %cond=icmp ult i64 %a,%b
 br i1 %cond,label %left,label %right
left:
 store volatile i8 3,ptr inttoptr(i64 128 to ptr)
 %x=add i64 %a,%b
 br label %join
right:
 store volatile i64 9,ptr inttoptr(i64 136 to ptr)
 %y=xor i64 %a,%b
 br label %join
join:
 %choice=phi i64 [%x,%left],[%y,%right]
 %result=add i64 %live,%choice
 ret i64 %result
}''')
cycle=write('cycle.ll','''define i64 @kernel(i64 %n,i64 %seed){
entry:
 %s1=add i64 %seed,3
 %s2=add i64 %seed,7
 br label %top
top:
 %i=phi i64 [0,%entry],[%next,%body]
 %x=phi i64 [%seed,%entry],[%y,%body]
 %y=phi i64 [%s1,%entry],[%z,%body]
 %z=phi i64 [%s2,%entry],[%x,%body]
 %more=icmp ult i64 %i,%n
 br i1 %more,label %body,label %done
body:
 %next=add i64 %i,1
 br label %top
done:
 %a=mul i64 %x,10000
 %b=mul i64 %y,100
 %c=add i64 %a,%b
 %result=add i64 %c,%z
 ret i64 %result
}''')
irreducible=write('irreducible.ll','''define i64 @kernel(i64 %a,i64 %n){
entry:
 %bit=and i64 %a,1
 %yes=icmp ne i64 %bit,0
 br i1 %yes,label %A,label %B
A:
 %ia=phi i64 [0,%entry],[%nb,%bb]
 %xa=phi i64 [7,%entry],[%yb,%bb]
 %ca=icmp ult i64 %ia,%n
 br i1 %ca,label %ab,label %da
ab:
 %na=add i64 %ia,1
 %mul=mul i64 %xa,3
 %ya=add i64 %mul,1
 br label %B
B:
 %ib=phi i64 [0,%entry],[%na,%ab]
 %xb=phi i64 [11,%entry],[%ya,%ab]
 %cb=icmp ult i64 %ib,%n
 br i1 %cb,label %bb,label %db
bb:
 %nb=add i64 %ib,1
 %yb=xor i64 %xb,5
 br label %A
da:
 ret i64 %xa
db:
 ret i64 %xb
}''')
nested=write('nested.c','typedef unsigned long U; U kernel(U n,U seed){U s=seed;for(U i=0;i<n;i++)for(U j=0;j<=i;j++)s+=(i^j)+seed;return s;}')
calllive=write('calllive.c','typedef unsigned long U; __attribute__((noinline)) U leaf(U a){return (a*13)^7;} U kernel(U a,U b){U live=(a+b)^93;U x;if(a&1)x=leaf(a);else x=leaf(b);return live+leaf(x)+a;}')
callloop=write('callloop.c','typedef unsigned long U; __attribute__((noinline)) U leaf(U a){return (a*13)^7;} U kernel(U n,U seed){U s=seed;for(U i=0;i<n;i++)s+=leaf(i+seed);return s;}')
dead=write('dead.ll','define i64 @kernel(i64 %a,i64 %b){%live=add i64 %a,%b\n%dead=load volatile i64,ptr inttoptr(i64 128 to ptr),align 8\n%result=mul i64 %live,3\nret i64 %result}')
def phi_oracle(n,s):
    v=[s,s+3,s+7];k=n%3;v=v[k:]+v[:k];return (v[0]*10000+v[1]*100+v[2])&mask
def irr_oracle(a,n):
    left=bool(a&1);x=7 if left else 11
    for _ in range(n):x=((3*x+1) if left else (x^5))&mask;left=not left
    return x
leaf=lambda a:((a*13)&mask)^7
cases=[
 ('loop',root/'build/reg-loop.ll',[(0,7),(1,7),(9,13)],lambda n,s:s+sum(i+(i^7) for i in range(n))),
 ('self',root/'build/reg-self.ll',[(1,3),(9,7)],lambda n,s:s+n*(n+1)//2),
 ('diamond',diamond,[(3,7),(9,2),(mask,1)],lambda a,b:(7*a+(a+b if a<b else a^b))&mask),
 ('phi-cycle',cycle,[(0,7),(1,7),(2,7),(3,7),(9,13)],phi_oracle),
 ('irreducible',irreducible,[(0,0),(1,0),(0,7),(1,8)],irr_oracle),
 ('nested',nested,[(0,7),(1,3),(7,9)],lambda n,s:s+sum((i^j)+s for i in range(n) for j in range(i+1))),
 ('call-live',calllive,[(0,0),(6,7),(9,13),(mask,2)],lambda a,b:(((a+b)&mask)^93)+leaf(leaf(a if a&1 else b))+a),
 ('call-loop',callloop,[(0,7),(1,3),(7,9)],lambda n,s:s+sum(leaf(i+s) for i in range(n))),
 ('dead',dead,[(6,7),(mask,5)],lambda a,b:3*(a+b)),
 ('division',root/'examples/division.c',[(0,1),(17,3),(mask,1<<63)],lambda a,b:(a//b)*13+a%b+(a^17)),
 ('pressure',root/'build/reg-pressure.ll',[(128,0)],lambda a,b:sum(i*7+3 for i in range(80))),
 ('recursive',root/'build/calls-recursive.ll',[(0,0),(3,0)],lambda a,b:a+6),
 ('memory',root/'examples/memory_kernel.c',[(128,0),(128,10)],lambda a,n:sum(i*7+3 for i in range(n))+(sum(i*7+3 for i in range(n))>>3)),
]
rng=random.Random(0x6467)
for number in range(8):
    source='define i64 @kernel(i64 %a,i64 %b){\nentry:\n';previous='%a';steps=[]
    for n in range(6):
        bit=rng.randrange(16);lc=rng.randrange(1,100);rc=rng.randrange(1,100);steps.append((bit,lc,rc))
        source+=f'%bit{n}=and i64 %b,{1<<bit}\n%c{n}=icmp ne i64 %bit{n},0\nbr i1 %c{n},label %left{n},label %right{n}\nleft{n}:\nstore volatile i8 {lc},ptr inttoptr(i64 128 to ptr)\n%l{n}=add i64 {previous},{lc}\nbr label %join{n}\nright{n}:\nstore volatile i64 {rc},ptr inttoptr(i64 136 to ptr)\n%r{n}=xor i64 {previous},{rc}\nbr label %join{n}\njoin{n}:\n%v{n}=phi i64 [%l{n},%left{n}],[%r{n},%right{n}]\n';previous=f'%v{n}'
    source+=f'%result=add i64 {previous},%a\nret i64 %result\n}}'
    def oracle(a,b,steps=steps):
        value=a
        for bit,lc,rc in steps:value=((value+lc) if b&(1<<bit) else value^rc)&mask
        return (value+a)&mask
    cases.append((f'cfg-{number}',write(f'cfg-{number}.ll',source),[(rng.randrange(1<<64),rng.randrange(65536)),(7,0)],oracle))
comparisons=0;records=[];fixtures=[]
for name,source,inputs,oracle in cases:
    outcomes={}
    for strategy in ['spill-all','block-local','global']:
        output=work/f'{name}-{strategy}.elf';started=time.monotonic()
        cmd(tool,'compile-native',str(source),'kernel',str(output),'--profile','rtl-scalar-core','--regalloc',strategy)
        elapsed=time.monotonic()-started;text=output.with_suffix('.s').read_text();assert f'regalloc={strategy}' in text
        if strategy=='global':
            original=output.read_bytes(),text
            cmd(tool,'compile-native',str(source),'kernel',str(output),'--profile','rtl-scalar-core','--regalloc',strategy)
            assert original==(output.read_bytes(),output.with_suffix('.s').read_text()),(name,'nondeterministic coloring')
        outcomes[strategy]=[]
        for a,b in inputs:
            prefix=''
            if name=='pressure':prefix=''.join(f'{{ movi r1 = {128+i*8} ; movi r2 = {i*7+3} }}\n{{ st.lsd [r1] = r2 }}\n' for i in range(80))
            prefix+=constant(8,a)+constant(9,b)
            boot=work/'boot.s';boot.write_text(prefix+text);image=work/'boot.elf'
            cmd(tool,'asm',str(boot),str(image),'--profile','rtl-scalar-core')
            results=[]
            for engine in ['run','interpret']:
                data=work/(engine+'.bin');out=cmd(tool,engine,str(image),'--dump-local',str(data)).stdout
                stats={k:int(v) for k,v in re.findall(r'(\w+)=(\d+)',out)};assert stats['r8']==oracle(a,b)&mask,(name,strategy,a,b,stats['r8'],oracle(a,b)&mask)
                results.append((stats,data.read_bytes()[:768]));comparisons+=1
            assert results[0]==results[1],(name,strategy,'engine difference');outcomes[strategy].append(results[0])
            code=output.read_bytes();records.append({'case':name,'strategy':strategy,'arguments':[a,b],'compile_seconds':round(elapsed,4),'frame_bytes':int(re.search(r'frame=(\d+)',text)[1]),'spilled_values':int(re.search(r'spills=(\d+)',text)[1]),'register_homes':int(re.search(r'homes=(\d+)',text)[1]),'code_bytes':int.from_bytes(code[96:104],'little'),**results[0][0]})
    for baseline,optimized in zip(outcomes['block-local'],outcomes['global']):assert baseline[0]['r8']==optimized[0]['r8'] and baseline[1]==optimized[1],(name,'visible memory differs')
    if name in ['loop','self','diamond','phi-cycle','memory']:
        left=[r for r in records if r['case']==name and r['strategy']=='block-local'][-1];right=[r for r in records if r['case']==name and r['strategy']=='global'][-1]
        assert right['spilled_values']<left['spilled_values'] and right['memory_bytes']<left['memory_bytes'],(name,left,right)
    fixtures.append({'case':name,'source':str(source.relative_to(root)),'arguments':list(inputs[-1]),'result':oracle(*inputs[-1])&mask,'full_memory':name=='pressure'})
# All typed command paths and flag conflicts are exercised explicitly.
for compiler in ['compile-llvm','compile-calls']:
    cmd(tool,compiler,str(calllive),'kernel',str(work/'legacy.elf'),'--profile','rtl-scalar-core-test','--regalloc','global')
    assert cmd(tool,'run',str(work/'legacy.elf'),'--arg','6','--arg','7').stdout.startswith(f'r8={(13^93)+leaf(leaf(7))+6} ')
cmd(tool,'compile-units','kernel',str(work/'units.elf'),'examples/units-main.c','examples/units-leaf.c','examples/units-mix.rs','--native-calls','--regalloc','global','--profile','rtl-scalar-core-test')
assert cmd(tool,'run',str(work/'units.elf'),'--arg','6','--arg','7').stdout.startswith('r8=72 ')
for flags in [['--regalloc'],['--regalloc','unknown'],['--regalloc','global','--spill-all'],['--spill-all','--regalloc','global'],['--regalloc','global','--regalloc','global']]:
    for args in [('build/strata-llc','examples/sum.ll','sum',str(work/'bad.s'),'1024'),(tool,'compile-native','examples/sum.ll','sum',str(work/'bad.elf'))]:assert cmd(*args,*flags,ok=False).returncode
cmd(tool,'compile-native',str(dead),'kernel',str(work/'default.elf'));assert 'regalloc=block-local' in (work/'default.s').read_text()
cmd(tool,'compile-native',str(dead),'kernel',str(work/'alias.elf'),'--spill-all');cmd(tool,'compile-native',str(dead),'kernel',str(work/'explicit.elf'),'--regalloc','spill-all');assert (work/'alias.elf').read_bytes()==(work/'explicit.elf').read_bytes()
(work/'fixtures.json').write_text(json.dumps(fixtures,indent=2)+'\n')
(root/'build/global-test-report.json').write_text(json.dumps({'result':'pass','oracle_comparisons':comparisons,'records':records,'checks':['three_strategies_two_engines','cross_block_liveness','PHI_cycles_and_self_edges','irreducible_CFG','call_live_and_loop_spills','pressure','division_scratch','seeded_CFGs','deterministic_coloring','strict_cross_block_spill_and_traffic_reduction','defaults_and_flag_conflicts']},indent=2)+'\n')
print(f'PASS: {comparisons} global-allocation oracle comparisons across {len(cases)} fixtures')
