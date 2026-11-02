#!/usr/bin/env python3
"""Prepared-control gate: independent engines and fetched RTL, including buffers."""
from pathlib import Path
import csv,json,subprocess,sys
root=Path(__file__).resolve().parents[1]
work=root/'build/prepared';work.mkdir(parents=True,exist_ok=True)
def cmd(*args):
    p=subprocess.run(args,cwd=root,text=True,capture_output=True)
    if p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p.stdout
full='--full' in sys.argv
profile='rtl-scalar-core' if full else 'rtl-scalar-core-test'
cmd('cargo','build','--offline')
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core',*(['-Ptb_scalar_core.CODE_WORDS=32768','-Ptb_scalar_core.LOCAL_BYTES=524288'] if full else []),'-o',str(work/'core'),'rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
cases=[]
for age in [1,2,3,4,5,31,4097]:
    wait=f'{{ nop.n {age-1} }}\n' if age>1 else ''
    cases.append(('age-'+str(age),'{ bprep b7 = target }\n'+wait+'{ br.reg b7 }\n{ halt }\ntarget: { movi r8 = 42 }\n{ halt }'))
cases += [
 ('call-return','{ bprep b1 = leaf }\n{ bprep b2 = resume }\n{ nop.n 3 }\n{ br.call b0 = leaf }\nresume: { halt }\nleaf: { br.ret b0 }'),
 ('source-overwritten','{ bprep b0 = leaf }\n{ nop.n 3 }\n{ br.call b0 = leaf }\n{ halt }\nleaf: { movi r8 = 37 }\n{ br.ret b0 }'),
 ('duplicate','{ bprep b1 = leaf }\n{ bprep b2 = leaf }\n{ nop.n 3 }\n{ br.call b0 = leaf }\n{ halt }\nleaf: { br.ret b0 }'),
 ('same-register','{ bprep b3 = unused }\n{ bprep b3 = used }\n{ nop.n 3 }\n{ br.reg b3 }\nunused: { movi r8 = 99 }\n{ halt }\nused: { movi r8 = 7 }\n{ halt }'),
 ('false-guard','{ bprep b1 = target }\n{ cmp.eq p2, p3 = r0, r0 }\n{ (p3) br.reg b1 }\n{ movi r8 = 18 }\n{ halt }\ntarget: { halt }'),
 ('coissue','{ movi r1 = 6 ; movi r2 = 7 ; bprep b3 = done }\n{ mul r8 = r1, r2 }\n{ nop.n 3 }\n{ br.reg b3 }\ndone: { halt }'),
 ('back-to-back',''.join(f'{{ bprep b{n} = target }}\n' for n in range(8))+'{ br.reg b0 }\ntarget: { movi r8 = 73 }\n{ halt }'),
 ('invalidate','{ bprep b1 = leaf }\n{ movi r8 = 11 }\n{ bset b1 = r8 }\n{ br.call b0 = leaf }\n{ halt }\nleaf: { br.ret b0 }'),
]
# Target bundles exercise every SRAM-bank alignment, including maximum bundles.
for offset in range(16):
    cases.append(('bank-'+str(offset),'{ bprep b1 = target }\n{ nop.n 3 }\n{ br.reg b1 }\n'+'{ nop.n 1 }\n'*offset+'target: { movi r1 = 8589934592 ; movi r8 = -8589934592 }\n{ halt }'))
counted='--counted' in sys.argv
if counted:
    from counted_cases import cases as loop_cases
    cases=loop_cases()
if full:cases=[case for case in cases if case[0] in ['nested','size-129','call-preserved','cross-bank-15']]
records=[]
for name,source in cases:
    (work/'program.s').write_text(source)
    cmd('target/debug/strata','asm',str(work/'program.s'),str(work/'program.elf'),'--profile',profile)
    cmd('target/debug/strata','image',str(work/'program.elf'),'build/core.hex','--profile',profile)
    results=[]
    for engine in ['run','interpret']:
        output=cmd('target/debug/strata',engine,str(work/'program.elf'),'--trace',str(work/(engine+'.csv')),'--dump-local',str(work/(engine+'.bin')),'--dump-control',str(work/(engine+'.control')))
        issues=[(int(r['cycle']),int(r['pc'])) for r in csv.DictReader((work/(engine+'.csv')).open()) if not r['register']]
        control=(work/(engine+'.control')).read_text().splitlines()
        results.append((int(output.split('cycles=')[1].split()[0]),issues,(work/(engine+'.bin')).read_bytes(),control))
    assert results[0]==results[1],(name,'reference disagreement')
    restart=name in ['age-1','bottom-2','size-129','nested','call-preserved']
    rtl=cmd('vvp',str(work/'core'),'+native','+stale_bitmap','+all_memory','+write_while_running',*(['+restart_once'] if restart else []))
    if restart:
        assert 'RESTART_CLEAR' in rtl;rtl=rtl.split('RESTART_CLEAR\n')[1]
    lines=rtl.splitlines();control=[l for l in lines if l.split()[0] in ['BREG','PREP','PWORD','FETCHES','LC','LOOP','LWORD']]
    cycles=int(next(l.split()[1] for l in lines if l.startswith('CYCLES ')))
    issues=[tuple(map(int,l.split()[1:])) for l in lines if l.startswith('ISSUE ')]
    memory=b''.join(int(l.split()[2]).to_bytes(8,'little') for l in lines if l.startswith('MEM '))
    assert (cycles,issues,memory,control)==results[0],(name,'RTL control/timing/memory mismatch',control,results[0][3],issues,results[0][1])
    regs=[0]*64
    for row in csv.DictReader((work/'run.csv').open()):
        if row['register'].startswith('r'):regs[int(row['register'][1:])]=int(row['value'])
    actual=[int(l.split()[2]) for l in lines if l.startswith('REG ')]
    assert actual==regs,(name,'scalar state')
    records.append({'case':name,'restart_cleared':restart,'cycles':cycles,'fetch_counters':list(map(int,next(l for l in control if l.startswith('FETCHES ')).split()[1:]))})
