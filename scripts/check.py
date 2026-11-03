#!/usr/bin/env python3
"""Run the reproducible offline software/RTL acceptance suite."""
from pathlib import Path
import json,subprocess,time
root=Path(__file__).resolve().parents[1]
steps=[['python3','scripts/check_spec.py'],['python3','scripts/generate_v1.py','--check'],['python3','scripts/build_llvm.py'],['python3','scripts/test_llvm.py'],['python3','scripts/test_regalloc.py'],['python3','scripts/test_llvm_rtl.py'],['python3','scripts/test_calls.py'],['python3','scripts/test_calls_rtl.py'],['python3','scripts/test_linkage.py'],['python3','scripts/test_units.py'],['python3','scripts/test_linkage_rtl.py'],['python3','scripts/test_division.py'],['python3','scripts/test_division_rtl.py'],['python3','scripts/test_native.py'],['python3','scripts/test_prepared.py'],['python3','scripts/test_prepared.py','--counted'],['python3','scripts/test_prepared.py','--counted','--full'],['python3','scripts/test_control_flow.py'],['python3','scripts/test_control_flow.py','--loop-exits','split'],['python3','scripts/test_loop_exits.py'],['python3','scripts/test_control_defaults.py'],['python3','scripts/test_global.py'],['python3','scripts/test_global_rtl.py'],['python3','scripts/generate_isa.py','--check'],['cargo','fmt','--check'],['cargo','clippy','--offline','--all-targets','--','-D','warnings'],['cargo','test','--offline'],['python3','scripts/test_frontends.py'],['python3','scripts/test_rtl.py'],['python3','scripts/test_core.py'],['python3','scripts/audit_dot.py'],['verilator','--lint-only','-Wall','-Wno-UNUSEDPARAM','-Irtl','--top-module','strata_i1','rtl/strata_i1.sv'],['verilator','--lint-only','-Wall','-Wno-UNUSEDPARAM','-Irtl','--top-module','strata_scalar_core','rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv']]
report=[]
for command in steps:
    start=time.monotonic();subprocess.run(command,cwd=root,check=True)
    report.append({'command':command,'passed':True,'seconds':round(time.monotonic()-start,3)})
(root/'build').mkdir(exist_ok=True)
(root/'build/acceptance-report.json').write_text(json.dumps({'profiles':['reference-scalar','rtl-i1','rtl-scalar-core','rtl-scalar-core-test'],'full_plan_complete':False,'v1_phase_1_complete':False,'v1_full_verifier_complete':False,'v1_verifier_approval_available':False,'v1_reference_engines_complete':False,'version':'0.12.0','loop_exits_default':'split','control_flow_default':'all','native_calls_opt_in':True,'allocator_default':'block-local','checks':report},indent=2)+'\n')
print('All subset acceptance checks passed. Full platform remains incomplete; see STATUS.md.')
