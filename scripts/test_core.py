#!/usr/bin/env python3
"""Fetched RTL vs event model: every register, local byte and issue cycle/PC."""
from pathlib import Path
import csv, json, random, subprocess
root=Path(__file__).resolve().parents[1]
def cmd(*args):
    p=subprocess.run(args,cwd=root,text=True,capture_output=True)
    if p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p.stdout
(root/'build').mkdir(exist_ok=True)
cmd('cargo','build','--offline')
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core','-o','build/tb_core','rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
programs=[
    '{ movi r1 = 29 ; movi r2 = 1 }\n{ st.lsb [r0] = r1 }\n{ ld.lsb.u r8 = [r0] ; st.lsb [r2] = r2 }\n{ nop.n 2 }\n{ halt }',
    '{ movi r1 = 8 ; movi r2 = 77 }\n{ st.lsd [r1] = r2 }\n{ ld.lsd r8 = [r1] ; movi r1 = 0 }\n{ nop.n 2 }\n{ halt }',
    '{ cmp.eq p2, p3 = r0, r0 }\n{ (p2) mul r8 = r0, r0 ; (p3) movi r8 = 9 }\n{ nop.n 2 }\n{ halt }',
    (root/'examples/memory.s').read_text(),
    '{ movi r1 = -7 ; movi r2 = 11 }\n{ mul r3 = r1, r2 ; mulhs r4 = r1, r2 }\n{ mulhu r5 = r1, r2 }\n{ nop.n 3 }\n{ add r8 = r3, r4 }\n{ halt }',
    '{ movi r1 = -1 ; movi r2 = 4 }\n{ st.lsw [r0] = r1 ; st.lsw [r2] = r2 }\n{ ld.lsd r8 = [r0] ; ld.lsw r9 = [r0] }\n{ nop.n 2 }\n{ halt }',
    '{ movi r1 = 11 ; movi r2 = 1 }\n{ st.lsb [r0] = r1 ; st.lsb [r2] = r2 }\n{ ld.lsb.u r8 = [r0] ; ld.lsb.u r9 = [r2] }\n{ nop.n 2 }\n{ halt }',
    '{ movi r1 = 0 ; movi r2 = 11 }\nloop:\n{ addi r1 = r1, 1 }\n{ cmp.ltu p2, p3 = r1, r2 }\n{ (p2) br loop }\n{ mov r8 = r1 }\n{ halt }',
    '{ cmp.eq p2, p3 = r0, r0 }\n{ movi r1 = -8 }\n{ (p3) ld.lsd r8 = [r1] ; (p3) mul r9 = r1, r1 }\n{ nop.n 2 }\n{ halt }',
    # A long-latency operation must survive a later shorter operation in its lane.
    '{ movi r1 = -11 ; movi r2 = 17 }\n{ mulhu r3 = r1, r2 }\n{ mul r4 = r1, r2 }\n{ add r5 = r1, r2 }\n{ nop.n 2 }\n{ halt }',
]
# Start a six-syllable bundle at every offset in a 64-byte instruction row.
for offset in range(16):
    programs.append('{ nop.n 1 }\n'*offset+'{ movi r1 = 8589934592 ; movi r2 = -8589934592 }\n{ add r8 = r1, r2 }\n{ halt }')
# Load a register in the first legal cycle, with independent integer work in flight.
programs.append('{ movi r1 = 72 ; movi r2 = 91 }\n{ st.lsd [r1] = r2 }\n{ ld.lsd r3 = [r1] ; mul r4 = r2, r2 }\n{ addi r5 = r2, 1 }\n{ addi r6 = r2, 2 }\n{ add r8 = r3, r4 }\n{ halt }')
rng=random.Random(202664)
for test in range(16):
    lines=[f'{{ movi r{r} = {rng.randrange(-(1<<60),1<<60)} }}' for r in range(1,12)]
    for k in range(36):
        op=rng.choice(['add','sub','and','or','xor','shl','shr','sra','mul','mulhu','mulhs'])
        rd,ra,rb=[rng.randrange(1,12) for _ in range(3)]
        lines.append(f'{{ {op} r{rd} = r{ra}, r{rb} }}')
        if op.startswith('mul'):lines.append('{ nop.n 3 }')
        if k%6==0:
            address=rng.randrange(100)*8
            lines += [f'{{ movi r16 = {address} }}',f'{{ st.lsd [r16] = r{rd} }}','{ ld.lsd r17 = [r16] }','{ nop.n 2 }',f'{{ cmp.eq p2, p3 = r17, r{rd} }}','{ (p2) addi r18 = r18, 1 ; (p3) movi r18 = 99 }']
    lines.append('{ halt }');programs.append('\n'.join(lines))
# Real C/Rust frontend output also runs on fetched hardware, using the test ABI.
for ext in ['c','rs']:
    cmd('target/debug/strata','compile',f'examples/arithmetic.{ext}','kernel',f'build/core-{ext}.elf','--profile','rtl-scalar-core-test')
    programs.append('{ movi r8 = 6 ; movi r9 = 7 }\n'+(root/f'build/core-{ext}.s').read_text())
def image(binary):
    assert len(binary)<=4096
    (root/'build/core.hex').write_text(''.join(f'{int.from_bytes(binary[n:n+4],"little"):08x}\n' for n in range(0,len(binary),4)))
