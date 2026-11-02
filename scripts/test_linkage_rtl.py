#!/usr/bin/env python3
"""Relocated objects and mixed translation units on the fetched scalar core."""
from pathlib import Path
from baseline import command as baseline_command
import csv,json,subprocess
root=Path(__file__).resolve().parents[1];tool=str(root/'target/debug/strata')
def cmd(*args):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p.stdout
if not (root/'build/units/recursive-main.ll').exists():cmd('python3','scripts/test_units.py')
if not (root/'build/linkage/start.o').exists():cmd('python3','scripts/test_linkage.py')
work=root/'build/linkage-rtl';work.mkdir(parents=True,exist_ok=True)
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core','-o',str(work/'core'),'rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
records=[]
def compare(path,expected,name):
    cmd(tool,'image',str(path),'build/core.hex','--profile','rtl-scalar-core-test')
    trace=work/'trace.csv';memory=work/'memory.bin'
    out=cmd(tool,'run',str(path),'--trace',str(trace),'--dump-local',str(memory))
    assert int(out.split('r8=')[1].split()[0])==expected,(name,out,expected)
    cycles=int(out.split('cycles=')[1].split()[0]);regs=[0]*64;issues=[]
    with trace.open() as stream:
        for row in csv.DictReader(stream):
            if row['register']:regs[int(row['register'][1:])]=int(row['value'])
            else:issues.append((int(row['cycle']),int(row['pc'])))
    result=cmd('vvp',str(work/'core'));actual=[None]*64;mem=[None]*128;events=[];total=None
    for line in result.splitlines():
        p=line.split()
        if p[0]=='REG':actual[int(p[1])]=int(p[2])
        if p[0]=='MEM':mem[int(p[1])]=int(p[2])
        if p[0]=='ISSUE':events.append(tuple(map(int,p[1:])))
        if p[0]=='CYCLES':total=int(p[1])
    assert actual==regs,(name,'registers')
    assert events==issues and total==cycles,(name,'timing')
    assert b''.join(v.to_bytes(8,'little') for v in mem)==memory.read_bytes(),(name,'all local memory, including stack')
    records.append({'case':name,'cycles':cycles,'code_bytes':path.stat().st_size-4096,'local_bytes_compared':len(memory.read_bytes())})
cmd(tool,'link','build/linkage/multiply.o','build/linkage/start.o','-o',str(work/'manual.elf'),'--entry','start')
compare(work/'manual.elf',42,'manual-backward-entry')
(work/'extension.s').write_text('.global start\n.extern done\nstart: { movi r8 = 123456 ; br done }\n{ halt }')
(work/'done.s').write_text('.global done\ndone: { addi r8 = r8, 7 }\n{ halt }')
for name in ['extension','done']:cmd(tool,'object',str(work/(name+'.s')),str(work/(name+'.o')),'--profile','rtl-scalar-core-test')
cmd(tool,'link',str(work/'extension.o'),str(work/'done.o'),'-o',str(work/'extensions.elf'))
compare(work/'extensions.elf',123463,'bundle-extension-base')
mixed=['examples/units-main.c','examples/units-leaf.c','examples/units-mix.rs']
cases=[
 ('mixed-calls',mixed,[6,7],False,72),('mixed-inline',mixed,[6,7],True,72),
 ('mixed-reverse',mixed[::-1],[6,7],False,72),
 ('statics-calls',['build/units/statics-main.c','build/units/statics-left.c','build/units/statics-right.c'],[6,7],False,50),
 ('statics-inline',['build/units/statics-main.c','build/units/statics-left.c','build/units/statics-right.c'],[6,7],True,50),
 ('pointer-calls',['build/units/pointer-main.c','build/units/pointer-fill.c'],[250,9],False,1518),
 ('pointer-inline',['build/units/pointer-main.c','build/units/pointer-fill.c'],[250,9],True,1518),
 ('pointer-empty',['build/units/pointer-main.c','build/units/pointer-fill.c'],[0,0],False,0),
 ('rust-entry',['build/units/rust-main.rs','build/units/rust-helper.c'],[6,7],False,62),
 ('mutual-recursion',['build/units/recursive-main.ll','build/units/recursive-even.ll','build/units/recursive-odd.ll'],[3,2],False,0),
]
for name,inputs,args,inline,expected in cases:
    cmd(tool,'compile-units','kernel',str(work/'program.elf'),*inputs,'--profile','rtl-scalar-core-test',*(['--inline'] if inline else []))
    (work/'boot.s').write_text(f'.global boot\n.extern _start\nboot: {{ movi r8 = {args[0]} ; movi r9 = {args[1]} }}\n{{ br _start }}\n')
    cmd(tool,'object',str(work/'boot.s'),str(work/'boot.o'),'--profile','rtl-scalar-core-test')
    cmd(tool,'link',str(work/'boot.o'),str(work/'program.o'),'-o',str(work/'booted.elf'))
    compare(work/'booted.elf',expected,name)
(root/'build/linkage-rtl-report.json').write_text(json.dumps({'result':'pass','programs':len(records),'records':records,'checks':['independent_result_oracles','all_64_registers','all_1024_local_bytes_including_stack','exact_issue_PC_cycles_and_total','relocated_boot_entry','mixed_C_Rust_calls','mutual_recursion']},indent=2)+'\n')
print(f'PASS: {len(records)} linked programs match fetched RTL, including every stack byte')
