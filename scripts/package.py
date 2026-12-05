#!/usr/bin/env python3
"""Package source and checked reports, excluding caches, binaries and netlists."""
from pathlib import Path
import hashlib,json,shutil,subprocess,tarfile
root=Path(__file__).resolve().parents[1]
reports=root/'reports';reports.mkdir(exist_ok=True)
subprocess.run(['python3','scripts/check_spec.py'],cwd=root,check=True)
subprocess.run(['python3','scripts/generate_v1.py','--check'],cwd=root,check=True)
for name in ['acceptance-report.json','rtl-test-report.json','core-test-report.json','synthesis-report.json','core-synthesis-report.json','llvm-test-report.json','llvm-rtl-report.json','regalloc-report.json','calls-test-report.json','calls-rtl-report.json','linkage-test-report.json','units-test-report.json','linkage-rtl-report.json','division-test-report.json','division-rtl-report.json','native-test-report.json','global-test-report.json','global-rtl-report.json','prepared-test-report.json','counted-test-report.json','counted-full-test-report.json','control-flow-test-report.json','control-default-test-report.json','control-flow-split-test-report.json','loop-exits-test-report.json']:
    shutil.copyfile(root/'build'/name,reports/name)
shutil.copyfile(root/'build/check-v02.log',reports/'check.log')
acceptance=json.loads((reports/'acceptance-report.json').read_text())
assert all(item['passed'] for item in acceptance['checks'])
for engine in ('cycle', 'functional'):
    sweep = f'v1-{engine}-numerical-sweep-report.json'
    if f'v1_{engine}_numerical_sweep' in acceptance:
        path = root / 'build' / sweep
        assert hashlib.sha256(path.read_bytes()).hexdigest() == acceptance[f'v1_{engine}_numerical_sweep']['report_sha256']
        shutil.copyfile(path, reports/sweep)
compiler = acceptance.get('v1_scalar_compiler')
native = acceptance.get('v1_native_compiler')
control = acceptance.get('v1_control_compiler')
workload = acceptance.get('v1_workload_compiler')
native_frontends = acceptance.get('v1_native_frontend_targets')
loop_optimization = acceptance.get('v1_loop_optimization')
affine_dma = acceptance.get('v1_affine_dma')
vector_rtl = acceptance.get('v1_fetched_vector_rtl')
crypto_rtl = acceptance.get('v1_fetched_crypto_rtl')
x_rtl = acceptance.get('v1_fetched_x_rtl')
typed_rtl = acceptance.get('v1_fetched_typed_vector_rtl')
ieee_rtl = acceptance.get('v1_fetched_ieee_rtl')
full_f_rtl = acceptance.get('v1_fetched_full_f_rtl')
base_rtl = acceptance.get('v1_fetched_base_rtl')
rotate_rtl = acceptance.get('v1_fetched_rotating_rtl')
ssb_rtl = acceptance.get('v1_fetched_store_buffer_rtl')
poison_rtl = acceptance.get('v1_fetched_poison_rtl')
act_rtl = acceptance.get('v1_fetched_act_rtl')
trap_rtl = acceptance.get('v1_fetched_trap_record_rtl')
handler_rtl = acceptance.get('v1_fetched_handler_rtl')
repair_rtl = acceptance.get('v1_fetched_repair_rtl')
eret_rtl = acceptance.get('v1_fetched_eret_rtl')
async_rtl = acceptance.get('v1_fetched_async_rtl')
dma_get_rtl = acceptance.get('v1_fetched_dma_get_rtl')
dma_put_rtl = acceptance.get('v1_fetched_dma_put_rtl')
dma_list_rtl = acceptance.get('v1_fetched_dma_list_rtl')
dma_copy_rtl = acceptance.get('v1_fetched_dma_copy_rtl')
ifetch_rtl = acceptance.get('v1_fetched_ifetch_rtl')
activation_rtl = acceptance.get('v1_fetched_activation_rtl')
cache_rtl = acceptance.get('v1_fetched_cache_rtl')
combined_dma_release = (dma_copy_rtl and dma_copy_rtl['tested']
                        and not (reports/'v1-fetched-dma-list-checkpoint.json').is_file())