(root/('build/counted-full-test-report.json' if full else 'build/counted-test-report.json' if counted else 'build/prepared-test-report.json')).write_text(json.dumps({'result':'pass','rtl_cases':len(records),'records':records},indent=2)+'\n')
print(f'PASS: {len(records)} '+('counted-loop' if counted else 'prepared-control')+f' three-engine comparisons, including target words, ages and fetch counters')
if full:sys.exit(0)
# Fault cancellation, drain ages, stopped host clocks and retry are compared to
# a separately compiled probe that asserts both reference engines agree.
cmd('rustc','--edition=2024','tests/support/control_fault_probe.rs','--extern','strata64=target/debug/libstrata64.rlib','-L','dependency=target/debug/deps','-o',str(work/'fault-probe'))
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core','-Ptb_scalar_core.TRAP_BRANCH=1','-Ptb_scalar_core.TRAP_REGISTER=1','-o',str(work/'core-branch-repair'),'rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
for name,source,repair in [
 ('cancel','{ bprep b1 = done }\n{ movi r3 = -8 }\n{ ld.lsd r8 = [r3] ; bprep b2 = done }\n{ nop.n 2 }\n{ br.reg b1 }\ndone: { halt }',True),
 ('drain','{ movi r3 = -8 }\n{ mul r9 = r0, r0 ; bprep b1 = done }\n{ ld.lsd r8 = [r3] ; bprep b2 = done }\n{ nop.n 2 }\n{ br.reg b1 }\ndone: { halt }',True),
 ('loop-counter-cancel','{ movi r1 = 2 }\n{ lc.set LC = r1 }\nbody: { lc.get r5 = LC }\n{ movi r3 = -8 }\n{ ld.lsd r8 = [r3] ; lc.set LC = r0 }\n{ lc.set LC = r5 }\n{ br.cloop body }\n{ halt }',False),
 ('loop-branch-cancel','{ movi r1 = 2 }\n{ lc.set LC = r1 }\nbody: { movi r3 = -8 }\n{ nop.n 2 }\n{ ld.lsd r8 = [r3] ; br.cloop body }\n{ nop.n 2 }\n{ halt }',False),
 ('counter-repair','{ movi r1 = 2 }\n{ lc.set LC = r1 }\nbody: { movi r3 = -8 }\n{ ld.lsd r8 = [r3] }\n{ nop.n 2 }\n{ br.cloop body }\n{ halt }',True),
 ('whitelist-ready','{ bprep b1 = forged }\n{ br.call b0 = f }\n{ halt }\nf: { bget r1 = b1 }\n{ bset b0 = r1 }\n{ br.ret b0 }\nforged: { halt }',False),
 ('fault-priority','{ bprep b1 = target }\n{ movi r3 = -8 }\n{ ld.lsd r0 = [r3] ; br.reg b1 }\ntarget: { halt }',True),
 ('stopped','{ movi r3 = -8 }\n{ bprep b1 = done }\n{ ld.lsd r8 = [r3] ; bprep b2 = done }\n{ nop.n 2 }\n{ br.reg b1 }\ndone: { halt }',False),
]:
    (work/'fault.s').write_text(source)
    cmd('target/debug/strata','asm',str(work/'fault.s'),str(work/'fault.elf'),'--profile',profile)
    cmd('target/debug/strata','image',str(work/'fault.elf'),'build/core.hex','--profile',profile)
    expected=cmd(str(work/'fault-probe'),str(work/'fault.s'),*(['1' if name=='fault-priority' else '3'] if repair else []),*(['branch','retrap'] if name=='fault-priority' else []),*(['lc'] if name=='counter-repair' else []))
    rtl=cmd('vvp',str(work/('core-branch-repair' if name=='fault-priority' else 'core')),'+native','+fault',*(['+repair'] if repair else []),*(['+repair_lc'] if name=='counter-repair' else []))
    keys=['REG','BREG','MEM','PREP','PWORD','FETCHES','ISSUE','CYCLES','LC','LOOP','LWORD','FAULT_CONTEXT']+(['TRAP','CAUSE'] if repair else [])
    for key in keys:
        want=[l for l in expected.splitlines() if l.split()[0]==key];got=[l for l in rtl.splitlines() if l.split()[0]==key]
        assert want==got,(name,key,want,got)
print('PASS: prepared bundle cancellation, pending-target drain and repair/retry match both engines and RTL')

report=json.loads((root/('build/counted-full-test-report.json' if full else 'build/counted-test-report.json' if counted else 'build/prepared-test-report.json')).read_text());report['fault_cases']=8;report['checks']=['all_scalar_and_branch_registers','preparation_tokens_ages_and_payload','all_local_memory','exact_issue_timing','independent_fetch_counters','fault_cancellation_drain_retry'];(root/('build/counted-full-test-report.json' if full else 'build/counted-test-report.json' if counted else 'build/prepared-test-report.json')).write_text(json.dumps(report,indent=2)+'\n')
