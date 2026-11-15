#!/usr/bin/env python3
"""Publish source-bound verifier evidence from the measured acceptance run."""
from pathlib import Path
import hashlib,json,re,subprocess,sys
root=Path(__file__).resolve().parents[1]
acceptance=json.loads((root/'build/acceptance-report.json').read_text())
assert all(item['passed'] for item in acceptance['checks'])
assert acceptance['v1_full_verifier_complete'] == acceptance['v1_verifier_approval_available']
paths=sorted([*root.joinpath('src/v1').rglob('*.rs'),*root.joinpath('tests').glob('v1_*.rs'),*root.joinpath('tests/support').glob('v1_*.rs'),root/'src/main.rs',root/'isa/v1/isa.json',root/'isa/v1/reference-profile.json',root/'Cargo.toml',root/'Cargo.lock',root/'scripts/check.py',root/'scripts/test_v1_deployment_cli.py'])
source_hashes={str(p.relative_to(root)):hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
assert sys.argv[1:] in ([],['--reuse-checked-oracle'],['--from-acceptance-log'])
from_acceptance=sys.argv[1:]==['--from-acceptance-log']
full_log=(root/'build/check-v02.log').read_text() if from_acceptance else ''
if from_acceptance:
    assert acceptance['source_sha256']==source_hashes, 'acceptance does not bind current analysis bytes'
    assert 'All subset acceptance checks passed.' in full_log
if from_acceptance:
    start=full_log.index('Running tests/v1_verifier_oracle.rs')
    log=full_log[start:full_log.index('Doc-tests strata64',start)]
elif sys.argv[1:]:
    previous=json.loads((root/'reports/v1-verifier-progress.json').read_text())
    assert previous['source_sha256']==source_hashes, 'oracle cache does not bind these source bytes'
    log=(root/'reports/v1-verifier-oracle.log').read_text()
    if 'oracle_log_sha256' in previous:
        assert hashlib.sha256(log.encode()).hexdigest()==previous['oracle_log_sha256']
else:
    log=subprocess.run(['cargo','test','--offline','--test','v1_verifier_oracle','--','--nocapture'],cwd=root,check=True,text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT).stdout
log=log.rstrip()+'\n'
assert '3 passed; 0 failed' in log
(root/'build/v1-verifier-oracle.log').write_text(log)
model_log=full_log if from_acceptance else subprocess.run(['cargo','test','--offline','--lib','v1::verify','--','--nocapture'],cwd=root,check=True,text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT).stdout
boundary=re.search(r'V1_BOUNDARY_ORACLE scenarios=(\d+) observations=(\d+)',model_log)
assert boundary and tuple(map(int,boundary.groups()))==(48,108)
(root/'build/v1-state-model-tests.log').write_text(model_log)
(root/'reports/v1-state-model-tests.log').write_text(model_log)
checker_log=full_log if from_acceptance else subprocess.run(['cargo','test','--offline','--lib','v1::verify::checker','--','--nocapture'],cwd=root,check=True,text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT).stdout
checker_oracle=re.search(r'V1_CHECKER_ORACLE ranges=(\d+) inclusion_pairs=(\d+)',checker_log)
assert checker_oracle and tuple(map(int,checker_oracle.groups()))==(544,295936)
(root/'reports/v1-invariant-checker-tests.log').write_text(checker_log)
geometry=re.search(r'V1_DMA_GEOMETRY_ORACLE cases=(\d+) products=(\d+)',model_log)
assert geometry and tuple(map(int,geometry.groups()))==(144,745)
status_oracle=re.search(r'V1_REQUEST_STATUS_ORACLE mask_pairs=(\d+)',model_log)
assert status_oracle and int(status_oracle.group(1))==49
owner_oracle=re.search(r'V1_WAIT_OWNER_ORACLE masks=(\d+)',model_log)
assert owner_oracle and int(owner_oracle.group(1))==7
one_cycle=re.search(r'V1_ONE_CYCLE_OWNER modes=(\d+) schedules=(\d+)',model_log)
assert one_cycle and tuple(map(int,one_cycle.groups()))==(2,4)
mask_oracle=re.search(r'V1_MASK_ORACLE ranges=(\d+) masks_per_range=(\d+) concrete_results=(\d+)',model_log)
assert mask_oracle and tuple(map(int,mask_oracle.groups()))==(576,128,663552)
history=re.search(r'V1_RECOVERY_HISTORY mutations=(\d+)',model_log)
assert history and int(history.group(1))==8
resume_encoding=re.search(r'V1_RESUME_ENCODING mutations=(\d+)',model_log)
assert resume_encoding and int(resume_encoding.group(1))==56
control_snapshot=re.search(r'V1_CONTROL_SNAPSHOT guard_slot_cases=(\d+)',model_log)
assert control_snapshot and int(control_snapshot.group(1))==8
resume_edges=re.search(r'V1_RESUME_EDGES mutations=(\d+)',model_log)
assert resume_edges and int(resume_edges.group(1))==5
recovery_policy=re.search(r'V1_RECOVERY_POLICY mutations=(\d+)',model_log)
assert recovery_policy and int(recovery_policy.group(1))==12
host_edges=re.search(r'V1_HOST_EDGES mutations=(\d+)',model_log)
assert host_edges and int(host_edges.group(1))==13
resumed_wait=re.search(r'V1_RESUMED_WAIT_ORACLE cases=(\d+)',model_log)
assert resumed_wait and int(resumed_wait.group(1))==4
repaired_bank=re.search(r'V1_REPAIRED_BANK mutations=(\d+)',model_log)
assert repaired_bank and int(repaired_bank.group(1))==9
address_faults=re.search(r'V1_ADDRESS_FAULT_ORACLE cases=(\d+)',model_log)
assert address_faults and int(address_faults.group(1))==371
cache_ways=re.search(r'V1_CACHE_WAY_ORACLE cases=(\d+)',model_log)
assert cache_ways and int(cache_ways.group(1))==32
cache_bounds=re.search(r'V1_CACHE_OCCUPANCY mutations=(\d+)',model_log)
assert cache_bounds and int(cache_bounds.group(1))==3
cache_outcomes=re.search(r'V1_CACHE_OUTCOMES cases=(\d+)',model_log)
assert cache_outcomes and int(cache_outcomes.group(1))==4
producer=re.search(r'V1_HANDOFF_PRODUCER positives=(\d+) fence_rejections=(\d+)',model_log)
assert producer and tuple(map(int,producer.groups()))==(4,1)
producer_mutations=re.search(r'V1_HANDOFF_PRODUCER_MUTATIONS cases=(\d+)',model_log)
assert producer_mutations and int(producer_mutations.group(1))==8
producer_boundaries=re.search(r'V1_HANDOFF_BOUNDARIES short_transfer_rejections=(\d+) unreachable_rejections=(\d+)',model_log)
assert producer_boundaries and tuple(map(int,producer_boundaries.groups()))==(1,1)
ac_markers={
 'acquire':(r'V1_HANDOFF_ACQUIRE cases=(\d+)',(4,)),
 'message_forgery':(r'V1_HANDOFF_IDENTITIES mutations=(\d+) renamings=(\d+)',(7,1)),
 'remote_conflict':(r'V1_REMOTE_REJECTIONS cases=(\d+)',(2,)),
 'staging':(r'V1_STAGING positives=(\d+) rejections=(\d+)',(3,2)),
 'families':(r'V1_MEMORY_FAMILY positives=(\d+)',(26,)),
 'lists':(r'V1_LIST_CONTENTS positives=(\d+) rejections=(\d+)',(1,3)),
 'acquire_oracle':(r'V1_ACQUIRE_ORACLE cases=(\d+) accepted=(\d+)',(128,1)),
 'reacquire':(r'V1_CACHE_REACQUIRE positives=(\d+) stale_rejections=(\d+)',(2,2)),
 'staging_privilege':(r'V1_STAGING_PRIVILEGE rejections=(\d+)',(1,)),
 'full_deployment':(r'V1_FULL_DEPLOYMENT modes=(\d+) contexts=(\d+) cores=(\d+)',(4,8,2)),
 'interrupt':(r'V1_CROSS_CORE_INTERRUPT modes=(\d+) persisted_contracts=(\d+)',(2,2)),
 'remote_families':(r'V1_REMOTE_DMA_FAMILY positives=(\d+) ordered_overlap_copies=(\d+) negative_stride_rows=(\d+)',(6,1,1)),
 'stale_messages':(r'V1_STALE_MAILBOX rejections=(\d+)',(2,)),
 'fault_inputs':(r'V1_FAULT_OPERAND_READY positives=(\d+) early_rejections=(\d+) quiet_rejections=(\d+)',(2,1,1)),
 'word_publication':(r'V1_MEMORY_PUBLICATION positives=(\d+) premature_fact_rejections=(\d+)',(2,1)),
 'atomic_send':(r'V1_MAILBOX_ERROR positives=(\d+) atomic_prefixes=(\d+)',(3,2)),
 'victim_prefix':(r'V1_CACHE_FAILURE_PREFIX cases=(\d+)',(20,)),
 'cache_shapes':(r'V1_CACHE_SHAPE rejections=(\d+) panics=(\d+)',(4,0)),
 'full_cache':(r'V1_FULL_CACHE bytes=(\d+) sets=(\d+) ways=(\d+) flush_data_leases=(\d+)',(131072,512,4,1)),
}
for name,(pattern,expected) in ac_markers.items():
    found=re.search(pattern,model_log)
    assert found and tuple(map(int,found.groups()))==expected, f'missing A/C evidence: {name}'
be_markers={
 'relations':(r'V1_BE_RELATIONS pairs=(\d+)',(324000,)),
 'generations':(r'V1_BE_GENERATIONS positives=(\d+) stale_rejections=(\d+)',(1,2)),
 'origins':(r'V1_BE_ORIGINS bundled=(\d+) nominal_renamings=(\d+)',(2,1)),
 'alias':(r'V1_BE_ALIAS positives=(\d+) rejections=(\d+)',(2,3)),
 'forwarding':(r'V1_BE_SSB_ORACLE cases=(\d+)',(37440,)),
 'store_data':(r'V1_BE_STORE_DATA positives=(\d+) forged_rejections=(\d+)',(1,1)),
 'capacity':(r'V1_BE_ACT_CAPACITY inserted=(\d+) retained=(\d+)',(34,32)),
 'predicates':(r'V1_BE_PREDICATES positives=(\d+) forged_rejections=(\d+)',(1,2)),
 'scalar_loops':(r'V1_BE_SCALAR_LOOPS positives=(\d+) rejections=(\d+)',(5,6)),
 'nested_loops':(r'V1_BE_NESTED_LOOPS positives=(\d+) rejections=(\d+)',(1,2)),
 'call_loops':(r'V1_BE_CALL_LOOPS positives=(\d+) forged_rejections=(\d+)',(1,1)),
 'bounds':(r'V1_BE_SCALED_BOUNDS positives=(\d+) forged_rejections=(\d+)',(5,2)),
 'certificates':(r'V1_BE_CERTIFICATES forged_rejections=(\d+)',(9,)),
 'literal':(r'V1_BE_LITERAL_PROOFS positives=(\d+) forged_rejections=(\d+)',(1,1)),
 'ACT_oracle':(r'V1_BE_ACT_ORACLE histories=(\d+) insertions_per_history=(\d+)',(8,40)),
 'fault_retention':(r'V1_BE_FAULT_RETENTION modes=(\d+)',(4,)),
 'ldc':(r'V1_BE_LDC positives=(\d+) stale_bundle_rejections=(\d+)',(4,1)),
 'families':(r'V1_BE_DEPENDENCIES families=(\d+) rotated_positives=(\d+) rotated_rejections=(\d+)',(8,1,1)),
 'disjoint':(r'V1_BE_DISJOINT positives=(\d+) false_read_claim_rejections=(\d+)',(7,1)),
 'origin_loops':(r'V1_BE_ORIGIN_LOOPS fixed_points=(\d+) exhaustion_rejections=(\d+)',(1,1)),
 'affine_checker':(r'V1_BE_AFFINE_CHECK positives=(\d+) forged_rejections=(\d+)',(1,2)),
 'origin_encoding':(r'V1_BE_ORIGIN_ENCODING renamings=(\d+)',(1,)),
 'affine_encoding':(r'V1_BE_AFFINE_ENCODING positives=(\d+) coefficient_mutations=(\d+)',(1,1)),
 'joins':(r'V1_BE_JOINS positives=(\d+) bypass_rejections=(\d+)',(1,1)),
 'ranges':(r'V1_BE_RANGES positives=(\d+) congruence_rejections=(\d+)',(2,1)),
 'cache':(r'V1_BE_CACHE_PROOF positives=(\d+)',(1,)),
}
for name,(pattern,expected) in be_markers.items():
    found=re.search(pattern,model_log)
    assert found and tuple(map(int,found.groups()))==expected, f'missing B/E evidence: {name}'
host_resume=re.search(r'V1_HOST_RESUME checked_contracts=(\d+)',model_log)
assert host_resume and int(host_resume.group(1))>0
handler_log=full_log if from_acceptance else subprocess.run(['cargo','test','--offline','--test','v1_handler_policy','--','--nocapture'],cwd=root,check=True,text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT).stdout
handler_admission=re.search(r'V1_HANDLER_ADMISSION forbidden_dispatch_cases=(\d+)',handler_log)
assert handler_admission and int(handler_admission.group(1))==31
deployment_log=full_log if from_acceptance else subprocess.run(['cargo','test','--offline','--test','v1_verifier','independent_reduced_deployment_oracle','--','--nocapture'],cwd=root,check=True,text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT).stdout
deployment=re.search(r'V1_DEPLOYMENT_ORACLE cases=(\d+) accepted=(\d+) rejected=(\d+)',deployment_log)
assert deployment and tuple(map(int,deployment.groups()))==(48,44,4)
assert source_hashes=={str(p.relative_to(root)):hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}, 'source changed during tests'
oracle=re.search(r'V1_ORACLE cases=(\d+) accepted=(\d+) rejected=(\d+) schedules=(\d+)',log)
mutations=re.search(r'V1_MUTATIONS cases=(\d+) accepted=(\d+) rejected=(\d+)',log)
assert oracle and mutations
cases,accepted,rejected,schedules=map(int,oracle.groups())
mcases,maccepted,mrejected=map(int,mutations.groups())
assert cases==512 and accepted>=256 and rejected>=50 and schedules==accepted*9
assert mcases==256 and maccepted>=50 and mrejected>=50
report={
 'scope':'static V1 verifier acceptance' if acceptance['v1_full_verifier_complete'] else 'V1 verifier qualification',
 'partial_state_model_replaced':acceptance['v1_partial_state_model_replaced'],'state_model_revision':acceptance['v1_state_model_revision'],
 'independent_inferred_facts_complete':acceptance['v1_independent_inferred_facts_complete'],'checker_revision':acceptance['v1_checker_revision'],
 'architectural_fault_behavior_complete':acceptance['v1_architectural_fault_behavior_complete'],'step_2_complete':acceptance['v1_step_2_complete'],'step_3_areas_complete':acceptance['v1_step_3_areas_complete'],
 'step_3_complete':acceptance['v1_step_3_complete'],'step_4_implementation_complete':acceptance['v1_step_4_implementation_complete'],
 'full_verifier_complete':acceptance['v1_full_verifier_complete'],'phase_1_complete':acceptance['v1_phase_1_complete'],
 'verifier_approval_available':acceptance['v1_verifier_approval_available'],'execution_approval_available':False,
 'functional_v1_engine_started':acceptance['v1_functional_interpreter_started'],'functional_v1_engine_complete':acceptance['v1_functional_interpreter_complete'],'cycle_v1_engine_started':acceptance['v1_cycle_increment_tested'],'cycle_v1_engine_complete':acceptance['v1_cycle_engine_complete'],
 'supported_solver':'builtin','external_solver_adapter_available':False,'reserved_cargo_feature_only_documented':'external-proof-solver',
 'analysis_limits':{'expansions_default':1000000,'partitions_per_context':4096,'guard_alternatives_per_bundle':256,'speculative_origins_per_value':64,'origins_per_state':64,'dependency_atoms_per_state':4096,'retained_state_bytes_default':512*1024*1024,'transition_working_bytes_default':32*1024*1024},
 'checked_foundation':['independently derived supervisor reset initialization','interval/congruence/wrapping domain','physical register and predicate timing','affine offset and speculative dependency provenance','independent invariant initialization,coverage and preservation checking','all four parsed proof kinds validated in their supported builtin forms','local ownership,bounded interval DMA/list/2D leases,complete scalar parameter capture,cache reservations and store epochs','actual fixed-interleave phase and switch owner with checked joint writeback and lease reservations','separate DMA/commit/fixed-writeback/wait-result service paths','explicit unavailable solver,analysis exhaustion and closed approval diagnostics','all entry kinds through the common production worklist','separate active/suspended banks,cancellation,drain,DoubleFault and saved delays','nominal request identities,possible errors,progress and irreversible effects','original wait deadlines and latches,explicit service calendars,scheduler wakeups and ownership transitions','read-only entry/wait projections bound to immutable exact inputs'],
 'positive_and_negative_evidence':['ordinary dynamic faults remain permitted','fence is nonconsuming','same-bundle new lease conflicts','cache misses,fill/flush,pinning and dirty restrictions','fixed 16-cycle commit and epoch capacity','native/prepared quiet entries','bounds/check identity and predication dependency laundering','counted-loop initialization and preservation','cross-context phase collision and cross-core separation','forged initialization,transfer and circular invariant certificates'],
 'independent_reduced_oracle':{'seed':'0x5354524154415631','programs':cases,'accepted_programs':accepted,'rejected_programs':rejected,'external_delays':list(range(9)),'accepted_concrete_schedules':schedules,'shares_decoder':True,'shares_effects_or_transfer_functions':False,'is_full_execution_engine':False},
 'boundary_oracle':{'scenarios':48,'observations':108,'shares_verifier_transitions':False,'coverage':'deadline response/error,interrupt ties and tag consumption'},
 'invariant_checker_oracle':{'ranges':544,'inclusion_pairs':295936,'shares_inference_comparisons':False,'hand_constructed_certificate_checked':True,'malformed_facts_reject_without_panics':True},
 'dma_geometry_oracle':{'cases':144,'concrete_products':745,'uses_independent_exact_integer_products':True},
 'reduced_deployment_oracle':{'cases':48,'accepted':44,'rejected_actual_writeback_conflicts':4,'shares_verifier_calendars_or_transitions':False},
 'request_status_oracle':{'abstract_mask_pairs':49,'independently_enumerates_concrete_prefix_states':True},
 'retained_external_failure_evidence':True,
 'retained_discard_history':{'bounded_records_per_suspension':24,'adversarial_certificate_mutations':8,'includes_unreported_terminal_errors':True,'grants_resume_authority':False},
 'uncertain_wait_owner_oracle':{'status_masks':7,'covers_keep_and_yield':True},
 'one_cycle_wait_owner':{'wait_modes':['F','T_W1'],'first_boundary_response_schedules':4,'invented_early_readiness':False},
 'congruence_mask_oracle':{'ranges':576,'masks_per_range':128,'concrete_results':663552},
 'execution_content_identity':{'format_version':2,'excludes_only_claimed_resume_digests_and_elf_layout':True,'exact_image_binding_remains_required':True,'is_resume_contract':False},
 'static_handler_policy':{'complete':acceptance['v1_static_handler_policy_complete'],'revision':acceptance['v1_static_handler_policy_revision'],'forbidden_dispatch_cases':31,'checked_graph_evidence':True,'guard_and_cancellation_challenges':True,'positive_trap_stack_arithmetic_native_control_and_repair_evidence':True,'grants_concrete_resume_authority':False},
 'control_read_snapshot':{'guard_slot_cases':8,'current_control_and_saved_window_values':True,'inactive_and_unknown_guards_preserved':True,'speculative_guard_dependencies_retained':True},
 'canonical_resume_contracts':{'complete':acceptance['v1_canonical_resume_contracts_complete'],'format_version':acceptance['v1_resume_contract_format'],'complete_joint_state_catalog':True,'derived_only_from_checked_invariants':True,'checked_eret_edges':True,'strict_persisted_digest_validation':True,'validates_unused_claims':True,'encoding_mutations':56,'eret_record_mutations':5,'consistent_identity_and_affine_renaming_tested':True,'cross_context_alternatives_tested':True,'runtime_validation_complete':acceptance['v1_runtime_resume_validation_complete'],'execution_approval':False},
 'concrete_resume_validation':{'complete':acceptance['v1_runtime_resume_validation_complete'],'trusted_runtime_capture_adapters_implemented':acceptance['v1_runtime_capture_adapters_implemented'],'matches_one_complete_joint_alternative':True,'nominal_to_hardware_generation_bijection':True,'original_wait_deadline_and_explicit_delay_retained':True,'irreversible_effects_and_discard_history_retained':True,'proposed_state_digest_binds_complete_vectors':True,'recovery_policy_mutations':12,'host_edge_mutations':13,'repaired_bank_mutations':9,'resumed_wait_boundary_oracle_cases':4,'literal_independent_runtime_capture_tested':True,'host_retry_contracts_in_fixture':int(host_resume.group(1)),'opens_image_approval':False},
 'address_fault_oracle':{'cases':371,'uses_independent_exact_integer_addresses':True,'proves_removed_fault_paths_impossible':True,'mandatory_issue_checks_retained':True},
 'cache_residency_evidence':{'occupied_way_upper_bounds':True,'known_hit_and_miss_outcomes':True,'miss_retains_poison_and_ACT':True,'independent_physical_way_traces':32,'LRU_and_round_robin_challenged':True,'ways':[1,2,3,4],'forged_occupancy_certificates':3,'known_outcome_cases':4,'canonical_bounds_and_exact_concrete_counts_tested':True,'full_cache_progress_gate_complete':acceptance['v1_step_3_areas_complete']['memory_dma_cache']},
 'handoff_producer_evidence':{'decoded_allocation_and_consuming_wait_checked':True,'minimum_actual_extent_covers_complete_owned_object':True,'positive_direction_mode_cases':4,'fence_rejections':1,'forged_producer_cases':8,'inferred_short_transfer_rejections':1,'unreachable_claim_rejections':1,'identity_and_budget_limits_tested':True,'grants_receiver_ownership':False},
 'memory_deployment_gate':{'complete':acceptance['v1_step_3_areas_complete']['memory_dma_cache'] and acceptance['v1_step_3_areas_complete']['deployment_resources'],'checkpoint':'reports/v1-step3-ac-gate.json','evidence':{name:list(expected) for name,(_,expected) in ac_markers.items()},'complex_fixture_budgets':{'max_expansions':4000000,'max_retained_bytes':2147483648},'defaults_unchanged':True,'grants_image_approval':False},
 'encoded_operand_mutations':{'seed':'0x4d55544154455631','cases':mcases,'accepted_and_oracle_checked':maccepted,'rejected':mrejected},
 'speculation_assertion_gate':{'complete':acceptance['v1_step_3_complete'],'evidence':{name:list(expected) for name,(_,expected) in be_markers.items()},'checkpoint':'reports/v1-step3-be-gate.json','grants_image_approval':False},
 'remaining':['independent V1 cycle/event engine and differential conformance'],
 'regression_stages_passed':len(acceptance['checks']),
 'legacy_compiler_defaults_unchanged':True,'legacy_execution_semantics_unchanged':True,'rtl_unchanged':True,
 'oracle_log_sha256':hashlib.sha256(log.encode()).hexdigest(),
 'source_sha256':source_hashes,
}
if not acceptance['v1_full_verifier_complete']:
    report['remaining'].insert(0,'final full-verifier acceptance')
(root/'reports/v1-verifier-progress.json').write_text(json.dumps(report,indent=2)+'\n')
(root/'reports/v1-verifier-oracle.log').write_text(log)
print(f'Verifier evidence: {schedules} independent schedules and {mcases} mutations')
