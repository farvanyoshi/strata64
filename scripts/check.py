#!/usr/bin/env python3
"""Run the reproducible offline software/RTL acceptance suite."""
from pathlib import Path
import hashlib
import re
import sys
from acceptance_runner import Runner, atomic_json, digest
from audit_evidence import approval_mode, bound_rust_log, collect_audits, load_json, require
from reference_conformance import REPORT as CONFORMANCE_REPORT, measure as measure_reference_conformance
from v1_approximation_oracle import COMMON_SOURCES, DOMAIN, ENGINE_SOURCES
root=Path(__file__).resolve().parents[1]
paths=sorted([*root.joinpath('src/v1').rglob('*.rs'),*root.joinpath('tests').glob('v1_*.rs'),*root.joinpath('tests/support').glob('v1_*.rs'),root/'src/main.rs',root/'isa/v1/isa.json',root/'isa/v1/reference-profile.json',root/'Cargo.toml',root/'Cargo.lock',root/'scripts/check.py',root/'scripts/test_v1_deployment_cli.py'])
def source_identity():
    return {str(p.relative_to(root)):hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
source_hashes=source_identity()

def numerical_sweep(engine):
    name = f'v1-{engine}-numerical-sweep-report.json'
    destination = root / 'build' / name
    for path in (destination, root / 'reports' / name):
        if not path.is_file():
            continue
        evidence = load_json(path)
        sources = evidence.get('source_sha256', {})
        required_sources = {*COMMON_SOURCES, *ENGINE_SOURCES[engine]}
        if set(sources) != required_sources or any(digest(root / p) != h for p, h in sources.items()):
            continue
        rows = evidence['ranges']
        require(evidence['engine'] == engine and evidence['domain_sweep']
                and evidence['first'] == 0 and evidence['end'] == 2**32
                and [(row['mask'], row['first'], row['end']) for row in rows] == DOMAIN,
                'V1 numerical sweep has incomplete domain coverage')
        require(evidence['numeric_comparisons'] == sum(mask.bit_count() * (hi - lo) for mask, lo, hi in DOMAIN)
                and 0 < sum(row['mpfr'] for row in rows) <= evidence['numeric_comparisons'],
                'V1 numerical sweep counts disagree with its intervals')
        for key in ('mpfr_sha256', 'table_sha256', 'witnesses_sha256'):
            require(len(bytes.fromhex(evidence[key])) == 32, f'malformed V1 numerical sweep {key}')
        if path != destination:
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(path.read_bytes())
        return evidence
    raise SystemExit('Missing current V1 numerical sweep evidence. Run scripts/v1_approximation_oracle.py '
                     f'--mpfr /path/to/libmpfr.so.6 --engine {engine} --sweep --report build/{name}')

numeric_sweeps = {engine: numerical_sweep(engine) for engine in ENGINE_SOURCES}
steps=[['python3','-W','error','scripts/test_acceptance_runner.py'],['python3','scripts/generate_verifier_obligations.py','--check'],['python3','-W','error','scripts/test_audit_evidence.py'],['python3','scripts/check_spec.py'],['python3','scripts/generate_v1.py','--check'],['python3','scripts/test_llvm_include_order.py'],['python3','scripts/build_llvm.py'],['python3','scripts/test_llvm.py'],['python3','scripts/test_regalloc.py'],['python3','scripts/test_llvm_rtl.py'],['python3','scripts/test_calls.py'],['python3','scripts/test_calls_rtl.py'],['python3','scripts/test_linkage.py'],['python3','scripts/test_units.py'],['python3','scripts/test_linkage_rtl.py'],['python3','scripts/test_division.py'],['python3','scripts/test_division_rtl.py'],['python3','scripts/test_native.py'],['python3','scripts/test_prepared.py'],['python3','scripts/test_prepared.py','--counted'],['python3','scripts/test_prepared.py','--counted','--full'],['python3','scripts/test_control_flow.py'],['python3','scripts/test_control_flow.py','--loop-exits','split'],['python3','scripts/test_loop_exits.py'],['python3','scripts/test_control_defaults.py'],['python3','scripts/test_global.py'],['python3','scripts/test_global_rtl.py'],['python3','scripts/generate_isa.py','--check'],['cargo','fmt','--check'],['cargo','clippy','--offline','--all-targets','--','-D','warnings'],['cargo','test','--offline','--','--nocapture'],['python3','scripts/test_v1_deployment_cli.py'],['python3','scripts/test_frontends.py'],['python3','scripts/test_rtl.py'],['python3','scripts/test_core.py'],['python3','scripts/audit_dot.py'],['verilator','--lint-only','-Wall','-Wno-UNUSEDPARAM','-Irtl','--top-module','strata_i1','rtl/strata_i1.sv'],['verilator','--lint-only','-Wall','-Wno-UNUSEDPARAM','-Irtl','--top-module','strata_scalar_core','rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv']]
flags = sys.argv[1:]
assert len(flags) == len(set(flags)) and set(flags) <= {'--resume', '--native-frontends'}, (
    'usage: check.py [--resume] [--native-frontends]'
)
native_frontends = '--native-frontends' in flags
native_tool_probe = None
if native_frontends:
    from test_v1_native_frontends import native_inputs

    def native_tool_probe():
        return {'native_frontend_inputs': native_inputs()}

    steps[steps.index(['python3', 'scripts/test_frontends.py'])].append('--native-frontends')
runner=Runner(root,steps,resume='--resume' in flags,additional_tools=native_tool_probe)
report=runner.run()
assert source_identity()==source_hashes, 'analysis source changed during acceptance'
completed = {
    'profiles': ['reference-scalar', 'rtl-i1', 'rtl-scalar-core', 'rtl-scalar-core-test',
                 'rtl-v1-scalar-fetch', 'rtl-v1-vector-fetch', 'rtl-v1-crypto-fetch', 'rtl-v1-x-fetch',
                 'rtl-v1-typed-vector-fetch', 'rtl-v1-ieee-fetch', 'rtl-v1-full-f-fetch',
                 'rtl-v1-base-fetch', 'rtl-v1-rotating-fetch', 'rtl-v1-store-buffer-fetch',
                 'rtl-v1-poison-fetch', 'rtl-v1-act-fetch', 'rtl-v1-trap-record-fetch',
                 'rtl-v1-handler-fetch', 'rtl-v1-repair-fetch', 'rtl-v1-eret-fetch',
                 'rtl-v1-async-fetch', 'rtl-v1-dma-get-fetch', 'rtl-v1-dma-put-fetch',
                 'rtl-v1-dma-list-fetch', 'rtl-v1-dma-copy-fetch', 'rtl-v1-ifetch-fetch',
                 'rtl-v1-ifetch-activate-fetch', 'rtl-v1-cache-fetch'],
    'full_plan_complete': False,
    'v1_phase_1_complete': False,
    'v1_partial_state_model_replaced': True,
    'v1_state_model_revision': 16,
    'v1_checker_revision': 20,
    'v1_static_handler_policy_complete': True,
    'v1_static_handler_policy_revision': 1,
    'v1_canonical_resume_contracts_complete': True,
    'v1_runtime_resume_validation_complete': True,
    'v1_runtime_capture_adapters_implemented': False,
    'v1_resume_contract_format': 7,
    'v1_independent_inferred_facts_complete': True,
    'v1_architectural_fault_behavior_complete': True,
    'v1_step_2_complete': True,
    'v1_step_3_complete': True,
    'v1_step_3_areas_complete': {'memory_dma_cache': True, 'speculation_bounds': True, 'deployment_resources': True, 'handler_resume': True, 'proof_annotations': True},
    'v1_step_4_implementation_complete': True,
    'v1_reference_engines_complete': False,
    'version': '0.12.0',
    'loop_exits_default': 'split',
    'control_flow_default': 'all',
    'native_calls_opt_in': True,
    'allocator_default': 'block-local',
    'source_sha256': source_hashes,
    'acceptance_input_binding': runner.binding,
    'acceptance_checkpoint_sha256': digest(runner.checkpoint),
    'reused_stage_count': runner.reused,
    'checks': report,
}
matrix = load_json(root / 'audits/verifier-obligations.json')
rust_log = bound_rust_log(root, completed)
audits = collect_audits(root, matrix, rust_log)
for group in ('register', 'local_memory', 'speculation', 'resource_control'):
    completed[f'v1_{group}_audit_rows'] = len(audits[group])
system_ids = {
    row['id'] for row in matrix['rows']
    if row['kind'] in {'system', 'required-dynamic-check'}
}
completed['v1_system_audit'] = {
    'complete': system_ids == set(audits['system']),
    'reviewed_rows': len(audits['system']),
    'declared_rows': len(system_ids),
}
covered = set().union(*audits.values())
qualified = covered == {row['id'] for row in matrix['rows']}
enabled = approval_mode(root, rust_log)
if enabled:
    require(qualified, 'public verifier approval requires every declared obligation')
if qualified:
    inventory = load_json(root / 'build/v1-opcode-inventory.json')
    require(inventory['catalog_sha256'] == matrix['catalog_sha256']
            and inventory['active_opcodes'] == matrix['opcode_count'],
            'qualification requires active final-byte evidence across the catalog')
completed['v1_verifier_qualified'] = qualified
completed['v1_full_verifier_complete'] = qualified and enabled
completed['v1_verifier_approval_available'] = enabled
phase_1_tests = (
    'object_and_link_cli_emit_a_verifiable_strata04_image',
    'final_link_derives_control_and_data_and_verifies_exact_bytes',
    'replacement_and_removal_require_every_context_and_clear_old_permissions',
    'staged_bytes_need_a_live_ticket_and_matching_fresh_approval',
    'replay_rejects_impossible_batches_without_consuming_the_input',
    'checkpoint_binds_consumed_history_and_replays_identical_tail',
    'replay_preserves_confirmed_dma_prefix_across_an_error',
)
interfaces = all(f'test {name} ... ok' in rust_log.splitlines() for name in phase_1_tests)
interfaces = interfaces and 'V1_INSTALL_RESUME_CHECKED' in rust_log.splitlines()
require(interfaces, 'missing passing V1 installation, replay or backend contract evidence')
completed['v1_shared_execution_interfaces_complete'] = interfaces
completed['v1_phase_1_complete'] = completed['v1_full_verifier_complete'] and interfaces
functional_tests = (
    'installed_scalar_reads_old_bundle_values_and_publishes_at_leq_boundary',
    'rotating_writeback_uses_issue_mapping_and_loop_buffer_keeps_exact_timing',
    'encoded_floating_and_approximation_instructions_use_architectural_rounding',
    'earlier_commit_publishes_during_trap_drain',
    'functional_replay_applies_atomic_events_and_restores_waits_and_fabric',
    'switch_owner_can_issue_while_another_contexts_wait_publishes',
)
functional = all(f'test {name} ... ok' in rust_log.splitlines() for name in functional_tests)
require(functional, 'missing passing installed functional interpreter evidence')
completed['v1_functional_interpreter_started'] = functional
memory_tests = (
    'dma_wait_consumes_after_fence_and_services_rounded_publication',
    'outbound_dma_prefix_survives_error_and_overlap_copy_uses_one_snapshot',
    'strided_dma_and_list_dma_use_captured_geometry_and_slot_order',
    'timed_dma_wait_accounts_for_publication_service_at_the_deadline',
    'rejected_dma_boundary_rolls_back_earlier_chunk_in_the_batch',
    'cache_fill_miss_store_and_dirty_flush_obey_exact_visibility',
    'dirty_victim_failure_keeps_old_cache_tag_and_preserves_partial_writeback',
    'cache_replacement_distinguishes_lru_and_round_robin',
    'mailbox_fifo_ack_and_receive_are_distinct_publications',
    'mailbox_delivery_can_survive_a_terminal_send_error',
    'cross_core_release_requires_the_consumed_producer_and_fifo_generation',
    'staged_instruction_bytes_need_a_consumed_dma_and_new_installation',
)
memory_tested = all(f'test {name} ... ok' in rust_log.splitlines() for name in memory_tests)
require(memory_tested, 'missing passing functional DMA, cache, mailbox, remote-local or staging evidence')
completed['v1_functional_memory_increment_tested'] = memory_tested
recovery_tests = (
    'functional_eret_checks_a_quiet_alternate_after_fixed_drain',
    'functional_host_resume_rejects_forged_register_repair_and_stale_revision',
    'functional_interrupt_preserves_explicit_delay_across_handler_cycles',
    'functional_interrupt_latches_dma_at_deadline_before_suspending_publication',
    'functional_handler_discards_failed_mailbox_send_without_retracting_delivery',
    'functional_double_fault_retains_original_suspension',
    'functional_handler_repairs_saved_physical_register_and_retries_cancelled_bundle',
)
recovery_tested = all(f'test {name} ... ok' in rust_log.splitlines() for name in recovery_tests)
require(recovery_tested, 'missing passing functional interrupt, trap or checked resume evidence')
completed['v1_functional_recovery_increment_tested'] = recovery_tested
completed['v1_runtime_capture_adapters_implemented'] = recovery_tested
functional_gate_tests = (
    'functional_resume_preserves_live_and_retires_dead_speculation',
    'functional_trap_retains_speculation_dirty_cache_and_peer_publications',
    'functional_interrupt_defers_during_commit_and_reasserts_after_acknowledge',
    'functional_sha256_matches_padded_abc_state_and_schedule',
    'functional_varint_matches_literal_encodings_and_cancels_overflow',
)
require(all(f'test {name} ... ok' in rust_log.splitlines() for name in functional_gate_tests),
        'missing passing functional cross-feature recovery evidence')
inventory = load_json(root / 'build/v1-opcode-inventory.json')
functional_inventory = f"V1_FUNCTIONAL_INVENTORY opcodes={inventory['active_opcodes']} cases={inventory['cases']}"
require(functional_inventory in rust_log.splitlines()
        and 'test v1::verify::coverage_tests::functional_gate_runs_encoded_opcode_and_mode_inventory ... ok'
        in rust_log.splitlines(), 'missing active installed execution across the V1 inventory')
completed['v1_functional_instruction_coverage'] = {
    'active_opcodes': inventory['active_opcodes'], 'encoded_cases': inventory['cases'],
}
completed['v1_functional_interpreter_complete'] = (
    completed['v1_phase_1_complete'] and functional and memory_tested and recovery_tested)
cycle_tests = (
    'v1_cycle_scalar_bundles_and_fixed_interleave_follow_leq',
    'v1_cycle_preparations_hold_data_and_age_across_control',
    'v1_cycle_rotating_writebacks_keep_physical_destinations',
    'v1_cycle_vector_numeric_pipelines_match_known_result_bits',
    'v1_cycle_dma_publishes_the_inbound_bytes_after_service',
    'v1_cycle_host_retry_checks_the_original_register_capture',
    'cycle_engine_resumes_timed_dma_without_renewing_the_deadline',
    'cycle_engine_discards_failed_send_without_retracting_delivery',
    'cycle_engine_runs_all_eight_reference_contexts_in_both_modes',
    'cycle_engine_activates_only_consumed_verified_staging',
    'cache_fill_miss_store_and_dirty_flush_obey_exact_visibility',
    'cross_core_release_requires_the_consumed_producer_and_fifo_generation',
)
require(all(f'test {name} ... ok' in rust_log.splitlines() for name in cycle_tests),
        'missing cycle pipeline, joint fabric or checked recovery evidence')
require(f"V1_CYCLE_INCREMENT opcodes={inventory['active_opcodes']} cases={inventory['cases']}"
        in rust_log.splitlines()
        and 'test v1::verify::coverage_tests::cycle_increment_runs_installed_opcode_variants ... ok'
        in rust_log.splitlines(), 'missing active cycle-engine opcode evidence')
completed['v1_cycle_increment_tested'] = True
cycle_recovery_tests = (
    'v1_cycle_checked_retry_keeps_live_speculative_origins',
    'v1_cycle_cancelled_bundle_does_not_allocate_an_act_origin',
    'v1_cycle_publishes_split_post_increment_and_wrapped_predicate_pair',
    'functional_trap_retains_speculation_dirty_cache_and_peer_publications',
    'cycle_retries_after_acquiring_a_transferred_remote_object',
    'cycle_return_capture_survives_a_peer_alternate_fetch',
    'cycle_discards_failed_cache_fill_without_replaying_a_dirty_prefix',
    'v1::cycle::exp2::tests::exp2_refinement_has_independent_exact_rounding_witnesses',
)
require(all(f'test {name} ... ok' in rust_log.splitlines() for name in cycle_recovery_tests),
        'missing evidence for V1 cycle recovery and timing increment')
completed['v1_cycle_joint_recovery_increment_tested'] = True
completed['v1_cycle_instruction_coverage'] = {
    'active_opcodes': inventory['active_opcodes'], 'encoded_cases': inventory['cases'],
}
cycle_gate_tests = (
    'v1::verify::ac_tests::cross_core_interrupts_preserve_latched_release_and_original_wait',
    'functional_interrupt_preserves_explicit_delay_across_handler_cycles',
    'v1_cycle_retry_preserves_act_eviction_order_without_retiring_live_results',
    'v1::cycle::denial_tests::refused_receiver_preserves_original_dma_extent_and_cannot_publish',
    'v1_cycle_five_vector_results_publish_before_issue_and_six_are_rejected',
    'v1_cycle_prepared_fetch_copies_every_syllable_across_the_bank_boundary',
    'simulate_v1_cli_requires_approval_and_reports_halt_fault_and_budget',
)
require(all(f'test {name} ... ok' in rust_log.splitlines() for name in cycle_gate_tests),
        'missing checked recovery, timing or CLI evidence for the V1 cycle engine')
require('V1_CYCLE_MEMORY_CONTROL_TIMING cases=28' in rust_log.splitlines()
        and 'V1_REGISTER_EFFECT_AUDIT opcodes=94 cases=479 ' in rust_log,
        'missing independent fixed result timing evidence')
for engine, sweep in numeric_sweeps.items():
    completed[f'v1_{engine}_numerical_sweep'] = {
        'numeric_comparisons': sweep['numeric_comparisons'],
        'mpfr_delegations': sum(row['mpfr'] for row in sweep['ranges']),
        'report_sha256': digest(root / f'build/v1-{engine}-numerical-sweep-report.json'),
    }
completed['v1_cycle_engine_complete'] = completed['v1_functional_interpreter_complete']
conformance = measure_reference_conformance(root, completed, rust_log)
workloads = {'v1-dot', 'v1-matrix', 'v1-workload-varint', 'v1-workload-crypto',
             'v1-workload-dma', 'v1-pointer-chase'}
require(workloads <= set(conformance['witnessed_obligations']),
        'missing execution evidence for a V1 workload')
for engine in numeric_sweeps:
    conformance[f'{engine}_approximation_sweep'] = completed[f'v1_{engine}_numerical_sweep']
conformance['reference_complete'] = not any(
    row['scope'] == 'reference' for row in conformance['open_obligations']
)
completed['v1_reference_engines_complete'] = conformance['reference_complete']
compiler_path = root / 'build/v1-scalar-compiler-report.json'
compiler = load_json(compiler_path)
compiler_digest = digest(compiler_path)
require(compiler_digest == load_json(runner.checkpoint)['artifacts']['build/v1-scalar-compiler-report.json'],
        'V1 scalar compiler evidence is outside the acceptance checkpoint')
require({(case['frontend'], case['allocator']) for case in compiler['cases']} == {
    (frontend, allocator) for frontend in ('c', 'rs')
    for allocator in ('spill-all', 'block-local', 'global')
} and len(compiler['cases']) == 6 and compiler['mc_identical_images'] == 6
        and compiler['machine_identical_images'] == 6
   and compiler['abi_trace_and_memory_checked']
   and compiler['rejections'] == 4, 'incomplete V1 compiler checks')
completed['v1_scalar_compiler'] = {'tested': True, 'report_sha256': compiler_digest}

def checked_stack_arguments(report):
    evidence = report.get('stack_arguments') or {}
    return (
        evidence.get('fixed_argument_counts') == [9, 16, 17]
        and {(case['case'], case['allocator'], case['control'])
             for case in evidence.get('cases', ())} == {
                 ('mixed', 'spill-all', 'baseline'), ('mixed', 'block-local', 'baseline'),
                 ('mixed', 'global', 'all'), ('recursive', 'block-local', 'baseline')
             }
        and len(evidence['cases']) == 4
        and evidence.get('outgoing_exhaustion') == {'cause': 'Data', 'engines': 2}
        and evidence.get('abi_trace_and_memory_checked')
        and evidence.get('mc_identical_images') == evidence.get('machine_identical_images') == 5
    )

native_path = root / 'build/v1-native-compiler-report.json'
native = load_json(native_path)
native_digest = digest(native_path)
require(native_digest == load_json(runner.checkpoint)['artifacts']['build/v1-native-compiler-report.json']
        and {(case['case'], case['allocator']) for case in native['cases']} == {
            ('mixed', 'spill-all'), ('mixed', 'block-local'), ('mixed', 'global'),
            ('recursive', 'block-local')
        }
        and len(native['cases']) == 4 and native['mc_identical_images'] == 5
        and native['machine_identical_images'] == 5
        and native['abi_trace_and_memory_checked']
        and native['stack_exhaustion'] == {'cause': 'Data', 'engines': 2}
        and checked_stack_arguments(native)
        and native['stack_arguments']['legacy_rejection_and_output_preservation']
        and native['stack_arguments']['oversized_record_rejection']
        and native['rejections'] == 3, 'incomplete V1 native compiler evidence')
completed['v1_native_compiler'] = {'tested': True, 'report_sha256': native_digest}
control_path = root / 'build/v1-control-compiler-report.json'
control = load_json(control_path)
control_digest = digest(control_path)
require(control_digest == load_json(runner.checkpoint)['artifacts']['build/v1-control-compiler-report.json']
        and len(control['cases']) == 23 and control['mc_identical_images'] == 23
        and control['machine_identical_images'] == 23
        and control['mc_malformed_output_preserved'] and control['fallback_verified']
        and control['option_rejections'] == 3, 'incomplete V1 control-flow compiler evidence')
completed['v1_control_compiler'] = {'tested': True, 'report_sha256': control_digest}

workload_path = root / 'build/v1-workload-compiler-report.json'
workload_compiler = load_json(workload_path)
workload_digest = digest(workload_path)
artifacts = load_json(runner.checkpoint)['artifacts']
require(workload_digest == artifacts['build/v1-workload-compiler-report.json']
        and set(workload_compiler['verified_images']) == {
            f'{kernel}-{language}' for kernel in
            ('dot', 'matmul', 'varint', 'crc', 'aes', 'dma_copy', 'pointer_chase')
            for language in ('c', 'rs')
        }
        and all(artifacts[f'build/v1-compiled-workloads/{label}.elf'] == image['image_sha256']
                for label, image in workload_compiler['verified_images'].items())
        and workload_compiler['scenarios'] == 54
        and workload_compiler['mc_identical_images'] == 14
        and workload_compiler['machine_identical_images'] == 14
        and workload_compiler['differential_state_trace_and_memory_checked']
        and workload_compiler['rejections'] == 2, 'incomplete V1 workload compiler evidence')
completed['v1_workload_compiler'] = {'tested': True, 'report_sha256': workload_digest}

frontend_path = root / 'build/v1-freestanding-frontend-report.json'
frontend = load_json(frontend_path)
require(digest(frontend_path) == artifacts['build/v1-freestanding-frontend-report.json']
        and frontend['target_sha256'] == runner.binding['inputs']['runtime/targets/strata64-v1.json']
        and frontend['dot_scenarios'] == 24 and frontend['mixed_abi_cases'] == 1
        and frontend['rejections'] == 3 and frontend['engines'] == ['functional', 'cycle']
        and set(frontend['image_sha256']) == {'dot-c.elf', 'dot-rs.elf', 'mixed.elf'},
        'missing V1 freestanding frontend evidence')
completed['v1_freestanding_frontends'] = {
    'tested': True, 'report_sha256': digest(frontend_path),
}

if native_frontends:
    native_path = root / 'build/v1-native-frontend-target-report.json'
    evidence = load_json(native_path)
    patch_files = ('llvm-22.1.8.patch', 'rust-1.98.1.patch')
    require(digest(native_path) == artifacts[str(native_path.relative_to(root))]
            and evidence['completed_both_frontends'] and evidence['mixed_abi']
            and evidence['dot_scenarios'] == 24
            and checked_stack_arguments(evidence)
            and {'freeze.elf', 'native-retry.elf'} <= evidence['images'].keys()
            and evidence['reference_workloads']['scenarios'] == workload_compiler['scenarios']
            and set(evidence['reference_workloads']['images']) == {
                f'{label}.elf' for label in workload_compiler['verified_images']
            }
            and evidence['patches'] == {
                name: runner.binding['inputs'][f'toolchains/native/{name}'] for name in patch_files
            }
            and evidence['tools'] == runner.binding['tools']['native_frontend_inputs'],
            'missing current standalone native frontend evidence')
    completed['v1_native_frontend_targets'] = {
        'tested': True, 'report_sha256': digest(native_path),
    }
    completed['v1_native_stack_arguments'] = {
        'tested': True, 'fixed_argument_counts': native['stack_arguments']['fixed_argument_counts'],
        'compatibility_report_sha256': native_digest,
        'native_report_sha256': digest(native_path),
    }
    loops_path = root / 'build/v1-loop-opt-report.json'
    loops = load_json(loops_path)
    require(digest(loops_path) == artifacts[str(loops_path.relative_to(root))]
            and loops['binary32_scenarios'] == 248 and loops['dma_scenarios'] == 31
            and len(loops['fetched_vector_rtl']) == 6
            and {(row['kernel'], row['length']) for row in loops['fetched_vector_rtl']}
            == {(name, n) for name in ('map_mul-c-native', 'dot-rs-native') for n in (0, 8, 9)}
            and all(row['cycles'] > 0 and row['image_sha256']
                    == loops['binary32'][row['kernel'].removesuffix('-native')+'-vector']['image_sha256']
                    for row in loops['fetched_vector_rtl'])
            and loops['mode_and_fallback_checks']
            and all(loops['binary32'][f'map_mul-{language}-vector']['cycles']
                    < loops['binary32'][f'map_mul-{language}-off']['cycles']
                    for language in ('c', 'rs'))
            and all(loops['dma'][f'matrix-{language}-dma']['cycles'] < loops['dma']['serial']['cycles']
                    for language in ('c', 'rs')), 'missing current V1 loop optimization evidence')
    completed['v1_loop_optimization'] = {'tested': True, 'report_sha256': digest(loops_path)}
    affine_path = root / 'build/v1-affine-dma-report.json'
    affine = load_json(affine_path)
    require(digest(affine_path) == artifacts[str(affine_path.relative_to(root))]
            and affine['scenarios'] == 124 and len(affine['images']) == 20
            and affine['engines'] == ['functional', 'cycle']
            and set(affine['optimized_layouts']) == {
                'row_major', 'reverse_rows', 'padded_panels', 'reverse_panels', 'runtime_stride'
            }
            and set(affine['scalar_fallbacks']) == {'short_affine', 'runtime_short', 'nonlinear'},
            'missing current V1 affine DMA evidence')
    completed['v1_affine_dma'] = {'tested': True, 'report_sha256': digest(affine_path)}

rtl_path = root / 'build/v1-core-synthesis-report.json'
rtl = load_json(rtl_path)
require(digest(rtl_path) == artifacts['build/v1-core-synthesis-report.json']
        and rtl['profile'] == 'rtl-v1-scalar-fetch'
        and rtl['latches'] == rtl['check_problems'] == 0
        and 'test fetched_scalar_hardware_runs_verified_v1_bytes_and_faults ... ok'
        in rust_log.splitlines(), 'missing fetched V1 scalar RTL evidence')
completed['v1_fetched_scalar_rtl'] = {
    'tested': True, 'report_sha256': digest(rtl_path),
}

vector_path = root / 'build/v1-vector-core-synthesis-report.json'
vector = load_json(vector_path)
numeric = re.findall(r'^V1_BINARY32_RTL (\d+) comparisons$', rust_log, re.MULTILINE)
runs = re.findall(r'^V1_VECTOR_RTL (\S+) n=(\d+) cycles=(\d+)$', rust_log, re.MULTILINE)
require(digest(vector_path) == artifacts[str(vector_path.relative_to(root))]
        and vector['profile'] == 'rtl-v1-vector-fetch'
        and vector['latches'] == vector['check_problems'] == 0
        and vector['local_store_banks'] == 4
        and vector['local_read_ports_per_bank'] == 2
        and vector['instruction_read_ports_per_bank'] == 2
        and vector['vector_register_bits'] == 8192 and vector['binary32_lanes'] == 8
        and vector['binary32_arithmetic_latency'] == 4
        and 'test fetched_vector_hardware_matches_both_engines ... ok' in rust_log.splitlines()
        and 'test binary32_pipeline_matches_independent_ieee_arithmetic ... ok' in rust_log.splitlines()
        and len(numeric) == 1 and int(numeric[0]) >= 30_000
        and len(runs) == 3 and {(kernel, int(n)) for kernel, n, _ in runs}
        == {('map_mul-c', n) for n in (0, 8, 9)},
        'missing fetched V1 vector RTL evidence')
completed['v1_fetched_vector_rtl'] = {
    'tested': True, 'report_sha256': digest(vector_path), 'numeric_comparisons': int(numeric[0]),
    'compiled_runs': [{'kernel': kernel, 'length': int(n), 'cycles': int(cycles)}
                      for kernel, n, cycles in runs],
    'native_frontend_runs': loops['fetched_vector_rtl'] if native_frontends else [],
}

crypto_path = root / 'build/v1-crypto-core-synthesis-report.json'
crypto = load_json(crypto_path)
crypto_workloads = workload_compiler['fetched_crypto_rtl']
require(digest(crypto_path) == artifacts[str(crypto_path.relative_to(root))]
        and crypto['profile'] == 'rtl-v1-crypto-fetch'
        and crypto['latches'] == crypto['check_problems'] == 0
        and crypto['local_store_banks'] == 4
        and crypto['instruction_read_ports_per_bank'] == crypto['local_read_ports_per_bank'] == 2
        and crypto['crc32c_units'] == 1 and crypto['crc32c_input_bytes'] == 8
        and crypto['crc32c_latency'] == 2 and crypto['aes_round_latency'] == 3
        and crypto['aes_blocks'] == 2 and crypto['binary32_lanes'] == 8
        and 'test fetched_crypto_pipeline_matches_polynomial_and_round_oracles ... ok'
        in rust_log.splitlines()
        and 'test fetched_crypto_runs_standard_round_trips_and_precise_faults ... ok'
        in rust_log.splitlines()
        and 'V1_CRYPTO_RTL rounds=64 crc_basis=96' in rust_log.splitlines()
        and len(crypto_workloads) == 16
        and {(row['image'], row['input_size']) for row in crypto_workloads} == {
            (f'{kernel}-{lang}', size) for lang in ('c', 'rs')
            for kernel, sizes in (('crc', (0, 7, 8, 9, 15)), ('aes', (0, 1, 2))) for size in sizes
        }
        and all(row['cycles'] > 0
                and row['image_sha256'] == artifacts[f"build/v1-compiled-workloads/{row['image']}.elf"]
                for row in crypto_workloads), 'missing fetched V1 crypto RTL evidence')
completed['v1_fetched_crypto_rtl'] = {
    'tested': True, 'report_sha256': digest(crypto_path),
    'crc_basis_cases': 96, 'aes_round_cases': 64,
    'compiled_runs': crypto_workloads,
}

x_path = root / 'build/v1-x-core-synthesis-report.json'
x_report = load_json(x_path)
x_workloads = workload_compiler['fetched_varint_rtl']
require(digest(x_path) == artifacts[str(x_path.relative_to(root))]
        and x_report['profile'] == 'rtl-v1-x-fetch'
        and x_report['latches'] == x_report['check_problems'] == 0
        and x_report['instruction_read_ports_per_bank'] == x_report['local_read_ports_per_bank'] == 2
        and x_report['sha_units'] == x_report['integer_x_units'] == x_report['bit_permutation_units'] == 1
        and x_report['sha_latency'] == 4 and x_report['vmatchlen_latency'] == 3
        and {'V1_X_SHA256 schedule_words=48 compression_rounds=64',
             'V1_X_BITS inputs=33 byte_prefixes=33',
             'V1_X_VARINT valid_inputs=12 fault_cases=4',
             'test fetched_x_sha256_matches_the_abc_digest_and_schedule ... ok',
             'test fetched_x_bits_and_byte_match_use_independent_oracles ... ok',
             'test fetched_x_varint_handles_boundaries_and_fault_priority ... ok'}
        <= set(rust_log.splitlines())
        and len(x_workloads) == 8
        and {(row['image'], row['scenario']) for row in x_workloads} == {
            (f'varint-{lang}', scenario) for lang in ('c', 'rs')
            for scenario in ('empty', 'mixed', 'truncated', 'overflow')
        }
        and all(row['cycles'] > 0
                and row['image_sha256'] == artifacts[f"build/v1-compiled-workloads/{row['image']}.elf"]
                for row in x_workloads), 'missing complete X RTL evidence')
completed['v1_fetched_x_rtl'] = {
    'tested': True, 'report_sha256': digest(x_path), 'class_opcodes': 15,
    'sha_schedule_words': 48, 'sha_rounds': 64, 'bit_operation_cases': 33,
    'varint_boundary_cases': 12, 'varint_fault_cases': 4, 'compiled_runs': x_workloads,
}

typed_path = root / 'build/v1-typed-vector-core-synthesis-report.json'
typed_report = load_json(typed_path)
typed_workloads = workload_compiler['fetched_typed_vector_rtl']
require(digest(typed_path) == artifacts[str(typed_path.relative_to(root))]
        and typed_report['profile'] == 'rtl-v1-typed-vector-fetch'
        and typed_report['latches'] == typed_report['check_problems'] == 0
        and typed_report['f_slots'] == typed_report['integer_vector_lanes']
        == typed_report['binary32_reduction_lanes'] == 2 and typed_report['binary32_lanes'] == 16
        and {'V1_F_INTEGER widths=6 vector_writebacks=5 issue_operations=8',
             'V1_F_BINARY32 reduction_cases=8 faults=1',
             'test fetched_two_f_slots_execute_the_integer_lane_inventory ... ok',
             'test fetched_f32_order_and_reduction_match_independent_rounding ... ok'}
        <= set(rust_log.splitlines())
        and len(typed_workloads) == 12
        and {(row['image'], row['scenario']) for row in typed_workloads} == {
            (f'{kernel}-{lang}', scenario) for lang in ('c', 'rs')
            for kernel, cases in (('dot', ('terms-0', 'terms-8', 'terms-31')),
                                  ('matmul', ('rows-0-depth-3', 'rows-1-depth-0', 'rows-2-depth-3')))
            for scenario in cases
        }
        and all(row['cycles'] > 0
                and row['image_sha256'] == artifacts[f"build/v1-compiled-workloads/{row['image']}.elf"]
                for row in typed_workloads), 'missing fetched typed-vector RTL evidence')
completed['v1_fetched_typed_vector_rtl'] = {
    'tested': True, 'report_sha256': digest(typed_path), 'issue_operations': 8,
    'simultaneous_vector_writebacks': 5, 'integer_types': 6, 'compiled_runs': typed_workloads,
}

ieee_path = root / 'build/v1-ieee-core-synthesis-report.json'
ieee_report = load_json(ieee_path)
require(digest(ieee_path) == artifacts[str(ieee_path.relative_to(root))]
        and ieee_report['profile'] == 'rtl-v1-ieee-fetch'
        and ieee_report['latches'] == ieee_report['check_problems'] == 0
        and ieee_report['non_f32_arithmetic_lanes'] == 72
        and ieee_report['bf16_dot_lanes'] == 16 and ieee_report['conversion_units'] == 2
        and {'V1_IEEE_ARITHMETIC formats=3 scenarios=12',
             'V1_IEEE_CONVERT type_pairs=100',
             'V1_IEEE_BF16_DOT known_lanes=8',
             'V1_IEEE_F64 direct_comparisons=16960',
             'test fetched_ieee_formats_preserve_fusion_and_format_specific_rounding ... ok',
             'test fetched_ieee_conversion_matches_one_hundred_lane_type_pairs ... ok',
             'test fetched_bf16_dot_preserves_terms_below_the_cancelling_products ... ok',
             'test standalone_ieee64_pipeline_matches_host_arithmetic ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 IEEE arithmetic and conversion evidence')
completed['v1_fetched_ieee_rtl'] = {
    'tested': True, 'report_sha256': digest(ieee_path), 'float_formats': 4,
    'conversion_type_pairs': 100, 'binary64_host_comparisons': 16960,
}

full_f_path = root / 'build/v1-full-f-core-synthesis-report.json'
exp2_path = root / 'build/v1-rtl-exp2-domain-report.json'
full_f = load_json(full_f_path)
exp2 = load_json(exp2_path)
require(digest(full_f_path) == artifacts[str(full_f_path.relative_to(root))]
        and digest(exp2_path) == artifacts[str(exp2_path.relative_to(root))]
        and full_f['profile'] == 'rtl-v1-full-f-fetch'
        and full_f['latches'] == full_f['check_problems'] == 0
        and full_f['reciprocal_lanes'] == full_f['exp2_lanes'] == 16
        and full_f['approximation_latency'] == 6
        and exp2['first_magnitude'] == 0x32800001
        and exp2['exclusive_end_magnitudes'] == [0x43000000, 0x43160000]
        and exp2['nontrivial_inputs'] == 555089918 and exp2['interval_ulp_bound'] == 16
        and exp2['ambiguous_input_bits'] == []
        and exp2['source_sha256'] == {name: runner.binding['inputs'][name] for name in (
            'scripts/generate_rtl_exp2.py', 'scripts/tools/rtl_exp2_audit.cpp',
            'rtl/strata_exp2_constants.svh')}
        and {'V1_F_APPROX reciprocal_inputs=10250 exp2_mpfr_inputs=7431',
             'V1_F_APPROX_FOCUS f_slots=2 latency=6 faults=1',
             'test approximation_pipelines_match_integer_midpoints_and_mpfr ... ok',
             'test fetched_f_approximations_obey_six_cycle_results_and_fault_drain ... ok'}
        <= set(rust_log.splitlines()), 'missing exact approximation RTL evidence')
completed['v1_fetched_full_f_rtl'] = {
    'tested': True, 'report_sha256': digest(full_f_path), 'class_opcodes': 32,
    'exp2_domain_report_sha256': digest(exp2_path),
    'exp2_nontrivial_inputs': exp2['nontrivial_inputs'], 'exp2_mpfr_witnesses': 7431,
    'reciprocal_and_root_inputs_each': 10250, 'approximation_latency': 6,
}

base_path = root / 'build/v1-base-core-synthesis-report.json'
base_rtl = load_json(base_path)
base_profile = load_json(root / 'profiles/rtl-v1-base-fetch.json')
opcodes = load_json(root / 'isa/v1/isa.json')['instructions']
operations = set(base_profile['instructions'])
ordinary_local = {op['name'] for op in opcodes if op['format'] in {'mem', 'vmem', 'gather'}
                  and op['name'] not in {'ld.s', 'ld.a', 'ld.c', 'ld.sa', 'st.s'}}
integer_ops = {op['name'] for op in opcodes if op['cls'] == 1
               and op['name'] not in {'mov.sr', 'mov.rs'}}
require(digest(base_path) == artifacts[str(base_path.relative_to(root))]
        and base_rtl['profile'] == base_profile['profile']
        and base_rtl['latches'] == base_rtl['check_problems'] == 0
        and base_rtl['gather_ports_per_bank'] == 16
        and base_rtl['local_read_ports_per_bank'] == 18
        and base_rtl['gather_latency'] == 5
        and len(ordinary_local) == base_profile['normal_local_operations'] == 14
        and len(integer_ops) == base_profile['integer_opcodes'] == 50
        and (ordinary_local | integer_ops) <= operations
        and {'V1_BASE_INTEGER class_opcodes=50 compare_modes=4',
             'V1_BASE_MEMORY widths=4 unextended_post=true signed_descriptors=true faults=1',
             'V1_BASE_GATHER simultaneous_writebacks=4 gather_slots=2 lanes=8 faults=2',
             'test fetched_extended_integer_and_predicates_read_the_preissue_bank ... ok',
             'test fetched_local_scalar_addresses_split_post_and_load_writeback ... ok',
             'test fetched_dual_gather_has_no_bank_stalls_and_drains_before_fault_service ... ok',
             'test base_serializer_refuses_reserved_integer_and_address_operands ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 integer and local memory evidence')
completed['v1_fetched_base_rtl'] = {
    'tested': True, 'report_sha256': digest(base_path), 'integer_opcodes': 50,
    'ordinary_local_opcodes': 14, 'local_read_ports_per_bank': 18,
    'gather_latency': 5, 'gather_offsets_per_slot': 8, 'simultaneous_memory_writebacks': 4,
}

rotate_path = root / 'build/v1-rotating-core-synthesis-report.json'
rotate_rtl = load_json(rotate_path)
require(digest(rotate_path) == artifacts[str(rotate_path.relative_to(root))]
        and rotate_rtl['profile'] == 'rtl-v1-rotating-fetch'
        and rotate_rtl['latches'] == rotate_rtl['check_problems'] == 0
        and rotate_rtl['rotation_bits'] == 6
        and rotate_rtl['epilogue_bits'] == rotate_rtl['issue_counter_bits'] == 64
        and {'V1_ROTATE_COUNTERS rotation_modulus=64 epilogue=true stage_predicates=8',
             'V1_ROTATE_PIPELINES delayed_memory_integer_float_x=true latencies=4',
             'V1_ROTATE_SPECIAL branch_alias=true wrapped_predicate_pair=true',
             'V1_ROTATE_CANCEL cause=data pending_physical_write=true',
             'test rotating_hardware_counts_epilogue_and_injects_new_logical_stage_zero ... ok',
             'test rotating_hardware_binds_all_pipeline_destinations_before_rotating ... ok',
             'test rotating_hardware_checks_user_special_aliases_and_wrapped_predicate_pairs ... ok',
             'test cancelled_rotating_branch_retains_mapping_until_prior_writes_drain ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 rotation evidence')
completed['v1_fetched_rotating_rtl'] = {
    'tested': True, 'report_sha256': digest(rotate_path), 'rotation_bits': 6,
    'epilogue_bits': 64, 'stage_predicates': 8, 'delayed_physical_writebacks': True,
}

ssb_path = root / 'build/v1-store-buffer-core-synthesis-report.json'
ssb_rtl = load_json(ssb_path)
require(digest(ssb_path) == artifacts[str(ssb_path.relative_to(root))]
        and ssb_rtl['profile'] == 'rtl-v1-store-buffer-fetch'
        and ssb_rtl['latches'] == ssb_rtl['check_problems'] == 0
        and ssb_rtl['store_buffer_entries'] == ssb_rtl['commit_cycles'] == 16
        and ssb_rtl['commit_service_words_per_cycle'] == 1
        and {'V1_SSB_FORWARD scalar_vector_gather=true ordered_publications=3 latency=16',
             'V1_SSB_FAULT retained_epoch=true commit_drain=true',
             'V1_SSB_CAPACITY entries=16 empty_commit=true guarded_pair_outcomes=2',
             'test store_buffer_forwards_scalar_vector_and_gather_snapshots ... ok',
             'test store_buffer_reserves_sixteen_services_for_full_and_empty_commits ... ok',
             'test store_buffer_cancels_faulted_appends_and_drains_earlier_commits ... ok',
             'test verifier_rejects_store_epoch_resource_conflicts_before_rtl_loading ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 store-buffer evidence')
completed['v1_fetched_store_buffer_rtl'] = {
    'tested': True, 'report_sha256': digest(ssb_path), 'entries': 16, 'commit_cycles': 16,
    'word_services_per_cycle': 1, 'forwarding': ['scalar', 'vector', 'gather'],
}

poison_path = root / 'build/v1-poison-core-synthesis-report.json'
poison_rtl = load_json(poison_path)
require(digest(poison_path) == artifacts[str(poison_path.relative_to(root))]
        and poison_rtl['profile'] == 'rtl-v1-poison-fetch'
        and poison_rtl['latches'] == poison_rtl['check_problems'] == 0
        and poison_rtl['scalar_poison_bits'] == 64 and poison_rtl['vector_poison_bits'] == 32
        and poison_rtl['failed_speculative_load_cycles'] == 3
        and {'V1_POISON_ARITHMETIC scalar_outputs=10 vector_outputs=4 varints=3',
             'V1_POISON_CHECK clean_taken_false_guard=true',
             'V1_POISON_ROTATION delayed_physical_destinations=2',
             'V1_POISON_FAULT both_m_slot_orders=true',
             'test poison_flows_through_latency_paths_without_numeric_faults ... ok',
             'test speculative_check_selects_precise_recovery_without_consuming_origin ... ok',
             'test failed_speculative_loads_bind_poison_to_preissue_physical_destinations ... ok',
             'test poisoned_address_fault_takes_precedence_over_later_invalid_subaccess ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 poison evidence')
completed['v1_fetched_poison_rtl'] = {
    'tested': True, 'report_sha256': digest(poison_path), 'scalar_poison_bits': 64,
    'vector_poison_bits': 32, 'failed_load_latency': 3, 'poison_slot_priority_tested': True,
}

act_path = root / 'build/v1-act-core-synthesis-report.json'
act_rtl = load_json(act_path)
require(digest(act_path) == artifacts[str(act_path.relative_to(root))]
        and act_rtl['profile'] == 'rtl-v1-act-fetch'
        and act_rtl['latches'] == act_rtl['check_problems'] == 0
        and act_rtl['act_entries'] == 32 and act_rtl['act_generation_bits'] == 128
        and act_rtl['checked_load_cycles'] == 3
        and {'V1_ACT_RELOAD retained=true partial_overlap=true changed_address=true',
             'V1_ACT_CAPACITY records=32 evictions=2 two_slots=true',
             'V1_ACT_EPOCH buffered_invalidation=true abort_retained=true commit_invalidation=true',
             'V1_ACT_PHYSICAL rotates=true f_x_removal=true cancelled_write_preserves=true',
             'test alias_capture_matches_address_and_reloads_on_partial_overlap ... ok',
             'test alias_capture_evicts_oldest_in_m_slot_order_and_replaces_the_same_owner ... ok',
             'test alias_capture_observes_store_append_abort_and_commit_boundaries ... ok',
             'test alias_capture_removes_only_physical_writers_from_accepted_bundles ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 alias-capture evidence')
completed['v1_fetched_act_rtl'] = {
    'tested': True, 'report_sha256': digest(act_path), 'records': 32, 'generation_bits': 128,
    'checked_load_cycles': 3, 'partial_overlap_and_commit': True,
}

trap_path = root / 'build/v1-trap-record-core-synthesis-report.json'
trap_rtl = load_json(trap_path)
require(digest(trap_path) == artifacts[str(trap_path.relative_to(root))]
        and trap_rtl['profile'] == 'rtl-v1-trap-record-fetch'
        and trap_rtl['latches'] == trap_rtl['check_problems'] == 0
        and trap_rtl['fault_cause_bits'] == 5 and trap_rtl['fault_address_bits'] == 64
        and trap_rtl['trap_vector'] == 0
        and {'V1_TRAP_EXPLICIT cause=10 older_fixed_drain=true retained_epoch=true',
             'V1_TRAP_COMMIT publication=19 fault_detected=4',
             'V1_TRAP_ADDRESS cases=6 lane_priority=true zero_is_valid=true',
             'test architectural_trap_stops_precisely_and_preserves_the_suspended_epoch ... ok',
             'test architectural_trap_drains_the_earlier_commit_to_its_exact_boundary ... ok',
             'test fault_address_identifies_the_relevant_access_in_slot_and_lane_order ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 trap-record evidence')
completed['v1_fetched_trap_record_rtl'] = {
    'tested': True, 'report_sha256': digest(trap_path), 'cause_bits': 5, 'address_bits': 64,
    'trap_vector': 0, 'address_scenarios': 6,
}

handler_path = root / 'build/v1-handler-core-synthesis-report.json'
handler_rtl = load_json(handler_path)
require(digest(handler_path) == artifacts[str(handler_path.relative_to(root))]
        and handler_rtl['profile'] == 'rtl-v1-handler-fetch'
        and handler_rtl['latches'] == handler_rtl['check_problems'] == 0
        and handler_rtl['shadow_register_payload_bits'] == 12800
        and handler_rtl['shadow_register_storage_bits'] in (12736, 12800)
        and handler_rtl['trap_entry_fetch_cycles'] == 1
        and {'V1_HANDLER_BANK retained_store_epoch=true saved_physical_mapping=true',
             'V1_HANDLER_CALL local_native_return=true suspended_preparation_retained=true',
             'V1_HANDLER_DOUBLE_FAULT original_cause_retained=true',
             'V1_HANDLER_DISABLED host_service=true',
             'test supervisor_dispatch_uses_a_clean_trap_bank_and_retains_user_state ... ok',
             'test supervisor_handler_calls_use_its_own_branch_bank ... ok',
             'test fault_in_supervisor_handler_stops_without_redispatch ... ok',
             'test handler_profile_preserves_host_traps_when_tvec_is_zero ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 supervisor dispatch evidence')
completed['v1_fetched_handler_rtl'] = {
    'tested': True, 'report_sha256': digest(handler_path), 'supervisor_regions': 1,
    'shadow_register_payload_bits': 12800,
    'shadow_register_storage_bits': handler_rtl['shadow_register_storage_bits'],
    'trap_entry_fetch_cycles': 1,
    'double_fault_original_state_retained': True,
}

repair_path = root / 'build/v1-repair-core-synthesis-report.json'
repair_rtl = load_json(repair_path)
require(digest(repair_path) == artifacts[str(repair_path.relative_to(root))]
        and repair_rtl['profile'] == 'rtl-v1-repair-fetch'
        and repair_rtl['latches'] == repair_rtl['check_problems'] == 0
        and repair_rtl['repair_selector_bits'] == 10
        and repair_rtl['restart_boundary_bitmap_bits'] == 32768
        and {'V1_REPAIR_BANKS scalar_vector_predicate_control=true act_and_preparation_invalidated=true',
             'V1_REPAIR_RESTART canonical_bundle_bitmap=true extension_rejected=true',
             'V1_REPAIR_FAULT invalid_writes=4 saved_state_retained=true',
             'test supervisor_window_repairs_physical_saved_registers_and_retires_old_identities ... ok',
             'test supervisor_window_faults_do_not_change_the_saved_bank ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 repair-window evidence')
completed['v1_fetched_repair_rtl'] = {
    'tested': True, 'report_sha256': digest(repair_path), 'selector_bits': 10,
    'restart_boundary_bitmap_bits': 32768, 'checked_eret': False,
}

eret_path = root / 'build/v1-eret-core-synthesis-report.json'
eret_rtl = load_json(eret_path)
require(digest(eret_path) == artifacts[str(eret_path.relative_to(root))]
        and eret_rtl['profile'] == 'rtl-v1-eret-fetch'
        and eret_rtl['latches'] == eret_rtl['check_problems'] == 0
        and eret_rtl['resume_epoch_bits'] == 128
        and eret_rtl['resume_boundary_cycle_bits'] == 64
        and eret_rtl['eret_fetch_cycles'] == 1
        and {'V1_ERET_RETRY repaired_register=true original_bundle_reissued=true drained_scalar_vector=true physical_trap_stack=true',
             'V1_ERET_ALTERNATE disjoint_handler_bank=true fetch_cycles=1 stale_grants_held=true',
             'V1_ERET_DENIED mismatched_capture=true cycle_and_pc_held=true',
             'test verified_return_retries_a_cancelled_bundle_after_register_repair ... ok',
             'test verified_quiet_alternate_restores_user_bank_and_fetches_after_one_cycle ... ok',
             'test verifier_denies_a_mismatched_live_return_capture ... ok',
             'test checked_return_projection_rejects_missing_provenance_capture ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 checked return evidence')
completed['v1_fetched_eret_rtl'] = {
    'tested': True, 'report_sha256': digest(eret_path), 'resume_epoch_bits': 128,
    'eret_fetch_cycles': 1, 'retry_and_quiet_alternate': True, 'live_resource_resume': False,
}

async_path = root / 'build/v1-async-core-synthesis-report.json'
async_rtl = load_json(async_path)
require(digest(async_path) == artifacts[str(async_path.relative_to(root))]
        and async_rtl['profile'] == 'rtl-v1-async-fetch'
        and async_rtl['latches'] == async_rtl['check_problems'] == 0
        and async_rtl['async_tags'] == 16
        and async_rtl['generation_bits'] == 128
        and async_rtl['global_request_ports'] == 2 and async_rtl['global_response_ports'] == 1
        and async_rtl['wait_result_ports'] == 1
        and async_rtl['wait_countdown_bits'] == 64
        and async_rtl['irreversible_result_bits'] == 16
        and {'V1_ASYNC_WAIT dual_submit=true fence_retains_tags=true same_boundary_bypass=true stale_responses_held=true',
             'V1_ASYNC_FAILURE terminal_tag_retained=true failed_wait_unpublished=true exact_drain=true',
             'V1_ASYNC_CAPACITY tags=16 shared_region=true same_cycle_tag_reuse=true',
             'V1_ASYNC_TIMED schedules=3 wait_cycles=[8,11,15] data_hidden=true',
             'V1_ASYNC_TIMED_FAULT deadline_cycle=7 retained_pending_and_terminal_tags=true',
             'V1_ASYNC_ATOMICS store=true add=true swap=true cas_match_and_miss=true ordered_publications=4',
             'V1_ASYNC_WRITE_ERROR completed_store_preserved=true failed_atomic_unpublished=true',
             'test global_address_fault_cancels_the_other_memory_slot_and_integer_result ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 global-memory evidence')
completed['v1_fetched_async_rtl'] = {
    'tested': True, 'report_sha256': digest(async_path), 'tags': 16,
    'dual_submit': True, 'same_boundary_wait_bypass': True, 'modes': ['F', 'T'],
    'ordered_stores_and_atomics': True,
}

dma_get_path = root / 'build/v1-dma-get-core-synthesis-report.json'
dma_get_rtl = load_json(dma_get_path)
require(digest(dma_get_path) == artifacts[str(dma_get_path.relative_to(root))]
        and dma_get_rtl['profile'] == 'rtl-v1-dma-get-fetch'
        and dma_get_rtl['latches'] == dma_get_rtl['check_problems'] == 0
        and dma_get_rtl['dma_slots'] == 2 and dma_get_rtl['dma_service_bytes_per_cycle'] == 32
        and dma_get_rtl['dma_geometry_units'] == 1
        and dma_get_rtl['dma_staging_bits'] == 16*524288
        and dma_get_rtl['dma_debug_shadow_bits'] == 8*524288
        and dma_get_rtl['dma_wait_countdown_bits'] == 64
        and {'V1_DMA_GET early_and_late=true private_prefix=true final_byte_bypass=true ordered_store=true error_lease=true',
             'V1_DMA_TIMED early_hidden=true exact_deadline=true partial_service_hidden_on_timeout=true',
             'V1_DMA_TWO_TAGS concurrent_leases=true same_cycle_reuse=true ordered_responses=true stale_rejected=true',
             'V1_DMA_2D positive_negative_zero_strides=true packed_publication=true',
             'test fetched_2d_dma_rejects_invalid_geometry_before_reserving_a_tag ... ok',
             'test verifier_rejects_unbounded_2d_dma_geometry_before_loading ... ok',
             'test fetched_zero_dma_reserves_and_consumes_without_touching_addresses ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 inbound DMA evidence')
completed['v1_fetched_dma_get_rtl'] = {
    'tested': True, 'report_sha256': digest(dma_get_path), 'tags': [0, 1],
    'service_bytes_per_cycle': 32, 'modes': ['F', 'T'], 'atomic_visibility': True,
    'signed_stride_2d': True,
}

dma_put_path = root / 'build/v1-dma-put-core-synthesis-report.json'
dma_put_rtl = load_json(dma_put_path)
require(digest(dma_put_path) == artifacts[str(dma_put_path.relative_to(root))]
        and dma_put_rtl['profile'] == 'rtl-v1-dma-put-fetch'
        and dma_put_rtl['latches'] == dma_put_rtl['check_problems'] == 0
        and dma_put_rtl['dma_slots'] == 2 and dma_put_rtl['dma_service_bytes_per_cycle'] == 32
        and dma_put_rtl['dma_source_read_ports_per_bank'] == 2
        and dma_put_rtl['dma_confirmed_bytes_bits'] == 128
        and {'V1_DMA_PUT signed_alignment=true exact_prefix=true timed_deadline=true',
             'V1_DMA_DUPLEX shared_cycle_capacity=true same_boundary_read_forwarding=true',
             'test outbound_dma_publishes_exact_chunks_and_fault_prefixes ... ok',
             'test inbound_wait_shares_capacity_and_forwards_its_final_write_to_put ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 outbound DMA evidence')
completed['v1_fetched_dma_put_rtl'] = {
    'tested': True, 'report_sha256': digest(dma_put_path), 'tags': [0, 1],
    'service_bytes_per_cycle': 32, 'modes': ['F', 'T'],
    'exact_outbound_prefix': True, 'shared_service': True,
}

dma_list_path = root / 'build/v1-dma-list-core-synthesis-report.json'
dma_list_rtl = load_json(dma_list_path)
require(digest(dma_list_path) == artifacts[str(dma_list_path.relative_to(root))]
        and dma_list_rtl['profile'] == 'rtl-v1-dma-list-fetch'
        and dma_list_rtl['latches'] == dma_list_rtl['check_problems'] == 0
        and dma_list_rtl['dma_slots'] == 2 and dma_list_rtl['dma_service_bytes_per_cycle'] == 32
        and dma_list_rtl['dma_source_read_ports_per_bank'] == 2
        and dma_list_rtl['dma_list_read_ports_per_bank'] == 1
        and dma_list_rtl['dma_confirmed_bytes_bits'] == dma_list_rtl['dma_confirmed_blocks_bits'] == 128
        and {'V1_DMA_GATHER descriptor_order=true leased_list=true invalid_entry=true atomic_publication=true',
             'V1_DMA_SCATTER duplicate_order=true block_tails=true confirmed_bytes_and_blocks=true',
             'V1_DMA_LIST_PAIR shared_read_lease=true same_cycle_service=true ordered_handoff=true',
             'test gathered_descriptors_validate_before_atomic_publication ... ok',
             'test scatter_preserves_row_order_and_counts_only_complete_blocks ... ok',
             'test gather_and_scatter_share_a_live_descriptor_read_lease ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 DMA list evidence')
completed['v1_fetched_dma_list_rtl'] = {
    'tested': True, 'report_sha256': digest(dma_list_path), 'tags': [0, 1],
    'service_bytes_per_cycle': 32, 'modes': ['F', 'T'],
    'checked_descriptors': True, 'ordered_scatter': True, 'separate_bytes_and_blocks': True,
}

dma_copy_path = root / 'build/v1-dma-copy-core-synthesis-report.json'
dma_copy_rtl = load_json(dma_copy_path)
require(digest(dma_copy_path) == artifacts[str(dma_copy_path.relative_to(root))]
        and dma_copy_rtl['profile'] == 'rtl-v1-dma-copy-fetch'
        and dma_copy_rtl['latches'] == dma_copy_rtl['check_problems'] == 0
        and dma_copy_rtl['dma_slots'] == 2 and dma_copy_rtl['dma_copy_geometry_units'] == 1
        and dma_copy_rtl['dma_copy_source_bits'] == 64 and dma_copy_rtl['dma_copy_snapshot_in_fabric']
        and {'V1_DMA_COPY overlap_snapshot=true endpoint_fault=true exact_error_prefix=true',
             'V1_DMA_COPY_SHARED tagged_order=true snapshot_at_first_beat=true independent_local_service=true',
             'test global_copy_snapshots_overlap_and_preserves_its_failed_prefix ... ok',
             'test overlapping_copy_samples_after_older_put_and_uses_no_local_service ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 global DMA copy evidence')
completed['v1_fetched_dma_copy_rtl'] = {
    'tested': True, 'report_sha256': digest(dma_copy_path), 'tags': [0, 1],
    'modes': ['F', 'T'], 'global_overlap_snapshot_tested': True,
    'snapshot_owner': 'trusted fabric',
}

ifetch_path = root / 'build/v1-ifetch-core-synthesis-report.json'
ifetch_rtl = load_json(ifetch_path)
require(digest(ifetch_path) == artifacts[str(ifetch_path.relative_to(root))]
        and ifetch_rtl['profile'] == 'rtl-v1-ifetch-fetch'
        and ifetch_rtl['latches'] == ifetch_rtl['check_problems'] == 0
        and ifetch_rtl['dma_slots'] == 2 and ifetch_rtl['ifetch_geometry_units'] == 1
        and ifetch_rtl['ifetch_split_units'] == ifetch_rtl['instruction_write_ports_per_bank'] == 1
        and ifetch_rtl['ifetch_upload_guard_units'] == 1
        and ifetch_rtl['ifetch_service_data_bits'] == 256
        and not ifetch_rtl['dynamic_activation_implemented']
        and {'V1_IFETCH_PRIVATE early=true late=true timed=true deadline=true error=true',
             'V1_IFETCH_TAGS coexist_local=true reallocation=true stale_epoch=true',
             'V1_IFETCH_BOUNDS full_capacity_end=true empty=true cancelled_bundle=true',
             'V1_IFETCH_GUARD raw_start_held=true native_return=true'}
        <= set(rust_log.splitlines()), 'missing fetched V1 instruction staging evidence')
completed['v1_fetched_ifetch_rtl'] = {
    'tested': True, 'report_sha256': digest(ifetch_path), 'tags': [0, 1],
    'modes': ['F', 'T'], 'staging_sram_tested': True, 'dynamic_activation_implemented': False,
}

activation_path = root / 'build/v1-ifetch-activate-core-synthesis-report.json'
activation_rtl = load_json(activation_path)
require(digest(activation_path) == artifacts[str(activation_path.relative_to(root))]
        and activation_rtl['profile'] == 'rtl-v1-ifetch-activate-fetch'
        and activation_rtl['latches'] == activation_rtl['check_problems'] == 0
        and activation_rtl['dynamic_activation_implemented']
        and activation_rtl['activation_guard_units'] == 1
        and activation_rtl['return_bitmap_banks'] == 2
        and activation_rtl['return_bitmap_total_bits'] == 65536
        and activation_rtl['activation_readback_bits'] == 32
        and activation_rtl['readback_borrows_primary_port']
        and {'V1_FETCHED_ACTIVATION trusted_receipt=true exact_readback=true fresh_epoch=true native_return=true',
             'test fetched_rtl_appends_a_consumed_verified_suffix_and_runs_the_new_return_map ... ok',
             'test same_tag_generation_in_another_epoch_cannot_reanimate_retired_receipts ... ok',
             'test corrupt_evidence_and_compare_failures_leave_activation_retryable ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 staged activation evidence')
completed['v1_fetched_activation_rtl'] = {
    'tested': True, 'report_sha256': digest(activation_path), 'contexts': 1,
    'stopped_verified_suffix': True, 'exact_stage_readback': True, 'epoch_and_permission_switch': True,
}

require({'test profile_counts_issued_bundles_waits_and_visible_dma_bytes ... ok',
         'test profile_rejects_partial_runs_and_unconsumed_events ... ok',
         'test profile_separates_identical_pcs_on_different_cores ... ok',
         'test profile_cli_emits_the_verified_replay_artifact ... ok'}
        <= set(rust_log.splitlines()), 'missing V1 replay profiling evidence')
completed['v1_replay_profiling'] = {
    'tested': True, 'verified_replay': True, 'exact_scenario_binding': True,
    'bundle_wait_and_publication_counters': True,
}

cache_path = root / 'build/v1-cache-core-synthesis-report.json'
cache_rtl = load_json(cache_path)
require(digest(cache_path) == artifacts[str(cache_path.relative_to(root))]
        and cache_rtl['profile'] == 'rtl-v1-cache-fetch'
        and cache_rtl['latches'] == cache_rtl['check_problems'] == 0
        and cache_rtl['dma_slots'] == 2 and cache_rtl['dma_service_bytes_per_cycle'] == 32
        and cache_rtl['cache_entries'] == 2048 and cache_rtl['cache_tag_banks'] == 4
        and cache_rtl['cache_tag_payload_bits'] == 2048 * 64
        and cache_rtl['cache_order_bits'] == 2048 * 10
        and cache_rtl['cache_fill_payload_bits'] == 2 * 32 * 256
        and cache_rtl['local_read_ports_per_bank'] == 5
        and cache_rtl['local_read_ports_with_dma'] == [8] * 4
        and cache_rtl['local_write_ports_with_cache'] == [7] * 4
        and {'test fetched_cache_fill_and_flush_in_both_wait_modes ... ok',
             'test fetched_cache_fill_and_flush_with_eight_kibibytes_local_store ... ok',
             'test fetched_dirty_fill_rejects_stale_epochs_and_generations_after_tag_reuse ... ok',
             'test fetched_failed_cache_replacement_retains_exact_prefix_and_residency ... ok',
             'test fetched_cache_flush_and_ordinary_inbound_share_the_limited_service ... ok'}
        <= set(rust_log.splitlines()), 'missing fetched V1 software-cache evidence')
completed['v1_fetched_cache_rtl'] = {
    'tested': True, 'report_sha256': digest(cache_path), 'contexts': 1,
    'modes': ['F', 'T'], 'shared_dma_tags': 2, 'directory_entries': 2048,
    'exact_writeback_prefix': True, 'consuming_fill_publication': True,
}

conformance_path = root / 'build' / CONFORMANCE_REPORT
atomic_json(conformance_path, conformance)
completed['v1_reference_conformance'] = {
    'harness_tested': True,
    'capacity_and_replay_tested': True,
    'encoded_workloads_tested': True,
    'reference_complete': conformance['reference_complete'],
    'declared_obligations': conformance['declared_obligations'],
    'witnessed_obligations': len(conformance['witnessed_obligations']),
    'open_obligations': len(conformance['open_obligations']),
    'passing_fixtures': conformance['passing_fixtures'],
    'report_sha256': digest(conformance_path),
}
atomic_json(root / 'build/acceptance-report.json', completed)
print('All subset acceptance checks passed. Full platform remains incomplete. See STATUS.md.')
