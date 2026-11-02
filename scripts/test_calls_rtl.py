#!/usr/bin/env python3
"""Real direct calls through fetched RTL, compared with event-model timing."""
from pathlib import Path
from baseline import command as baseline_command
import csv,json,subprocess
root=Path(__file__).resolve().parents[1]
def cmd(*args):
 p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
 if p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
 return p.stdout
if not (root/'build/calls-recursive.ll').exists():cmd('python3','scripts/test_calls.py')
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core','-Ptb_scalar_core.CODE_WORDS=32768','-Ptb_scalar_core.LOCAL_BYTES=524288','-o','build/real-calls-rtl','rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
cases=[('nested.c',[6,7],(6^7)+11+16*13),('pointer.c',[3,7],40),('eight.c',[6,7],402),('heap.c',[16,0],151),('recursive.ll',[5,0],11),('narrow.c',[65535,7],6),('pointer_result.c',[128,7],7),('zero_args.c',[0,0],3),('mutual.ll',[6,7],11),('void_result.c',[3,7],7)]
for source,args,expected in cases:
 cmd('target/debug/strata','compile-calls','build/calls-'+source,'kernel','build/real-calls.elf','--profile','rtl-scalar-core')
 text=f'{{ movi r8 = {args[0]} ; movi r9 = {args[1]} }}\n'+(root/'build/real-calls.s').read_text();(root/'build/real-calls-boot.s').write_text(text)
 cmd('target/debug/strata','asm','build/real-calls-boot.s','build/real-calls-boot.elf','--profile','rtl-scalar-core');cmd('target/debug/strata','image','build/real-calls-boot.elf','build/core.hex','--profile','rtl-scalar-core')
 out=cmd('target/debug/strata','run','build/real-calls-boot.elf','--trace','build/real-calls.csv','--dump-local','build/real-calls.bin');assert int(out.split('r8=')[1].split()[0])==expected,(source,out)
 cycles=int(out.split('cycles=')[1].split()[0]);regs=[0]*64;issues=[]
 with (root/'build/real-calls.csv').open() as f:
  for row in csv.DictReader(f):
   if row['register']:regs[int(row['register'][1:])]=int(row['value'])
   else:issues.append((int(row['cycle']),int(row['pc'])))
 rtl=cmd('vvp','build/real-calls-rtl');actual=[0]*64;mem=[0]*128;trace=[];total=None
 for line in rtl.splitlines():
  p=line.split()
  if p[0]=='REG':actual[int(p[1])]=int(p[2])
  if p[0]=='MEM':mem[int(p[1])]=int(p[2])
  if p[0]=='ISSUE':trace.append(tuple(map(int,p[1:])))
  if p[0]=='CYCLES':total=int(p[1])
 assert actual==regs and trace==issues and total==cycles,(source,'RTL mismatch')
 assert b''.join(v.to_bytes(8,'little') for v in mem)==(root/'build/real-calls.bin').read_bytes()[:1024],(source,'memory')
(root/'build/calls-rtl-report.json').write_text(json.dumps({'result':'pass','programs':len(cases),'checks':['result_oracles','all_registers','initialized_memory','exact_issue_trace_and_cycles','nested_calls','eight_arguments','caller_locals','heap_stack_isolation','recursive_global_initialization']},indent=2)+'\n')
print(f'PASS: {len(cases)} real-call programs on fetched RTL')
