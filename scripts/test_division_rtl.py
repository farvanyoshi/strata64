#!/usr/bin/env python3
"""Fixed-iteration scalar division programs on real instruction-fetch RTL."""
from pathlib import Path
from baseline import command as baseline_command
import csv,json,subprocess
root=Path(__file__).resolve().parents[1];tool=str(root/'target/debug/strata')
def cmd(*args):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p.stdout
if not (root/'build/division/udiv-64.s').exists():cmd('python3','scripts/test_division.py')
work=root/'build/division-rtl';work.mkdir(parents=True,exist_ok=True)
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core','-o',str(work/'core'),'rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
def constant(reg,value):
    value&=(1<<64)-1;signed=value if value<(1<<63) else value-(1<<64)
    if -(1<<61)<=signed<(1<<61):return f'{{ movi r{reg} = {signed} }}\n'
    return f'{{ movi r{reg} = {value>>32} }}\n{{ movi r1 = 32 }}\n{{ shl r{reg} = r{reg}, r1 }}\n{{ movi r1 = {value&0xffffffff} }}\n{{ or r{reg} = r{reg}, r1 }}\n'
cases=[]
for bits in [8,16,32,64]:
    for op in ['udiv','urem','sdiv','srem']:
        a,b=(((1<<bits)-1,(1<<(bits-1))+1) if op[0]=='u' else (-(1<<(bits-1)),3))
        q=abs(a)//abs(b)
        if (a<0)!=(b<0):q=-q
        expected=(a-q*b if op.endswith('rem') else q)&((1<<bits)-1)
        cases.append((f'{op}-{bits}',root/f'build/division/{op}-{bits}.s',a,b,expected))
cases+=[('C-live',root/'build/division/frontend-c.s',17,3,(17//3)*13+17%3+(17^17)),('Rust',root/'build/division/frontend-rs.s',17,2,(17//3)*13+17%3)]
records=[]
for name,source,a,b,expected in cases:
    (work/'boot.s').write_text(constant(8,a)+constant(9,b)+source.read_text())
    cmd(tool,'asm',str(work/'boot.s'),str(work/'program.elf'),'--profile','rtl-scalar-core-test')
    cmd(tool,'image',str(work/'program.elf'),'build/core.hex','--profile','rtl-scalar-core-test')
    out=cmd(tool,'run',str(work/'program.elf'),'--trace',str(work/'trace.csv'),'--dump-local',str(work/'local.bin'))
    assert int(out.split('r8=')[1].split()[0])==expected,(name,out,expected)
    cycles=int(out.split('cycles=')[1].split()[0]);regs=[0]*64;events=[]
    with (work/'trace.csv').open() as stream:
        for row in csv.DictReader(stream):
            if row['register']:regs[int(row['register'][1:])]=int(row['value'])
            else:events.append((int(row['cycle']),int(row['pc'])))
    actual=[None]*64;memory=[None]*128;issues=[];total=None
    for line in cmd('vvp',str(work/'core')).splitlines():
        p=line.split()
        if p[0]=='REG':actual[int(p[1])]=int(p[2])
        if p[0]=='MEM':memory[int(p[1])]=int(p[2])
        if p[0]=='ISSUE':issues.append(tuple(map(int,p[1:])))
        if p[0]=='CYCLES':total=int(p[1])
    assert actual==regs and issues==events and total==cycles,(name,'RTL state/timing')
    assert b''.join(v.to_bytes(8,'little') for v in memory)==(work/'local.bin').read_bytes(),(name,'all local/stack bytes')
    records.append({'case':name,'cycles':cycles,'code_bytes':(work/'program.elf').stat().st_size-4096})
(root/'build/division-rtl-report.json').write_text(json.dumps({'result':'pass','programs':len(records),'records':records,'checks':['result_oracles','all_registers','all_local_memory_including_stack','exact_issue_PC_cycles_and_total','all_four_operations_and_widths','C_and_Rust_frontends']},indent=2)+'\n')
print(f'PASS: {len(records)} division/remainder programs match fetched RTL')
