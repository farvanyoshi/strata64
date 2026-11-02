#!/usr/bin/env python3
"""Compare the v0.11 staged and split-latch results and validate public options."""
from pathlib import Path
import json,subprocess
root=Path(__file__).resolve().parents[1]
def cmd(*args,ok=True):
    p=subprocess.run(args,cwd=root,text=True,capture_output=True)
    if ok and p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p
staged=json.loads((root/'build/control-flow-test-report.json').read_text())
split=json.loads((root/'build/control-flow-split-test-report.json').read_text())
def key(row):return row['case'],row['allocator'],row['mode']
old={key(r):r for r in staged['records']};new={key(r):r for r in split['records']};assert old.keys()==new.keys()
rows=[]
for k,b in old.items():
    a=new[k]
    if k[2] in ['baseline','prepared'] or k[0]=='borrowed':
        assert a['code_sha256']==b['code_sha256'] and a['cycles']==b['cycles'] and a['data_bytes']==b['data_bytes'],(k,'unaffected lowering changed')
    if k[0] in ['memory','phi_cycles','pressure'] and k[2] in ['counted','all']:
        assert a['cycles']<b['cycles'] and a['data_bytes']<b['data_bytes'],(k,'required cycle/traffic reduction')
    assert a['frame_bytes']==b['frame_bytes'],(k,'unexpected frame growth')
    if k[2]=='all':rows.append({'case':k[0],'allocator':k[1],'staged_cycles':b['cycles'],'split_cycles':a['cycles'],'staged_traffic':b['data_bytes'],'split_traffic':a['data_bytes'],'staged_code_bytes':b['code_bytes'],'split_code_bytes':a['code_bytes'],'frame_bytes':a['frame_bytes']})
rejections=0
for flags in [['--loop-exits'],['--loop-exits','unknown'],['--loop-exits','split','--loop-exits','staged']]:
    for compiler in ['compile-llvm','compile-native','compile-calls','compile-units','standalone']:
        source='build/control/phi_cycles.ll';output='build/control/bad-exits.elf'
        args=['build/strata-llc',source,'kernel','build/control/bad-exits.s','1024'] if compiler=='standalone' else ['target/debug/strata',compiler,'kernel',output,source] if compiler=='compile-units' else ['target/debug/strata',compiler,source,'kernel',output]
        p=cmd(*args,*flags,ok=False);assert p.returncode,(compiler,flags);rejections+=1
# Repeated optimized compilation has stable bytes under the global allocator.
for n in [1,2]:
    cmd('target/debug/strata','compile-native','build/control/nested_calls.c','kernel',f'build/control/repeat-{n}.elf','--profile','rtl-scalar-core-test','--regalloc','global','--loop-exits','split')
assert (root/'build/control/repeat-1.elf').read_bytes()==(root/'build/control/repeat-2.elf').read_bytes()
report={'result':'pass','oracle_comparisons':staged['oracle_comparisons']+split['oracle_comparisons'],'compiled_rtl_cases':staged['rtl_cases']+split['rtl_cases'],'compiled_fault_cases':staged['compiler_fault_cases']+split['compiler_fault_cases'],'option_rejections':rejections,'checks':['original_baseline_and_prepared_bytes_unchanged','no_exit_PHI_loop_bytes_unchanged','all_allocators','strict_designated_cycle_and_traffic_reductions','no_frame_growth','deterministic_global_output'],'records':rows}
(root/'build/loop-exits-test-report.json').write_text(json.dumps(report,indent=2)+'\n')
print(f"PASS: {report['oracle_comparisons']} staged/split oracles, {report['compiled_rtl_cases']} RTL positives, {report['compiled_fault_cases']} callee repairs and {rejections} option rejections")