def rtl(*flags,executable='build/tb_core'):
    out=cmd('vvp',executable,*flags);regs=[0]*64;local=[0]*128;issues=[];cycles=None;fault=False
    for line in out.splitlines():
        p=line.split()
        if p[0]=='REG':regs[int(p[1])]=int(p[2])
        if p[0]=='MEM':local[int(p[1])]=int(p[2])
        if p[0]=='ISSUE':issues.append(tuple(map(int,p[1:])))
        if p[0]=='CYCLES':cycles=int(p[1])
        if p[0]=='FAULT':fault=bool(int(p[1]))
    memory=b''.join(v.to_bytes(8,'little') for v in local)
    return regs,memory,issues,cycles,fault
for index,source in enumerate(programs):
    (root/'build/core.s').write_text(source)
    cmd('target/debug/strata','asm','build/core.s','build/core.elf','--profile','rtl-scalar-core-test')
    cmd('target/debug/strata','image','build/core.elf','build/core.hex','--profile','rtl-scalar-core-test')
    manifest=json.loads((root/'build/core.json').read_text())
    assert manifest['profile']=='rtl-scalar-core-test'
    assert manifest['program_words']==len((root/'build/core.hex').read_text().splitlines())
    out=cmd('target/debug/strata','run','build/core.elf','--trace','build/core-expected.csv','--dump-local','build/core-expected.bin')
    cycles=int(out.split('cycles=')[1].split()[0]);regs=[0]*64;issues=[]
    with (root/'build/core-expected.csv').open() as f:
        for row in csv.DictReader(f):
            if row['register']:regs[int(row['register'][1:])]=int(row['value'])
            else:issues.append((int(row['cycle']),int(row['pc'])))
    memory=(root/'build/core-expected.bin').read_bytes()[:1024]
    actual=rtl('+write_while_running','+start_while_running')
    assert actual==(regs,memory,issues,cycles,False),(index,'RTL/reference mismatch',actual,(regs,memory,issues,cycles,False))
# Unaligned/out-of-range accesses must cancel the whole bundle and drain older work.
fault_tests=0
for address in [-8,1,1024]:
    source=f'{{ movi r1 = 3 ; movi r2 = 5 }}\n{{ movi r3 = {address} }}\n{{ mul r10 = r1, r2 }}\n{{ ld.lsd r8 = [r3] ; addi r9 = r1, 9 }}\n{{ nop.n 2 }}\n{{ halt }}'
    (root/'build/core.s').write_text(source);cmd('target/debug/strata','asm','build/core.s','build/core.elf','--profile','rtl-scalar-core-test');image((root/'build/core.elf').read_bytes()[4096:])
    regs,memory,_,_,fault=rtl('+fault');assert fault and regs[8]==regs[9]==0 and regs[10]==15 and memory==bytes(1024);fault_tests+=1
# Falling past the declared executable must fault, not execute stale SRAM.
image(bytes.fromhex('00300090')) # movi r3=0, stop; no following executable word
regs,memory,_,_,fault=rtl('+fault');assert fault;fault_tests+=1
# Exercise the actual default capacities, including the final code and local word.
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core','-Ptb_scalar_core.CODE_WORDS=32768','-Ptb_scalar_core.LOCAL_BYTES=524288','-o','build/tb_core_full','rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
source='{ br far }\n'+'{ nop.n 1 }\n'*32758+'far:\n{ movi r1 = 524280 ; movi r2 = 99 }\n{ st.lsd [r1] = r2 }\n{ ld.lsd r3 = [r1] }\n{ nop.n 2 }\n{ mov r8 = r3 }\n{ halt }'
(root/'build/core-full.s').write_text(source)
cmd('target/debug/strata','asm','build/core-full.s','build/core-full.elf','--profile','rtl-scalar-core')
cmd('target/debug/strata','image','build/core-full.elf','build/core.hex','--profile','rtl-scalar-core')
manifest=json.loads((root/'build/core.json').read_text());assert manifest['program_words']==32768
out=cmd('target/debug/strata','run','build/core-full.elf','--trace','build/core-full.csv','--dump-local','build/core-full.bin')
cycles=int(out.split('cycles=')[1].split()[0]);regs=[0]*64;issues=[]
with (root/'build/core-full.csv').open() as f:
    for row in csv.DictReader(f):
        if row['register']:regs[int(row['register'][1:])]=int(row['value'])
        else:issues.append((int(row['cycle']),int(row['pc'])))
actual=rtl(executable='build/tb_core_full')
assert actual==(regs,(root/'build/core-full.bin').read_bytes()[:1024],issues,cycles,False)
assert regs[8]==99
report={'programs':len(programs)+1,'full_capacity_programs':1,'fault_tests':fault_tests,'result':'pass','checks':['all_64_registers','local_memory_bytes','issue_cycles','issue_pc','total_cycles','all_16_fetch_alignments','host_writes_blocked','start_while_running_ignored','fault_bundle_cancel','older_pipeline_drain','C_and_Rust_frontends','profile_bound_loader_image','last_instruction_and_local_word_full_capacity']}
(root/'build/core-test-report.json').write_text(json.dumps(report,indent=2)+'\n')
print(f'PASS: {len(programs)+1} fetched-core differential programs (one at full capacity) and {fault_tests} fault tests')
