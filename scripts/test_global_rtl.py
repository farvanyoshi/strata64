#!/usr/bin/env python3
"""Three allocation strategies, including whole-function homes, on fetched RTL."""
from pathlib import Path
from baseline import command as baseline_command
import csv,json,subprocess,time
root=Path(__file__).resolve().parents[1];tool=str(root/'target/debug/strata')
def cmd(*args):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p.stdout
if not (root/'build/global-alloc/fixtures.json').exists():cmd('python3','scripts/test_global.py')
work=root/'build/global-rtl';work.mkdir(parents=True,exist_ok=True)
for name,flags in [('small',[]),('full',['-Ptb_scalar_core.CODE_WORDS=32768','-Ptb_scalar_core.LOCAL_BYTES=524288'])]:
    cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core',*flags,'-o',str(work/name),'rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
def constant(reg,value):
    value&=(1<<64)-1;v=value if value<(1<<63) else value-(1<<64)
    if -(1<<61)<=v<(1<<61):return f'{{ movi r{reg} = {v} }}\n'
    return f'{{ movi r{reg} = {value>>32} }}\n{{ movi r1 = 32 }}\n{{ shl r{reg} = r{reg}, r1 }}\n{{ movi r1 = {value&0xffffffff} }}\n{{ or r{reg} = r{reg}, r1 }}\n'
fixtures=json.loads((root/'build/global-alloc/fixtures.json').read_text())
fixtures.append({'case':'mixed-units','source':None,'arguments':[6,7],'result':72,'full_memory':False})
records=[]
for fixture in fixtures:
    name=fixture['case'];full=fixture['full_memory'];profile='rtl-scalar-core' if full else 'rtl-scalar-core-test';capacity=524288 if full else 1024
    for strategy in ['spill-all','block-local','global']:
        start=time.monotonic()
        if fixture['source']:
            cmd(tool,'compile-native',fixture['source'],'kernel',str(work/'program.elf'),'--profile',profile,'--regalloc',strategy)
        else:
            cmd(tool,'compile-units','kernel',str(work/'program.elf'),'examples/units-main.c','examples/units-leaf.c','examples/units-mix.rs','--native-calls','--regalloc',strategy,'--profile',profile)
        seconds=time.monotonic()-start;text=(work/'program.s').read_text();prefix=''
        if name=='pressure':prefix=''.join(f'{{ movi r1 = {128+i*8} ; movi r2 = {i*7+3} }}\n{{ st.lsd [r1] = r2 }}\n' for i in range(80))
        prefix+=constant(8,fixture['arguments'][0])+constant(9,fixture['arguments'][1]);(work/'boot.s').write_text(prefix+text)
        cmd(tool,'asm',str(work/'boot.s'),str(work/'boot.elf'),'--profile',profile)
        cmd(tool,'image',str(work/'boot.elf'),'build/core.hex','--profile',profile)
        out=cmd(tool,'run',str(work/'boot.elf'),'--trace',str(work/'trace.csv'),'--dump-local',str(work/'local.bin'))
        assert int(out.split('r8=')[1].split()[0])==fixture['result'],(name,strategy,out,fixture['result'])
        cycles=int(out.split('cycles=')[1].split()[0]);regs=[0]*64;branch=[0]*8;issues=[];slots={'M':0,'I':0,'F':0,'X':0,'B':0}
        dis=cmd(tool,'dis',str(work/'boot.elf')).splitlines();bundles={int(label[1:-1]):line for label,line in zip(dis[0::2],dis[1::2])}
        for row in csv.DictReader((work/'trace.csv').open()):
            if row['register']:
                bank=branch if row['register'][0]=='b' else regs;bank[int(row['register'][1:])]=int(row['value'])
            else:
                pc=int(row['pc']);issues.append((int(row['cycle']),pc))
                for instruction in bundles[pc].strip('{} ').split(' ; '):
                    op=instruction.split(') ')[-1].split()[0];cls='M' if op.startswith(('ld.','st.')) else 'B' if op in ['br','br.call','br.ret','halt','nop.n'] else 'I';slots[cls]+=1
        actual=[None]*64;bactual=[None]*8;memory=[None]*(capacity//8);events=[];total=None
        for line in cmd('vvp',str(work/('full' if full else 'small')),'+native','+write_while_running',*(['+all_memory'] if full else [])).splitlines():
            p=line.split()
            if p[0]=='REG':actual[int(p[1])]=int(p[2])
            if p[0]=='BREG':bactual[int(p[1])]=int(p[2])
            if p[0]=='MEM':memory[int(p[1])]=int(p[2])
            if p[0]=='ISSUE':events.append(tuple(map(int,p[1:])))
            if p[0]=='CYCLES':total=int(p[1])
        assert actual==regs and bactual==branch and events==issues and total==cycles,(name,strategy,'RTL state/timing')
        assert b''.join(v.to_bytes(8,'little') for v in memory)==(work/'local.bin').read_bytes(),(name,strategy,'entire memory/stack')
        records.append({'case':name,'strategy':strategy,'arguments':fixture['arguments'],'cycles':cycles,'code_bytes':int.from_bytes((work/'program.elf').read_bytes()[96:104],'little'),'frame_bytes':int(text.split('frame=')[1].split()[0]),'local_memory_bytes':int(out.split('memory_bytes=')[1].split()[0]),'local_bytes_compared':capacity,'compile_seconds':round(seconds,4),'slot_reservations':slots,'slot_utilization':{cls:slots[cls]/(cycles*budget) for cls,budget in [('M',2),('I',2),('F',2),('X',1),('B',1)]}})
(root/'build/global-rtl-report.json').write_text(json.dumps({'result':'pass','programs':len(records),'records':records,'slot_utilization_definition':'issued operations including predicated-off/nop instructions divided by core cycles times reference slot capacity','checks':['all_three_strategies','native_calls','all_scalar_and_branch_registers','complete_local_memory_including_stack','exact_issue_PC_cycles_and_total','cross_block_PHI_loop_and_pressure','mixed_C_Rust_units']},indent=2)+'\n')
print(f'PASS: {len(records)} allocation-strategy programs match fetched RTL with complete memory/stack checks')
