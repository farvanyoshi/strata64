#!/usr/bin/env python3
"""Opt-in native ABI: frontend oracles, dispatch baselines and fetched RTL."""
from pathlib import Path
from baseline import command as baseline_command
import csv,json,subprocess,time
root=Path(__file__).resolve().parents[1];tool=str(root/'target/debug/strata')
def cmd(*args,ok=True):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if ok and p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p
cmd('cargo','build','--offline')
if not (root/'build/calls-mutual.ll').exists():cmd('python3','scripts/test_calls.py')
work=root/'build/native';work.mkdir(parents=True,exist_ok=True)
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core','-o',str(work/'core'),'rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core','-Ptb_scalar_core.CODE_WORDS=32768','-Ptb_scalar_core.LOCAL_BYTES=524288','-o',str(work/'core-full'),'rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
cases=[('nested',[6,7],220),('pointer',[3,7],40),('eight',[6,7],402),('heap',[16,0],151),('recursive',[3,0],9),('narrow',[65535,7],6),('pointer_result',[128,7],7),('zero_args',[0,0],3),('mutual',[3,2],0),('void_result',[3,7],7),('memory-c',[128,10],388),('memory-rust',[128,10],345),('division',[17,3],67),('units',[6,7],72),('heap-empty',[0,0],0)]
comparisons=0;records=[]
for name,args,expected in cases:
    full=name=='memory-rust';profile='rtl-scalar-core' if full else 'rtl-scalar-core-test';local_bytes=524288 if full else 1024
    if name=='units':inputs=['examples/units-main.c','examples/units-leaf.c','examples/units-mix.rs'];native=['compile-units','kernel',str(work/'program.elf'),*inputs,'--native-calls'];legacy=['compile-units','kernel',str(work/'dispatch.elf'),*inputs]
    else:
        source={'memory-c':'examples/memory_kernel.c','memory-rust':'examples/memory_kernel.rs','division':'examples/division.c','heap-empty':'build/calls-heap.c'}.get(name,'build/calls-'+name+('.ll' if name in ['recursive','mutual'] else '.c'))
        native=['compile-native',source,'kernel',str(work/'program.elf')];legacy=['compile-calls',source,'kernel',str(work/'dispatch.elf')]
    started=time.monotonic();cmd(tool,*native,'--profile',profile);elapsed=time.monotonic()-started
    text=(work/'program.s').read_text();assert 'br.call b0' in text and 'br.ret b0' in text and 'L_return_dispatch' not in text
    cmd(tool,*legacy,'--profile',profile)
    results={}
    for mode in ['program','dispatch']:
        for engine in ['run','interpret']:
            out=cmd(tool,engine,str(work/(mode+'.elf')),'--arg',str(args[0]),'--arg',str(args[1])).stdout
            assert int(out.split('r8=')[1].split()[0])==expected,(name,mode,engine,out,expected);comparisons+=1
            total=int(out.split('cycles=')[1].split()[0]);assert mode not in results or results[mode]==total;results[mode]=total
    (work/'boot.s').write_text(f'{{ movi r8 = {args[0]} ; movi r9 = {args[1]} }}\n'+text)
    cmd(tool,'asm',str(work/'boot.s'),str(work/'boot.elf'),'--profile',profile)
    cmd(tool,'image',str(work/'boot.elf'),'build/core.hex','--profile',profile)
    bitmap=(root/'build/core.targets.hex').read_text();assert len(bitmap.splitlines())==(1024 if full else 32)
    manifest=json.loads((root/'build/core.json').read_text());assert manifest['return_bitmap_words']==(1024 if full else 32)
    out=cmd(tool,'run',str(work/'boot.elf'),'--trace',str(work/'trace.csv'),'--dump-local',str(work/'memory.bin')).stdout
    regs=[0]*64;branch=[0]*8;events=[];slots={'M':0,'I':0,'F':0,'X':0,'B':0}
    # Issue-class counts are obtained from the independently decoded assembly
    # disassembly at each issue PC, including predicated-off slot reservations.
    dis=cmd(tool,'dis',str(work/'boot.elf')).stdout.splitlines();bundles={}
    for label,line in zip(dis[0::2],dis[1::2]):bundles[int(label[1:-1])]=line
    for row in csv.DictReader((work/'trace.csv').open()):
        if row['register']:
            bank=branch if row['register'][0]=='b' else regs;bank[int(row['register'][1:])]=int(row['value'])
        else:
            pc=int(row['pc']);events.append((int(row['cycle']),pc))
            for instruction in bundles[pc].strip('{} ').split(' ; '):
                op=instruction.split(') ')[-1].split()[0]
                cls='M' if op.startswith(('ld.','st.')) else 'B' if op in ['br','br.call','br.ret','halt','nop.n','chk.a','chk.s'] else 'I'
                slots[cls]+=1
    rtl=cmd('vvp',str(work/('core-full' if full else 'core')),'+native','+write_while_running','+stale_bitmap',*(['+all_memory'] if full else [])).stdout
    actual=[None]*64;bactual=[None]*8;memory=[None]*(local_bytes//8);issues=[];cycles=None
    for line in rtl.splitlines():
        p=line.split()
        if p[0]=='REG':actual[int(p[1])]=int(p[2])
        if p[0]=='BREG':bactual[int(p[1])]=int(p[2])
        if p[0]=='MEM':memory[int(p[1])]=int(p[2])
        if p[0]=='ISSUE':issues.append(tuple(map(int,p[1:])))
        if p[0]=='CYCLES':cycles=int(p[1])
    assert regs==actual and branch==bactual and events==issues and cycles==int(out.split('cycles=')[1].split()[0]),(name,'state/timing')
    assert b''.join(v.to_bytes(8,'little') for v in memory)==(work/'memory.bin').read_bytes(),(name,'memory/stack')
    code=(work/'program.elf').read_bytes();code_bytes=int.from_bytes(code[96:104],'little')
    records.append({'case':name,'arguments':args,'native_cycles':results['program'],'dispatch_cycles':results['dispatch'],'code_bytes':code_bytes,'local_bytes_compared':local_bytes,'frame_bytes':int(text.split('frame=')[1].split()[0]),'local_memory_bytes':int(out.split('memory_bytes=')[1].split()[0]),'compile_seconds':round(elapsed,4),'booted_cycles':cycles,'slot_reservations':slots,'slot_utilization':{cls:slots[cls]/(cycles*budget) for cls,budget in [('M',2),('I',2),('F',2),('X',1),('B',1)]}})
# Old defaults retain dispatch calls and block-local allocation.
assert 'L_return_dispatch' in (work/'dispatch.s').read_text()
for flags in [['--calls','--native-calls'],['--native-calls','--calls'],['--native-calls','--native-calls']]:
    bad=cmd('build/strata-llc','examples/sum.ll','sum',str(work/'bad.s'),'1024',*flags,ok=False);assert bad.returncode
(root/'build/native-test-report.json').write_text(json.dumps({'result':'pass','oracle_comparisons':comparisons,'rtl_programs':len(records),'records':records,'slot_utilization_definition':'issued operations including predicated-off operations and nops, divided by modeled core cycles times reference slot capacity; not useful-work throughput','checks':['native_and_dispatch_oracles','all_scalar_and_branch_registers','all_1024_memory_bytes','exact_issue_timing','bitmap_writes_blocked_while_running','complete_bitmap_export','defaults_preserved']},indent=2)+'\n')
print(f'PASS: {comparisons} native/dispatch oracle comparisons and {len(records)} native fetched-RTL programs')
