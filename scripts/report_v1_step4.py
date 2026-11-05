#!/usr/bin/env python3
"""Publish immutable approval implementation evidence without enabling production."""
from pathlib import Path
import hashlib,json,re,subprocess
root=Path(__file__).resolve().parents[1]
a=json.loads((root/'build/acceptance-report.json').read_text())
f=json.loads((root/'reports/v1-foundation-report.json').read_text())
v=json.loads((root/'reports/v1-verifier-progress.json').read_text())
log=(root/'build/check-v02.log').read_bytes();text=log.decode()
assert len(a['checks'])==34 and all(c['passed'] for c in a['checks'])
assert a['v1_step_4_implementation_complete'] and not a['v1_full_verifier_complete'] and not a['v1_verifier_approval_available']
assert a['source_sha256']==v['source_sha256']
for name,digest in a['source_sha256'].items():assert hashlib.sha256((root/name).read_bytes()).hexdigest()==digest,name
markers={
 'sealed_constructor':(r'V1_APPROVAL_SEAL positives=(\d+) budget_solver_rejections=(\d+) production_gate=false',(1,4)),
 'faults_installation':(r'V1_APPROVAL_BOUNDARY dynamic_fault_positives=(\d+) static_rejections=(\d+) overlay_rejections=(\d+)',(1,1,1)),
 'content_contracts':(r'V1_JOINT_CONTRACT positives=(\d+) swapped_rejections=(\d+) member_rejections=(\d+)',(1,1,1)),
 'independent_values':(r'V1_JOINT_ORACLE accepted=(\d+) forged_rejections=(\d+)',(24,24)),
 'idle_cores':(r'V1_JOINT_IDLE cases=(\d+)',(4,)),
 'handoff':(r'V1_JOINT_HANDOFF positives=(\d+) protocol_rejections=(\d+) stale_rejections=(\d+)',(2,2,2)),
 'concrete_resumes':(r'V1_JOINT_RESUME positives=(\d+) other_context_rejections=(\d+) stale_rejections=(\d+)',(2,2,1)),
 'services':(r'V1_JOINT_SERVICE_ORACLE cases=(\d+) accepted=(\d+) rejected=(\d+) isolated_safe_programs=(\d+)',(48,44,4,8)),
 'manifest_cli':(r'V1_JOINT_CLI summaries=(\d+) stale_file_rejections=(\d+) execution_approval=false',(2,1)),
 'cli_mutations':(r'V1_DEPLOYMENT_CLI mutations=(\d+) locator_equivalence=(\d+) production_gate=false',(16,1)),
}
for name,(pattern,expected) in markers.items():
 m=re.search(pattern,text);assert m and tuple(map(int,m.groups()))==expected,name
assert 'test same_pc_uses_assigned_instruction_and_proofs_in_both_modes ... ok' in text
assert 'test assigned_roots_do_not_require_other_cores_code ... ok' in text
assert '2 passed; 0 failed' in text.split('Doc-tests strata64')[-1]
assert 'PRODUCTION_APPROVAL_ENABLED: bool = false' in (root/'src/v1/verify/approval.rs').read_text()
report={
 'scope':'Step 4 immutable approval implementation and joint multi-image analysis; final gate closed',
 'implementation_complete':True,'production_approval_enabled':False,'full_verifier_complete':False,
 'source_commit':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(),
 'state_model_revision':a['v1_state_model_revision'],'checker_revision':a['v1_checker_revision'],'resume_contract_format':a['v1_resume_contract_format'],'execution_content_format':2,'approval_format':1,
 'rust_tests':f['total_rust_tests'],'v1_rust_tests':f['new_rust_tests'],'legacy_rust_tests':f['legacy_rust_tests'],'acceptance_stages':len(a['checks']),
 'evidence':{name:list(expected) for name,(_,expected) in markers.items()},
 'public_conversion_compile_fail_tests':2,'same_pc_images_tested':True,'one_image_per_enabled_core':True,
 'joint_analysis_not_report_composition':True,'single_shared_budget':True,'external_solver_available':False,
 'instruction_encodings_changed':False,'compiler_defaults_changed':False,'legacy_engines_changed':False,'rtl_changed':False,
 'limits':v['analysis_limits'],'required_runtime_checks_retained':True,
 'remaining':['final all-obligation/system verifier acceptance before production approval','runtime capture/return enforcement and installation epochs','Phase 1 loading/installation and replay interfaces','full V1 functional and cycle/event engines','complete RTL/platform'],
 'source_sha256':a['source_sha256'],'acceptance_log_sha256':hashlib.sha256(log).hexdigest(),
}
(root/'reports/v1-step4-check.log').write_bytes(log)
(root/'reports/v1-step4-gate.json').write_text(json.dumps(report,indent=2)+'\n')
print(f"Step 4: {f['total_rust_tests']} Rust tests, 34 stages; production approval remains disabled")
