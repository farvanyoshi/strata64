#!/usr/bin/env python3
"""Cross-check local interval homes against the spill-all strategy and oracles."""
from pathlib import Path
from baseline import command as baseline_command
import json,re,subprocess,random
root=Path(__file__).resolve().parents[1]
def cmd(*args):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p.stdout
(root/'build').mkdir(exist_ok=True)
cmd('cargo','build','--offline')
for name in ['arithmetic','memory_kernel']:
    cmd('clang','--target=riscv64-unknown-none-elf','-S','-emit-llvm','-O1','-ffreestanding','-fno-vectorize','-fno-slp-vectorize',f'examples/{name}.c','-o',f'build/reg-{name}.ll')
pressure='define i64 @kernel(ptr %base) {\nentry:\n'
for i in range(80):pressure+=f'%p{i} = getelementptr i64,ptr %base,i64 {i}\n%v{i} = load volatile i64,ptr %p{i},align 8\n'
pressure+='%s1 = add i64 %v0,%v1\n'+''.join(f'%s{i} = add i64 %s{i-1},%v{i}\n' for i in range(2,80))+'ret i64 %s79\n}\n'
(root/'build/reg-pressure.ll').write_text(pressure)
# Both operands die at the same instruction; loop PHIs must remain frame-based.
loop='''define i64 @kernel(i64 %n,i64 %seed) {
entry:
 br label %top
top:
 %i=phi i64 [0,%entry],[%next,%body]
 %sum=phi i64 [%seed,%entry],[%total,%body]
 %test=icmp ult i64 %i,%n
 br i1 %test,label %body,label %done
body:
 %a=add i64 %sum,%i
 %b=xor i64 %i,7
 %total=add i64 %a,%b
 %next=add i64 %i,1
 br label %top
done:
 ret i64 %sum
}
'''
(root/'build/reg-loop.ll').write_text(loop)
# Same-block PHI incoming uses along a self-edge are never local register homes.
self_loop='''define i64 @kernel(i64 %n,i64 %seed) {
entry:
 br label %top
top:
 %i=phi i64 [0,%entry],[%next,%top]
 %sum=phi i64 [%seed,%entry],[%total,%top]
 %next=add i64 %i,1
 %total=add i64 %sum,%next
 %more=icmp ult i64 %next,%n
 br i1 %more,label %top,label %done
done:
 ret i64 %total
}
'''
(root/'build/reg-self.ll').write_text(self_loop)
cases=[('arithmetic','build/reg-arithmetic.ll','kernel',[(6,7),(0,0),(2**64-1,7)],lambda a,b:(a*b+(a^b))&((1<<64)-1)),('memory','build/reg-memory_kernel.ll','kernel',[(128,0),(128,10)],lambda a,n:sum(i*7+3 for i in range(n))+(sum(i*7+3 for i in range(n))>>3)),('loop','build/reg-loop.ll','kernel',[(0,7),(1,7),(9,13)],lambda n,s:s+sum(i+(i^7) for i in range(n))),('self','build/reg-self.ll','kernel',[(1,3),(9,7)],lambda n,s:s+n*(n+1)//2),('pressure','build/reg-pressure.ll','kernel',[(128,0)],lambda a,b:sum(i*7+3 for i in range(80)))]
rng=random.Random(64128)
for case in range(10):
    source='define i64 @kernel(ptr %base) {\nentry:\n';values={}
    for k in range(32):
        source+=f'%p{k}=getelementptr i64,ptr %base,i64 {k}\n%v{k}=load volatile i64,ptr %p{k},align 8\n';values[f'v{k}']=k*7+3
    for k in range(60):
        a,b=rng.choices(list(values),k=2);op=rng.choice(['add','sub','mul','xor','and','or']);x,y=values[a],values[b]
        value={'add':lambda:x+y,'sub':lambda:x-y,'mul':lambda:x*y,'xor':lambda:x^y,'and':lambda:x&y,'or':lambda:x|y}[op]()&((1<<64)-1)
        source+=f'%s{k}={op} i64 %{a},%{b}\n';values[f's{k}']=value
    source+='ret i64 %s59\n}\n';path=f'build/reg-dag-{case}.ll';(root/path).write_text(source)
    cases.append((f'dag-{case}',path,'kernel',[(128,0)],lambda a,b,result=values['s59']:result))

measurements=[];comparisons=0
for name,source,entry,inputs,oracle in cases:
    results={}
    for strategy,flags in [('spill-all',['--spill-all']),('block-local',[])]:
        assembly=f'build/reg-{name}-{strategy}.s';cmd('build/strata-llc',source,entry,assembly,'524288',*flags)
        text=(root/assembly).read_text();frame=int(re.search(r'frame=(\d+)',text).group(1));homes=int(re.search(r'homes=(\d+)',text).group(1))
        if strategy=='block-local':assert homes>0,(name,text[:100])
        results[strategy]=[]
        for index,args in enumerate(inputs):
            signed=lambda value:value if value<(1<<63) else value-(1<<64)
            prefix=f'{{ movi r8 = {signed(args[0])} ; movi r9 = {signed(args[1])} }}\n'
            if name=='pressure' or name.startswith('dag-'):
                for i in range(80 if name=='pressure' else 32):prefix=f'{{ movi r1 = {128+i*8} ; movi r2 = {i*7+3} }}\n{{ st.lsd [r1] = r2 }}\n'+prefix
            boot=f'build/reg-{name}-boot.s';(root/boot).write_text(prefix+text)
            elf=f'build/reg-{name}-{strategy}.elf';cmd('target/debug/strata','asm',boot,elf,'--profile','rtl-scalar-core')
            outcomes=[]
            for engine in ['run','interpret']:
                data=f'build/reg-{strategy}-{engine}.bin'
                out=cmd('target/debug/strata',engine,elf,'--dump-local',data)
                stats={key:int(value) for key,value in re.findall(r'(\w+)=(\d+)',out)}
                assert stats['r8']==oracle(*args),(name,strategy,args,out,oracle(*args))
                outcomes.append((stats,(root/data).read_bytes()[:768]));comparisons+=1
            assert outcomes[0]==outcomes[1],(name,strategy,'engines')
            stats,memory=outcomes[0];results[strategy].append((stats,memory))
            if index==(len(inputs)-1 if name in ['memory','loop','self'] else 0):measurements.append({'case':name,'strategy':strategy,'input_args':list(args),'frame_bytes':frame,'register_homes':homes,'code_bytes':len((root/elf).read_bytes())-4096,**stats})
    for left,right in zip(results['spill-all'],results['block-local']):assert left[0]['r8']==right[0]['r8'] and left[1]==right[1],(name,'strategy difference')
    baseline=next(row for row in measurements if row['case']==name and row['strategy']=='spill-all');optimized=measurements[-1]
    assert optimized['frame_bytes']<=baseline['frame_bytes'] and optimized['memory_bytes']<baseline['memory_bytes'],name
report={'result':'pass','oracle_comparisons':comparisons,'measurements':measurements,'scope':'block-local only; PHIs and cross-block values spill'}
(root/'build/regalloc-report.json').write_text(json.dumps(report,indent=2)+'\n')
for name,_,_,_,_ in cases:
    a,b=[row for row in measurements if row['case']==name]
    print(f"{name}: cycles {a['cycles']} -> {b['cycles']}; local bytes {a['memory_bytes']} -> {b['memory_bytes']}; frame {a['frame_bytes']} -> {b['frame_bytes']}")
print(f'PASS: {comparisons} allocator oracle comparisons, two strategies/two engines')
