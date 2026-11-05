#!/usr/bin/env python3
"""Seal the A/C checkpoint only after source-bound complete acceptance."""
from pathlib import Path
import hashlib,json,subprocess
root=Path(__file__).resolve().parents[1]
a=json.loads((root/'build/acceptance-report.json').read_text())
v=json.loads((root/'reports/v1-verifier-progress.json').read_text())
f=json.loads((root/'reports/v1-foundation-report.json').read_text())
log=(root/'build/check-v02.log').read_bytes()
assert len(a['checks'])==33 and all(c['passed'] for c in a['checks'])
assert b'All subset acceptance checks passed.' in log
for path,digest in a['source_sha256'].items():
    assert hashlib.sha256((root/path).read_bytes()).hexdigest()==digest,path
assert v['source_sha256']==a['source_sha256']
assert v['memory_deployment_gate']['complete']
assert a['v1_step_3_areas_complete']=={'memory_dma_cache':True,'speculation_bounds':False,'deployment_resources':True,'handler_resume':True,'proof_annotations':False}
assert a['v1_verifier_approval_available'] is False
report={
 'scope':'Step 3 A/C verifier policy completion, within stated builtin conservative proof limits',
 'complete':True,'areas':['memory_dma_cache','deployment_resources'],
 'source_commit':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(),
 'state_model_revision':a['v1_state_model_revision'],'checker_revision':a['v1_checker_revision'],'resume_contract_format':a['v1_resume_contract_format'],
 'solver':'builtin','external_solver_available':False,
 'rust_tests':f['total_rust_tests'],'v1_rust_tests':f['new_rust_tests'],'legacy_rust_tests':f['legacy_rust_tests'],'acceptance_stages':33,
 'evidence':v['memory_deployment_gate']['evidence'],
 'independent_oracles':['numeric inclusion','wrapping/masks','exact DMA products','deadline/interrupt boundaries','concrete deployment calendars','physical cache ways','acquire authorization inputs','seeded reduced schedules and encoded mutations'],
 'default_limits':{'max_expansions':1000000,'max_retained_bytes':536870912,'max_transition_bytes':33554432},
 'complex_fixture_limits':v['memory_deployment_gate']['complex_fixture_budgets'],
 'conservative_limits':['unknown list contents or routing require checked facts','remote cache fills require a known line identity','possible victim/dirty summaries may reject safe alias patterns','bounded one-shot handoff proof sites; unsupported recurrence rejects','large analyses require explicit budgets; exhaustion rejects'],
 'non_authoritative_reports':True,'full_verifier_complete':False,'image_approval_available':False,
 'remaining_step3':['speculation_bounds','proof_annotations'],
 'subsequent_work':['immutable VerifiedImage and combined multi-image approval','installer/executable ownership transitions','runtime capture adapters and enforcement','full functional and cycle/event engines','full RTL and FPGA platform'],
 'acceptance_log_sha256':hashlib.sha256(log).hexdigest(),'source_sha256':a['source_sha256'],
}
(root/'reports/v1-step3-ac-check.log').write_bytes(log)
(root/'reports/v1-step3-ac-gate.json').write_text(json.dumps(report,indent=2)+'\n')
print(f"A/C: {f['total_rust_tests']} Rust tests, 33 acceptance stages; full verifier remains closed")
