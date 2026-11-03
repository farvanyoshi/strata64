#!/usr/bin/env python3
"""Publish measured verifier-increment evidence without opening the approval gate."""
from pathlib import Path
import hashlib,json,re,subprocess
root=Path(__file__).resolve().parents[1]
acceptance=json.loads((root/'build/acceptance-report.json').read_text())
assert all(item['passed'] for item in acceptance['checks'])
assert acceptance['v1_phase_1_complete'] is False
assert acceptance['v1_full_verifier_complete'] is False
assert acceptance['v1_verifier_approval_available'] is False
log=subprocess.run(['cargo','test','--offline','--test','v1_verifier_oracle','--','--nocapture'],cwd=root,check=True,text=True,stdout=subprocess.PIPE,stderr=subprocess.STDOUT).stdout
(root/'build/v1-verifier-oracle.log').write_text(log)
oracle=re.search(r'V1_ORACLE cases=(\d+) accepted=(\d+) rejected=(\d+) schedules=(\d+)',log)
mutations=re.search(r'V1_MUTATIONS cases=(\d+) accepted=(\d+) rejected=(\d+)',log)
assert oracle and mutations
cases,accepted,rejected,schedules=map(int,oracle.groups())
mcases,maccepted,mrejected=map(int,mutations.groups())
assert cases==512 and accepted>=256 and rejected>=50 and schedules==accepted*9
assert mcases==256 and maccepted>=50 and mrejected>=50
paths=sorted([*root.joinpath('src/v1').rglob('*.rs'),*root.joinpath('tests').glob('v1_*.rs'),*root.joinpath('tests/support').glob('v1_*.rs'),root/'src/main.rs',root/'isa/v1/isa.json',root/'isa/v1/reference-profile.json'])
report={
 'scope':'tested unified V1 analysis increment; not full verifier completion',
 'full_verifier_complete':False,'phase_1_complete':False,'execution_approval_available':False,
 'functional_v1_engine_started':False,'cycle_v1_engine_started':False,
 'supported_solver':'builtin','external_solver_adapter_available':False,'reserved_cargo_feature_only_documented':'external-proof-solver',
 'analysis_limits':{'expansions_default':1000000,'partitions_per_context':4096,'guard_alternatives_per_bundle':256,'speculative_origins_per_value':64,'origins_per_state':64,'dependency_atoms_per_state':4096},
 'checked_foundation':['independently derived supervisor reset initialization','interval/congruence/wrapping domain','physical register and predicate timing','affine offset and speculative dependency provenance','independent invariant initialization,coverage and preservation checking','all four parsed proof kinds validated in their supported builtin forms','local ownership,fixed DMA/list/2D leases,cache reservations and store epochs','fixed-interleave phase envelopes and conservative switch envelopes','separate DMA/commit/fixed-writeback/wait-result service paths','explicit unavailable solver,analysis exhaustion and closed approval diagnostics'],
 'positive_and_negative_evidence':['ordinary dynamic faults remain permitted','fence is nonconsuming','same-bundle new lease conflicts','cache misses,fill/flush,pinning and dirty restrictions','fixed 16-cycle commit and epoch capacity','native/prepared quiet entries','bounds/check identity and predication dependency laundering','counted-loop initialization and preservation','cross-context phase collision and cross-core separation','forged initialization,transfer and circular invariant certificates'],
 'independent_reduced_oracle':{'seed':'0x5354524154415631','programs':cases,'accepted_programs':accepted,'rejected_programs':rejected,'external_delays':list(range(9)),'accepted_concrete_schedules':schedules,'shares_decoder':True,'shares_effects_or_transfer_functions':False,'is_full_execution_engine':False},
 'encoded_operand_mutations':{'seed':'0x4d55544154455631','cases':mcases,'accepted_and_oracle_checked':maccepted,'rejected':mrejected},
 'remaining':['handler/interrupt/repair and suspended-wait contracts; canonical resume digests and validate_resume','remote-local/mailbox ownership handoff and staging permissions','broader symbolic geometry,bounds and loop proofs','precise switch owner analysis beyond conservative universal envelopes','private immutable VerifiedImage approval and combined multi-image analysis','all-family/system transition oracle and complete final gate'],
 'regression_stages_passed':len(acceptance['checks']),
 'legacy_compiler_defaults_unchanged':True,'legacy_execution_semantics_unchanged':True,'rtl_unchanged':True,
 'source_sha256':{str(p.relative_to(root)):hashlib.sha256(p.read_bytes()).hexdigest() for p in paths},
}
(root/'reports/v1-verifier-progress.json').write_text(json.dumps(report,indent=2)+'\n')
(root/'reports/v1-verifier-oracle.log').write_text(log)
print(f'Verifier increment: {schedules} independent schedules and {mcases} mutations; approval gate remains closed')
