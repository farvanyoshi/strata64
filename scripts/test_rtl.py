#!/usr/bin/env python3
"""Compare RTL issue cycle/PC trace and every final register to Rust simulation."""
from pathlib import Path
import csv, json, random, subprocess
root=Path(__file__).resolve().parents[1]
def cmd(*args):
    return subprocess.run(args,cwd=root,check=True,text=True,capture_output=True).stdout
(root/'build').mkdir(exist_ok=True)
cmd('cargo','build','--offline')
cmd('iverilog','-g2012','-Irtl','-s','tb_i1','-o','build/tb','rtl/strata_i1.sv','rtl/tb_i1.sv')
programs=[
    '{ movi r1 = 42 ; movi r2 = -7 }\n{ mov r1 = r2 ; mov r2 = r1 }\n{ add r8 = r1, r2 }\n{ halt }',
    '{ movi r1 = 99 }\n{ cmp.eq p2, p3 = r0, r0 }\n{ (p2) movi r8 = 7 ; (p3) movi r8 = 9 }\n{ (p2) br skip }\n{ movi r8 = 999 }\nskip:\n{ nop.n 7 }\n{ halt }',
    '{ movi r1 = -1 ; movi r2 = 7 }\n{ sra r3 = r1, r2 ; shr r4 = r1, r2 }\n{ clz r5 = r3 ; ctz r6 = r4 }\n{ popc r7 = r4 ; bswap r8 = r4 }\n{ halt }',
    '{ movi r1 = 8589934592 ; movi r2 = -8589934592 }\n{ addi r8 = r1, -33 }\n{ halt }',
    '{ movi r1 = 0 }\nloop:\n{ addi r1 = r1, 1 }\n{ movi r2 = 11 }\n{ cmp.ltu p2, p3 = r1, r2 }\n{ (p2) br loop }\n{ mov r8 = r1 }\n{ halt }'
]
rng=random.Random(641)
for test in range(12):
    lines=[f'{{ movi r{r} = {rng.randrange(-(1<<40),1<<40)} }}' for r in range(1,12)]
    for _ in range(40):
        op=rng.choice(['add','sub','and','or','xor','shl','shr','sra'])
        rd,ra,rb=[rng.randrange(1,12) for _ in range(3)]
        lines.append(f'{{ {op} r{rd} = r{ra}, r{rb} }}')
    lines.append('{ halt }');programs.append('\n'.join(lines))
for index,src in enumerate(programs):
    (root/'build/rtl.s').write_text(src)
    cmd('target/debug/strata','asm','build/rtl.s','build/rtl.elf','--profile','rtl-i1')
    binary=(root/'build/rtl.elf').read_bytes()[4096:]
    (root/'build/rtl.hex').write_text(''.join(f'{int.from_bytes(binary[i:i+4],"little"):08x}\n' for i in range(0,len(binary),4)))
    result=cmd('target/debug/strata','run','build/rtl.elf','--trace','build/expected.csv')
    cycles=int(result.split('cycles=')[1].split()[0]);regs=[0]*64;issues=[]
    with (root/'build/expected.csv').open() as f:
        for row in csv.DictReader(f):
            if row['register']:
                regs[int(row['register'][1:])]=int(row['value'])
            else: issues.append((int(row['cycle']),int(row['pc'])))
    actual=cmd('vvp','build/tb');rtl_regs=[0]*64;rtl_issues=[];rtl_cycles=None
    for line in actual.splitlines():
        p=line.split()
        if p[0]=='REG':rtl_regs[int(p[1])]=int(p[2])
        if p[0]=='ISSUE':rtl_issues.append(tuple(map(int,p[1:])))
        if p[0]=='CYCLES':rtl_cycles=int(p[1])
    assert regs==rtl_regs,(index,'register mismatch',regs,rtl_regs)
    assert cycles==rtl_cycles,(index,'cycles',cycles,rtl_cycles)
    assert issues==rtl_issues,(index,'issue trace',issues,rtl_issues)
print(f'PASS: {len(programs)} RTL/reference differential programs, all 64 registers and issue traces')
(root/'build/rtl-test-report.json').write_text(json.dumps({'programs':len(programs),'result':'pass','checks':['all_registers','issue_cycles','issue_pc','total_cycles']},indent=2)+'\n')