for name, evidence in [('v1-scalar-compiler-report.json', compiler),
                       ('v1-native-compiler-report.json', native),
                       ('v1-control-compiler-report.json', control),
                       ('v1-workload-compiler-report.json', workload),
                       ('v1-core-synthesis-report.json', acceptance.get('v1_fetched_scalar_rtl')),
                       ('v1-freestanding-frontend-report.json', acceptance.get('v1_freestanding_frontends')),
                       ('v1-native-frontend-target-report.json', native_frontends),
                       ('v1-loop-opt-report.json', loop_optimization),
                       ('v1-affine-dma-report.json', affine_dma),
                       ('v1-vector-core-synthesis-report.json', vector_rtl),
                       ('v1-crypto-core-synthesis-report.json', crypto_rtl),
                       ('v1-x-core-synthesis-report.json', x_rtl),
                       ('v1-typed-vector-core-synthesis-report.json', typed_rtl),
                       ('v1-ieee-core-synthesis-report.json', ieee_rtl),
                       ('v1-full-f-core-synthesis-report.json', full_f_rtl),
                       ('v1-base-core-synthesis-report.json', base_rtl),
                       ('v1-rotating-core-synthesis-report.json', rotate_rtl),
                       ('v1-store-buffer-core-synthesis-report.json', ssb_rtl),
                       ('v1-poison-core-synthesis-report.json', poison_rtl),
                       ('v1-act-core-synthesis-report.json', act_rtl),
                       ('v1-trap-record-core-synthesis-report.json', trap_rtl),
                       ('v1-handler-core-synthesis-report.json', handler_rtl),
                       ('v1-repair-core-synthesis-report.json', repair_rtl),
                       ('v1-eret-core-synthesis-report.json', eret_rtl),
                       ('v1-async-core-synthesis-report.json', async_rtl),
                       ('v1-dma-get-core-synthesis-report.json', dma_get_rtl),
                       ('v1-dma-put-core-synthesis-report.json', dma_put_rtl),
                       ('v1-dma-list-core-synthesis-report.json', dma_list_rtl),
                       ('v1-dma-copy-core-synthesis-report.json', dma_copy_rtl),
                       ('v1-ifetch-core-synthesis-report.json', ifetch_rtl),
                       ('v1-ifetch-activate-core-synthesis-report.json', activation_rtl),
                       ('v1-cache-core-synthesis-report.json', cache_rtl)]:
    if evidence and evidence['tested']:
        path = root / 'build' / name
        assert hashlib.sha256(path.read_bytes()).hexdigest() == evidence['report_sha256']
        shutil.copyfile(path, reports/name)
if full_f_rtl and full_f_rtl['tested']:
    name = 'v1-rtl-exp2-domain-report.json'
    path = root / 'build' / name
    assert hashlib.sha256(path.read_bytes()).hexdigest() == full_f_rtl['exp2_domain_report_sha256']
    shutil.copyfile(path, reports/name)
conformance = acceptance.get('v1_reference_conformance')
if conformance and conformance['harness_tested']:
    name = 'v1-reference-conformance-report.json'
    path = root/'build'/name
    assert hashlib.sha256(path.read_bytes()).hexdigest() == conformance['report_sha256']
    evidence = json.loads(path.read_text())
    assert evidence['acceptance_checkpoint_sha256'] == acceptance['acceptance_checkpoint_sha256']
    for path_name, key in [('audits/reference-conformance.json', 'matrix_sha256'),
                           ('docs/spec/conformance.md', 'specification_sha256')]:
        expected = evidence[key]
        assert hashlib.sha256((root/path_name).read_bytes()).hexdigest() == expected
        assert acceptance['acceptance_input_binding']['inputs'][path_name] == expected
    shutil.copyfile(path, reports/name)
