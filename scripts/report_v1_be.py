#!/usr/bin/env python3
"""Publish B/E evidence only after complete source-bound acceptance."""
from pathlib import Path
import hashlib,json,subprocess
root=Path(__file__).resolve().parents[1]
a=json.loads((root/'build/acceptance-report.json').read_text())
v=json.loads((root/'reports/v1-verifier-progress.json').read_text())
f=json.loads((root/'reports/v1-foundation-report.json').read_text())
log=(root/'build/check-v02.log').read_bytes()
assert len(a['checks'])==33 and all(c['passed'] for c in a['checks'])
assert b'All subset acceptance checks passed.' in log
assert a['v1_step_3_complete'] and all(a['v1_step_3_areas_complete'].values())
assert a['v1_verifier_approval_available'] is False and v['execution_approval_available'] is False
assert v['source_sha256']==a['source_sha256'] and v['speculation_assertion_gate']['complete']
for path,digest in a['source_sha256'].items():
    assert hashlib.sha256((root/path).read_bytes()).hexdigest()==digest,path
report={
 'scope':'Step 3 B/E completion within documented conservative builtin proof techniques',
 'complete':True,'areas':['speculation_bounds','proof_annotations'],'step_3_complete':True,
 'source_commit':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(),
 'state_model_revision':a['v1_state_model_revision'],'checker_revision':a['v1_checker_revision'],'resume_contract_format':a['v1_resume_contract_format'],
 'rust_tests':f['total_rust_tests'],'v1_rust_tests':f['new_rust_tests'],'legacy_rust_tests':f['legacy_rust_tests'],'acceptance_stages':33,
 'evidence':v['speculation_assertion_gate']['evidence'],
 'solver':'builtin','external_solver_available':False,
 'limits':v['analysis_limits']|{'predicate_conditions_per_outcome':16,'concrete_counter_spill_cells_per_core':32},
 'conservative_rejections':['nonlinear or irreducible scalar ranking proofs','scalar ranking across unpreserved repair paths','ambiguous ld.c retained/reload histories','ambiguous PC-only multi-load assertions','unproved ownership or alias relationships','explicit budget exhaustion'],
 'instruction_encodings_changed':False,'compiler_defaults_changed':False,'legacy_engines_changed':False,'RTL_changed':False,
 'full_verifier_complete':False,'image_approval_available':False,
 'next':['Step 4 immutable VerifiedImage approval and combined multi-image analysis','final verifier gate','Phase 1 installation and replay interfaces','full functional then cycle/event engines and conformance','complete RTL/platform'],
 'acceptance_log_sha256':hashlib.sha256(log).hexdigest(),'source_sha256':a['source_sha256'],
}
(root/'reports/v1-step3-be-check.log').write_bytes(log)
(root/'reports/v1-step3-be-gate.json').write_text(json.dumps(report,indent=2)+'\n')
print(f"B/E: {f['total_rust_tests']} Rust tests, 33 acceptance stages; Step 4 approval remains closed")
