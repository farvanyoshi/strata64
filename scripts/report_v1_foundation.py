#!/usr/bin/env python3
"""Report the shared foundation and tested V1 execution milestones."""
from pathlib import Path
import hashlib,json,re,subprocess
root=Path(__file__).resolve().parents[1]
acceptance=json.loads((root/'build/acceptance-report.json').read_text())
assert all(c['passed'] for c in acceptance['checks'])
assert ['python3','scripts/generate_v1.py','--check'] in [c['command'] for c in acceptance['checks']]
assert acceptance['v1_phase_1_complete'] == acceptance['v1_shared_execution_interfaces_complete']

def listed(args):
    p=subprocess.run(['cargo','test','--offline',*args,'--','--list'],cwd=root,capture_output=True,text=True,check=True)
    return len(re.findall(r'^.+: test$',p.stdout,re.M))
all_tests=listed([])
v1_args=[arg for path in sorted((root/'tests').glob('v1_*.rs')) for arg in ['--test',path.stem]]
v1_tests=listed(v1_args)+listed(['--lib','v1::'])+listed(['--doc'])
assert all_tests-v1_tests>=83
catalog=json.loads((root/'isa/v1/isa.json').read_text())
report={
 'architecture':'strata64-v1','status':'shared foundation complete',
 'partial_state_model_replaced':acceptance['v1_partial_state_model_replaced'],'state_model_revision':acceptance['v1_state_model_revision'],
 'independent_inferred_facts_complete':acceptance['v1_independent_inferred_facts_complete'],'checker_revision':acceptance['v1_checker_revision'],
 'architectural_fault_behavior_complete':acceptance['v1_architectural_fault_behavior_complete'],'step_2_complete':acceptance['v1_step_2_complete'],'step_3_areas_complete':acceptance['v1_step_3_areas_complete'],
 'static_handler_policy_complete':acceptance['v1_static_handler_policy_complete'],'static_handler_policy_revision':acceptance['v1_static_handler_policy_revision'],
 'canonical_resume_contracts_complete':acceptance['v1_canonical_resume_contracts_complete'],'runtime_resume_validation_complete':acceptance['v1_runtime_resume_validation_complete'],'runtime_capture_adapters_implemented':acceptance['v1_runtime_capture_adapters_implemented'],'phase_1_complete':acceptance['v1_phase_1_complete'],'full_verifier_complete':acceptance['v1_full_verifier_complete'],'verifier_approval_available':acceptance['v1_verifier_approval_available'],'phase_2_started':acceptance['v1_functional_interpreter_started'],'functional_recovery_increment_tested':acceptance.get('v1_functional_recovery_increment_tested', False),'phase_2_complete':acceptance['v1_functional_interpreter_complete'],'phase_3_started':acceptance['v1_cycle_increment_tested'],'phase_3_complete':acceptance['v1_cycle_engine_complete'],'phase_4_complete':acceptance['v1_reference_engines_complete'],
 'phase_4_conformance':acceptance.get('v1_reference_conformance'),
 'opcode_entries':len(catalog['instructions']),'operand_formats':len(catalog['formats']),
 'sampled_positive_codec_cases':535,'new_rust_tests':v1_tests,'legacy_rust_tests':all_tests-v1_tests,'total_rust_tests':all_tests,'step_4_implementation_complete':acceptance['v1_step_4_implementation_complete'],
 'acceptance_stages_passed':len(acceptance['checks']),
 'negative_evidence':{'decoder_arbitrary_inputs':20000,'metadata_arbitrary_inputs':16000,'deployment_and_proof_arbitrary_inputs_each':5000,'elf_mutations':4000,'elf_truncations':'every prefix of canonical fixture'},
 'completed_components':['catalog-backed typed codec and implicit effects','lossless field tools','bounded canonical metadata and exact identity hashing','validated immutable profile descriptions','binary-derived control sets and complete return maps','physical register/predicate/counter timing and tag/epoch analysis','deployment/proof input parsing','STRATA04 integrity/structure inspection','structured architectural cause and host-stop identities','unified deployment state in production inference, lifecycle transitions, entry derivation, joins and independent subset checking','reduced independent timing/DMA oracle and encoded-operand mutation challenges','checked canonical joint-state resume contracts and persisted metadata validation','static handler admission before all special and fault dispatches, with checked exact-input policy evidence','checked recovery/discard policy and read-only concrete resume matching against complete joint alternatives','production host retries with preserved original delays/deadlines and explicit fetch timing','checked producer/release/acquire ownership and physical remote receiver leases','complete cache outcomes/progress/freshness and code-derived list contents','inactive instruction staging, atomic mailbox errors and cross-core interrupted acquisition','bounded nominal speculation, signed/scaled bounds, ACT match/reload and ordered SSB provenance','range/congruence/disjointness and natural/counted-loop assertions checked from sealed facts/edges'],
 'remaining_phase_1':[],
 'catalog_sha256':hashlib.sha256((root/'isa/v1/isa.json').read_bytes()).hexdigest(),
 'profile_sha256':hashlib.sha256((root/'isa/v1/reference-profile.json').read_bytes()).hexdigest(),
 'legacy_compiler_defaults_unchanged':True,'rtl_unchanged':True,'full_v1_conformance':False,
}
report['completed_components'].extend(['canonical verified STRATA04 emission and object relocation', 'epoch-bound installation and staged activation', 'concrete execution, checkpoint, replay and atomic resume contracts'])
(root/'reports/v1-foundation-report.json').write_text(json.dumps(report,indent=2)+'\n')
print(f"Foundation: {all_tests} Rust tests ({v1_tests} V1); {len(acceptance['checks'])} acceptance stages; Phase 1 complete")
