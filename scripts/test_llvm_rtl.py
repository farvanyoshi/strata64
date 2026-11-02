#!/usr/bin/env python3
"""Execute typed LLVM backend output on actual fetched RTL, without host bundles."""
from pathlib import Path
from baseline import command as baseline_command
import csv,json,subprocess
root=Path(__file__).resolve().parents[1]
def cmd(*args):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p.stdout
if not (root/'build/typed-pressure.ll').exists():cmd('python3','scripts/test_llvm.py')
if not (root/'build/reg-pressure.ll').exists():cmd('python3','scripts/test_regalloc.py')
for suffix,options in [('small',[]),('full',['-Ptb_scalar_core.CODE_WORDS=32768','-Ptb_scalar_core.LOCAL_BYTES=524288'])]:
    cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core',*options,'-o',f'build/typed-rtl-{suffix}','rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
cases=[('examples/memory_kernel.c','kernel','small',[128,3],33),('examples/memory_kernel.c','kernel','small',[128,0],0),('examples/sum.ll','sum','small',[10,0],45),('examples/arena_kernel.c','kernel','small',[16,8],112),('examples/arena_kernel.c','kernel','small',[16,3],0),('examples/memory_kernel.rs','kernel','full',[128,10],345),('build/typed-pressure.ll','kernel','full',[128,0],560),('build/typed-packed.c','kernel','small',[128,0x81234567],0x8123456a),('build/typed-move.c','kernel','small',[128,8],328),('build/typed-forward.c','kernel','small',[128,8],424),('build/typed-copy.c','kernel','small',[128,8],40)]
cases += [('build/reg-pressure.ll','kernel','full',[128,0],22360),('build/reg-self.ll','kernel','small',[9,7],52)]
for n,(source,entry,variant,args,expected) in enumerate(cases):
    profile='rtl-scalar-core-test' if variant=='small' else 'rtl-scalar-core'
    cmd('target/debug/strata','compile-llvm',source,entry,'build/typed-rtl.elf','--profile',profile)
    prefix=f'{{ movi r8 = {args[0]} ; movi r9 = {args[1]} }}\n'
    if source=='build/reg-pressure.ll':prefix=''.join(f'{{ movi r1 = {128+i*8} ; movi r2 = {i*7+3} }}\n{{ st.lsd [r1] = r2 }}\n' for i in range(80))+prefix
    elif 'pressure' in source:prefix='{ movi r1 = 128 ; movi r2 = 7 }\n{ st.lsd [r1] = r2 }\n'+prefix
    (root/'build/typed-rtl-boot.s').write_text(prefix+(root/'build/typed-rtl.s').read_text())
    cmd('target/debug/strata','asm','build/typed-rtl-boot.s','build/typed-rtl-boot.elf','--profile',profile)
    cmd('target/debug/strata','image','build/typed-rtl-boot.elf','build/core.hex','--profile',profile)
    output=cmd('target/debug/strata','run','build/typed-rtl-boot.elf','--trace','build/typed-rtl.csv','--dump-local','build/typed-rtl.bin')
    actual_result=int(output.split('r8=')[1].split()[0]);assert actual_result==expected,(source,args,actual_result,expected)
    cycles=int(output.split('cycles=')[1].split()[0]);registers=[0]*64;issues=[]
    with (root/'build/typed-rtl.csv').open() as stream:
        for row in csv.DictReader(stream):
            if row['register']:registers[int(row['register'][1:])]=int(row['value'])
            else:issues.append((int(row['cycle']),int(row['pc'])))
    rtl=cmd('vvp',f'build/typed-rtl-{variant}');rtl_regs=[0]*64;rtl_mem=[0]*128;rtl_issues=[];rtl_cycles=None
    for line in rtl.splitlines():
        p=line.split()
        if p[0]=='REG':rtl_regs[int(p[1])]=int(p[2])
        if p[0]=='MEM':rtl_mem[int(p[1])]=int(p[2])
        if p[0]=='ISSUE':rtl_issues.append(tuple(map(int,p[1:])))
        if p[0]=='CYCLES':rtl_cycles=int(p[1])
    assert rtl_regs==registers,(source,'registers')
    assert rtl_issues==issues,(source,'issue trace')
    assert rtl_cycles==cycles,(source,'cycles')
    assert b''.join(x.to_bytes(8,'little') for x in rtl_mem)==(root/'build/typed-rtl.bin').read_bytes()[:1024],(source,'memory')
report={'programs':len(cases),'result':'pass','checks':['independent_result_oracle','all_registers','initialized_local_memory','exact_issue_pc_and_cycles','small_and_full_memory_profiles','C_and_Rust','stack_spill_pressure','allocator_bounds','unaligned_access','overlapping_memmove']}
(root/'build/llvm-rtl-report.json').write_text(json.dumps(report,indent=2)+'\n')
print(f'PASS: {len(cases)} typed LLVM programs executed through fetched RTL')