for name,digest in acceptance['source_sha256'].items():
    assert hashlib.sha256((root/name).read_bytes()).hexdigest()==digest, f'untested analysis bytes: {name}'
verifier=json.loads((reports/'v1-verifier-progress.json').read_text())
assert verifier['source_sha256']==acceptance['source_sha256'], 'stale verifier evidence'
source=sorted(p for p in root.rglob('*') if p.is_file() and not any(part in ('.git','target','build','reports','__pycache__') for part in p.relative_to(root).parts))
(reports/'source-sha256.txt').write_text(''.join(f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(root)}\n' for p in source))
archive=root.parent/'strata64-source.tar.gz'
with tarfile.open(archive,'w:gz') as tar:
    for p in source+sorted(p for p in reports.iterdir() if p.is_file()):
        tar.add(p,arcname=Path('strata64')/p.relative_to(root))
with tarfile.open(archive) as tar:
    names=tar.getnames()
    for required in ['README.md','STATUS.md','src/interpreter.rs','rtl/strata_scalar_core.sv','reports/core-synthesis-report.json','docs/spec/README.md','isa/v1/isa.json','reports/specification-report.json','docs/reference-v1-progress.md','src/v1/decode.rs','reports/v1-foundation-report.json','docs/external-proof-solver.md','docs/v1-verifier.md','src/v1/verify/analysis.rs','src/v1/verify/state.rs','src/v1/verify/kernel.rs','docs/v1-state-model.md','tests/v1_state_model.rs','tests/support/v1_boundary_oracle.rs','tests/v1_verifier_oracle.rs','reports/v1-verifier-progress.json','reports/v1-state-model-tests.log','docs/v1-invariant-checker.md','src/v1/verify/checker/mod.rs','reports/v1-invariant-checker-tests.log','docs/v1-fault-analysis.md','docs/v1-verification-areas.md','src/v1/verify/checker/resources.rs','reports/v1-step2-gate.json','reports/v1-step2-check.log','reports/v1-step3-summary.md','docs/v1-recovery-evidence.md','src/v1/verify/recovery.rs','docs/v1-resume-contract-design.md']:
        assert 'strata64/'+required in names
    for required in ['src/v1/verify/binding.rs','tests/v1_binding.rs','docs/v1-execution-binding.md']:
        assert 'strata64/'+required in names
    for required in ['src/v1/verify/contracts/mod.rs','src/v1/verify/contracts/encode.rs','src/v1/verify/contracts/tests.rs','tests/v1_resume_contracts.rs','docs/v1-resume-contracts.md','docs/v1-resume-contract-format.md']:
        assert 'strata64/'+required in names
    for path in source+sorted(p for p in reports.iterdir() if p.is_file()):
        member=tar.extractfile(str(Path('strata64')/path.relative_to(root)))
        assert member is not None and hashlib.sha256(member.read()).digest()==hashlib.sha256(path.read_bytes()).digest(),path
    for required in ['src/v1/verify/handler.rs','tests/v1_handler_policy.rs','docs/v1-handler-policy.md']:
        assert 'strata64/'+required in names
    for required in ['src/v1/verify/resume/mod.rs','src/v1/verify/resume/capture.rs','src/v1/verify/resume/policy.rs','src/v1/verify/resume/tests.rs','docs/v1-runtime-resume.md','docs/v1-cache-analysis.md','src/v1/verify/cache_tests.rs','src/v1/verify/ownership.rs','docs/v1-handoff-proofs.md','docs/v1-ac-completion.md','src/v1/verify/ac_tests.rs','src/v1/verify/checker/handoff.rs','reports/v1-step3-ac-gate.json','reports/v1-step3-ac-check.log','src/v1/verify/relations.rs','src/v1/verify/forwarding.rs','src/v1/verify/loop_proofs.rs','src/v1/verify/be_tests.rs','docs/v1-be-completion.md','reports/v1-step3-be-gate.json','reports/v1-step3-be-check.log']:
        assert 'strata64/'+required in names
    for required in ['src/v1/deployment_image.rs','src/v1/verify/approval.rs','tests/v1_multi_image.rs','docs/v1-approval-design.md','scripts/test_v1_deployment_cli.py','reports/v1-step4-gate.json','reports/v1-step4-check.log']:
        assert 'strata64/'+required in names
    step4=json.loads((reports/'v1-step4-gate.json').read_text())
    assert step4['implementation_complete'] and not step4['production_approval_enabled']
    audit=json.loads((reports/'v1-final-audit-progress.json').read_text())
    assert audit['source_sha256']==acceptance['source_sha256']
    assert audit['acceptance_checkpoint_sha256']==acceptance['acceptance_checkpoint_sha256']
    assert audit['full_verifier_complete']==acceptance['v1_full_verifier_complete']
    assert audit['production_approval_enabled']==acceptance['v1_verifier_approval_available']
    if acceptance['v1_functional_interpreter_started']:
        current_checkpoint = 'v1-functional-increment-checkpoint.json'
        if acceptance.get('v1_functional_memory_increment_tested'):
            current_checkpoint = 'v1-functional-memory-checkpoint.json'
            for required in ['reports/v1-functional-increment-checkpoint.json', 'src/v1/functional/cache.rs', 'src/v1/functional/dma.rs', 'src/v1/functional/ownership.rs']:
                assert 'strata64/'+required in names
        if acceptance.get('v1_functional_recovery_increment_tested'):
            current_checkpoint = 'v1-functional-recovery-checkpoint.json'
            for required in ['reports/v1-functional-memory-checkpoint.json', 'src/v1/functional/trap.rs', 'src/v1/functional/resume.rs']:
                assert 'strata64/'+required in names
        if acceptance.get('v1_functional_interpreter_complete'):
            current_checkpoint = 'v1-functional-gate-checkpoint.json'
            for required in ['reports/v1-functional-recovery-checkpoint.json', 'src/v1/functional/provenance.rs']:
                assert 'strata64/'+required in names
        if acceptance.get('v1_cycle_increment_tested'):
            current_checkpoint = 'v1-cycle-increment-checkpoint.json'
            for required in ['reports/v1-functional-gate-checkpoint.json', 'src/v1/cycle/resume.rs',
                             'src/v1/cycle/mod.rs', 'tests/v1_cycle.rs', 'docs/v1-cycle.md']:
                assert 'strata64/'+required in names
        if acceptance.get('v1_cycle_joint_recovery_increment_tested'):
            current_checkpoint = 'v1-cycle-recovery-checkpoint.json'
            for required in ['reports/v1-cycle-increment-checkpoint.json',
                             'src/v1/cycle/provenance.rs', 'src/v1/cycle/exp2.rs',
                             'scripts/v1_approximation_oracle.py']:
                assert 'strata64/'+required in names
        if acceptance.get('v1_cycle_engine_complete'):
            current_checkpoint = 'v1-cycle-gate-checkpoint.json'
            sweep = 'v1-cycle-numerical-sweep-report.json'
            assert hashlib.sha256((reports/sweep).read_bytes()).hexdigest() == acceptance['v1_cycle_numerical_sweep']['report_sha256']
            for required in ['reports/v1-cycle-recovery-checkpoint.json', 'reports/'+sweep,
                             'src/v1/cycle/numerical_audit.rs', 'src/v1/cycle/denial_tests.rs']:
                assert 'strata64/'+required in names
        if conformance and conformance['harness_tested']:
            current_checkpoint = 'v1-reference-conformance-checkpoint.json'
            for required in ['reports/v1-cycle-gate-checkpoint.json',
                             'reports/v1-reference-conformance-report.json',
                             'audits/reference-conformance.json', 'scripts/reference_conformance.py',
                             'tests/support/v1_differential.rs', 'docs/v1-reference-conformance.md']:
                assert 'strata64/'+required in names
            if conformance.get('capacity_and_replay_tested'):
                assert 'strata64/reports/' + current_checkpoint in names
                current_checkpoint = 'v1-reference-capacity-checkpoint.json'
            if conformance.get('encoded_workloads_tested'):
                for required in ['reports/'+current_checkpoint, 'tests/v1_workloads.rs']:
                    assert 'strata64/'+required in names
                current_checkpoint = 'v1-reference-workloads-checkpoint.json'
            if conformance.get('reference_complete'):
                for required in ['reports/'+current_checkpoint, 'tests/v1_numerics.rs',
                                 'reports/v1-functional-numerical-sweep-report.json']:
                    assert 'strata64/'+required in names
                assert evidence['reference_complete'] and all(
                    row['scope'] == 'compiler' for row in evidence['open_obligations']
                )
                current_checkpoint = 'v1-reference-gate-checkpoint.json'
        if compiler and compiler['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-scalar-compiler-report.json',
                             'src/toolchain/v1.rs', 'tests/v1_compiler.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-scalar-compiler-checkpoint.json'
        if native and native['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-native-compiler-report.json',
                             'scripts/test_v1_native.py']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-native-compiler-checkpoint.json'
        if control and control['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-control-compiler-report.json',
                             'scripts/test_v1_control.py']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-control-compiler-checkpoint.json'
        if workload and workload['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-workload-compiler-report.json',
                             'examples/v1-workloads/workloads.c', 'examples/v1-workloads/workloads.rs',
                             'scripts/test_v1_workload_compiler.py']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-workload-compiler-checkpoint.json'
        if native_frontends and native_frontends['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-native-frontend-target-report.json',
                             'docs/v1-native-frontends.md', 'scripts/test_v1_native_frontends.py',
                             'scripts/build_v1_native_frontends.py', 'toolchains/native/llvm-22.1.8.patch',
                             'toolchains/native/rust-1.98.1.patch']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-native-frontend-target-checkpoint.json'
        if loop_optimization and loop_optimization['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-loop-opt-report.json',
                             'docs/v1-loop-optimization.md', 'backend/v1-loop-opt.h',
                             'backend/v1-dma-loop.h', 'tests/v1_loop_opt.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-loop-opt-checkpoint.json'
        if affine_dma and affine_dma['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-affine-dma-report.json',
                             'examples/v1-loop-opt/affine.c', 'examples/v1-loop-opt/affine.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-affine-dma-checkpoint.json'

        if vector_rtl and vector_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-vector-core-synthesis-report.json',
                             'docs/v1-fetched-vector.md', 'profiles/rtl-v1-vector-fetch.json',
                             'rtl/strata_binary32.sv', 'rtl/tb_strata_binary32.sv']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-vector-checkpoint.json'

        if crypto_rtl and crypto_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-crypto-core-synthesis-report.json',
                             'docs/v1-fetched-crypto.md', 'profiles/rtl-v1-crypto-fetch.json',
                             'rtl/strata_crc32c.sv', 'rtl/strata_aes_round.sv']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-crypto-checkpoint.json'

        if x_rtl and x_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-x-core-synthesis-report.json',
                             'docs/v1-fetched-x.md', 'profiles/rtl-v1-x-fetch.json',
                             'rtl/strata_sha256.sv', 'rtl/strata_mask_permute.sv',
                             'rtl/strata_x_integer.sv', 'rtl/v1_leb128.svh', 'tests/v1_fetched_x_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-x-checkpoint.json'

        if typed_rtl and typed_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-typed-vector-core-synthesis-report.json',
                             'docs/v1-fetched-typed-vectors.md', 'profiles/rtl-v1-typed-vector-fetch.json',
                             'rtl/strata_f_issue.sv', 'rtl/strata_f32_reduce.sv',
                             'rtl/strata_vector_integer.sv', 'tests/v1_fetched_f_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-typed-vector-checkpoint.json'

        if ieee_rtl and ieee_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-ieee-core-synthesis-report.json',
                             'docs/v1-fetched-ieee.md', 'profiles/rtl-v1-ieee-fetch.json',
                             'rtl/strata_ieee_pipeline.sv', 'rtl/strata_ieee_vector.sv',
                             'rtl/strata_float_convert.sv', 'rtl/strata_bf16_dot.sv',
                             'tests/v1_fetched_ieee_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-ieee-checkpoint.json'

        if full_f_rtl and full_f_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-full-f-core-synthesis-report.json',
                             'reports/v1-rtl-exp2-domain-report.json', 'audits/v1-rtl-exp2-mpfr.txt',
                             'docs/v1-fetched-full-f.md', 'profiles/rtl-v1-full-f-fetch.json',
                             'rtl/strata_f32_reciprocal.sv', 'rtl/strata_f32_exp2.sv',
                             'rtl/strata_exp2_constants.svh', 'scripts/generate_rtl_exp2.py',
                             'scripts/tools/rtl_exp2_audit.cpp', 'tests/v1_fetched_approximation_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-full-f-checkpoint.json'

        if base_rtl and base_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-base-core-synthesis-report.json',
                             'docs/v1-fetched-base.md', 'profiles/rtl-v1-base-fetch.json',
                             'tests/v1_fetched_base_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-base-checkpoint.json'

        if rotate_rtl and rotate_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-rotating-core-synthesis-report.json',
                             'docs/v1-fetched-rotating.md', 'profiles/rtl-v1-rotating-fetch.json',
                             'rtl/v1_profile_id.svh', 'tests/v1_fetched_rotation_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-rotating-checkpoint.json'

        if ssb_rtl and ssb_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-store-buffer-core-synthesis-report.json',
                             'docs/v1-fetched-store-buffer.md', 'profiles/rtl-v1-store-buffer-fetch.json',
                             'rtl/strata_store_buffer.sv', 'tests/v1_fetched_store_buffer_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-store-buffer-checkpoint.json'

        if poison_rtl and poison_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-poison-core-synthesis-report.json',
                             'docs/v1-fetched-poison.md', 'profiles/rtl-v1-poison-fetch.json',
                             'tests/v1_fetched_poison_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-poison-checkpoint.json'

        if act_rtl and act_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-act-core-synthesis-report.json',
                             'docs/v1-fetched-act.md', 'profiles/rtl-v1-act-fetch.json',
                             'rtl/strata_act.sv', 'tests/v1_fetched_act_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-act-checkpoint.json'

        if trap_rtl and trap_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-trap-record-core-synthesis-report.json',
                             'docs/v1-fetched-trap-record.md', 'profiles/rtl-v1-trap-record-fetch.json',
                             'tests/v1_fetched_trap_record_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-trap-record-checkpoint.json'

        if handler_rtl and handler_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-handler-core-synthesis-report.json',
                             'docs/v1-fetched-handler.md', 'profiles/rtl-v1-handler-fetch.json',
                             'tests/v1_fetched_handler_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-handler-checkpoint.json'

        if repair_rtl and repair_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-repair-core-synthesis-report.json',
                             'docs/v1-fetched-repair.md', 'profiles/rtl-v1-repair-fetch.json',
                             'tests/v1_fetched_handler_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-repair-checkpoint.json'

        if eret_rtl and eret_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-eret-core-synthesis-report.json',
                             'docs/v1-fetched-eret.md', 'profiles/rtl-v1-eret-fetch.json',
                             'src/v1/rtl_scalar/resume.rs', 'tests/v1_fetched_handler_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-eret-checkpoint.json'

        if async_rtl and async_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-async-core-synthesis-report.json',
                             'docs/v1-fetched-async.md', 'profiles/rtl-v1-async-fetch.json',
                             'rtl/strata_async_port.sv', 'rtl/tb_async_fabric.svh',
                             'tests/v1_fetched_async_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-async-checkpoint.json'

        if dma_get_rtl and dma_get_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-dma-get-core-synthesis-report.json',
                             'docs/v1-inbound-dma-staging.md', 'profiles/rtl-v1-dma-get-fetch.json',
                             'rtl/strata_dma_inbound.sv', 'rtl/strata_dma_service_split.sv',
                             'rtl/strata_dma_two_tags.sv', 'rtl/strata_dma_geometry.sv',
                             'rtl/tb_dma_geometry.sv',
                             'tests/v1_fetched_dma_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-dma-get-checkpoint.json'

        if dma_put_rtl and dma_put_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-dma-put-core-synthesis-report.json',
                             'docs/v1-outbound-dma.md', 'profiles/rtl-v1-dma-put-fetch.json',
                             'rtl/strata_dma_read_window.sv', 'rtl/strata_dma_write_progress.sv',
                             'rtl/tb_dma_read_window.sv', 'rtl/tb_dma_write_progress.sv',
                             'tests/v1_fetched_dma_put_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-dma-put-checkpoint.json'

        if dma_list_rtl and dma_list_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-dma-list-core-synthesis-report.json',
                             'docs/v1-dma-lists.md', 'profiles/rtl-v1-dma-list-fetch.json',
                             'rtl/strata_dma_lists.sv', 'rtl/strata_dma_list_cursor.sv',
                             'rtl/strata_dma_list_geometry.sv', 'rtl/strata_dma_list_target.sv',
                             'rtl/tb_dma_lists.sv', 'rtl/tb_dma_list_cursor.sv',
                             'rtl/tb_dma_list_geometry.sv', 'tests/v1_fetched_dma_list_rtl.rs']:
                assert 'strata64/'+required in names
            if not combined_dma_release:
                current_checkpoint = 'v1-fetched-dma-list-checkpoint.json'

        if dma_copy_rtl and dma_copy_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-dma-copy-core-synthesis-report.json',
                             'docs/v1-dma-copy.md', 'profiles/rtl-v1-dma-copy-fetch.json',
                             'rtl/strata_dma_copy_geometry.sv', 'rtl/tb_dma_copy_geometry.sv',
                             'rtl/tb_dma_copy_fabric.svh', 'tests/v1_fetched_dma_copy_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = ('v1-fetched-dma-list-copy-checkpoint.json' if combined_dma_release
                                  else 'v1-fetched-dma-copy-checkpoint.json')

        if ifetch_rtl and ifetch_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-ifetch-core-synthesis-report.json',
                             'docs/v1-ifetch.md', 'profiles/rtl-v1-ifetch-fetch.json',
                             'rtl/strata_ifetch_geometry.sv', 'rtl/strata_ifetch_split.sv',
                             'rtl/strata_ifetch_load_guard.sv', 'tests/v1_fetched_ifetch_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-ifetch-checkpoint.json'

        if acceptance.get('v1_native_stack_arguments', {}).get('tested'):
            for required in ['reports/'+current_checkpoint, 'reports/v1-native-compiler-report.json',
                             'reports/v1-native-frontend-target-report.json',
                             'tests/v1_compiler.rs']:
                assert 'strata64/'+required in names
            for fixture in ('stack-entry.c', 'stack-wide.rs', 'stack-leaf.c',
                            'stack-recursive.c', 'stack-exhaust.c'):
                assert 'strata64/tests/fixtures/v1-stack-arguments/'+fixture in names
            current_checkpoint = 'v1-native-stack-arguments-checkpoint.json'

        if activation_rtl and activation_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-ifetch-activate-core-synthesis-report.json',
                             'docs/v1-fetched-activation.md', 'profiles/rtl-v1-ifetch-activate-fetch.json',
                             'rtl/strata_ifetch_append_guard.sv', 'rtl/tb_ifetch_append_driver.svh',
                             'src/v1/rtl_scalar/activation.rs', 'tests/v1_fetched_activation.rs',
                             'tests/v1_fetched_activation_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-activation-checkpoint.json'
            assert acceptance.get('v1_replay_profiling', {}).get('tested')
            for required in ['docs/v1-replay-profiling.md', 'src/v1/profiling.rs', 'tests/v1_profiling.rs']:
                assert 'strata64/'+required in names

        if cache_rtl and cache_rtl['tested']:
            for required in ['reports/'+current_checkpoint, 'reports/v1-cache-core-synthesis-report.json',
                             'docs/v1-software-cache-rtl.md', 'profiles/rtl-v1-cache-fetch.json',
                             'rtl/strata_dma_cache_tags.sv', 'rtl/strata_sc_lookup.sv',
                             'rtl/strata_sc_transaction.sv', 'tests/v1_fetched_cache_rtl.rs']:
                assert 'strata64/'+required in names
            current_checkpoint = 'v1-fetched-cache-checkpoint.json'

        phase1=json.loads((reports/'v1-phase1-gate.json').read_text())
        assert phase1['v1_phase_1_complete'] and all(c['passed'] for c in phase1['checks'])
        assert hashlib.sha256((reports/'v1-phase1-checkpoint.json').read_bytes()).hexdigest()==phase1['acceptance_checkpoint_sha256']
        for required in [f'reports/{current_checkpoint}', 'reports/v1-phase1-gate.json', 'src/v1/functional/mod.rs', 'tests/v1_functional.rs', 'docs/v1-functional.md']:
            assert 'strata64/'+required in names
    else:
        current_checkpoint = 'v1-phase1-checkpoint.json' if acceptance['v1_phase_1_complete'] else 'v1-final-verifier-checkpoint.json'
    if audit['full_verifier_complete']:
        assert audit['qualification']['passed'] and not audit['qualification']['pending_rows']
        assert audit['audited_complete_obligations']==audit['declared_obligations']
        qualification=json.loads((reports/'v1-qualification-gate.json').read_text())
        assert qualification['v1_verifier_qualified'] and not qualification['v1_verifier_approval_available']
        assert not qualification['v1_full_verifier_complete'] and all(c['passed'] for c in qualification['checks'])
        assert len(qualification['checks'])==len(acceptance['checks'])
        for checkpoint,gate in [('v1-qualification-checkpoint.json',qualification),(current_checkpoint,acceptance)]:
            assert hashlib.sha256((reports/checkpoint).read_bytes()).hexdigest()==gate['acceptance_checkpoint_sha256']
        for required in ['reports/v1-qualification-checkpoint.json','reports/v1-qualification-gate.json','reports/v1-qualification-check.log','reports/v1-final-verifier-checkpoint.json','audits/verifier-resource-control-evidence.json']:
            assert 'strata64/'+required in names
    for required in ['audits/verifier-obligations.json','audits/verifier-system-evidence.json','scripts/audit_evidence.py','scripts/test_audit_evidence.py','src/v1/verify/coverage_tests.rs','src/v1/verify/register_audit.rs','reports/v1-register-effect-report.json','scripts/acceptance_runner.py','scripts/test_acceptance_runner.py','docs/v1-final-acceptance.md','reports/v1-final-audit-progress.json','reports/v1-opcode-inventory.json']:
        assert 'strata64/'+required in names
    if acceptance['v1_phase_1_complete']:
        for required in ['src/v1/image_writer.rs','src/v1/object.rs','src/v1/install.rs','src/v1/execution.rs','docs/v1-installation.md','reports/v1-phase1-checkpoint.json']:
            assert 'strata64/'+required in names
    assert not any('/build/' in name or '/target/' in name or '/.git/' in name for name in names)
print(f'Packaged and verified {len(names)} files: {archive}')

checksum=hashlib.sha256(archive.read_bytes()).hexdigest()
archive.with_name(archive.name+'.sha256').write_text(f'{checksum}  {archive.name}\n')
print(f'Archive SHA-256: {checksum}')
