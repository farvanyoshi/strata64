#!/usr/bin/env python3
"""Produce the source-bound audit report and check closed-gate qualification."""
from pathlib import Path
import argparse
import hashlib,json,subprocess
from audit_evidence import (
    bound_rust_log, load_json, local_memory_reviews, register_reviews, reviews, speculation_reviews,
)
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--qualify', action='store_true',
                    help='exit unsuccessfully if any verifier audit obligation remains open')
args = parser.parse_args()
root=Path(__file__).resolve().parents[1]
declaration=json.loads((root/'audits/verifier-obligations.json').read_text())
inventory=json.loads((root/'build/v1-opcode-inventory.json').read_text())
log=(root/'build/check-v02.log').read_bytes()
manifest=load_json(root/'audits/verifier-system-evidence.json')
a=json.loads((root/'build/acceptance-report.json').read_text())
assert all(c['passed'] for c in a['checks']) and len(a['checks'])>=36
assert not a['v1_verifier_approval_available'] and not a['v1_full_verifier_complete']
rust_log=bound_rust_log(root,a)
reviewed=reviews(root,declaration['rows'],manifest,rust_log)
register_reviewed=register_reviews(root,declaration,rust_log)
assert len(register_reviewed)==a['v1_register_audit_rows']
memory_reviewed=local_memory_reviews(root,declaration,rust_log)
assert len(memory_reviewed)==a['v1_local_memory_audit_rows']
assert not (set(memory_reviewed) & (set(register_reviewed) | set(reviewed)))
speculation_reviewed=speculation_reviews(
    root,declaration,load_json(root/'audits/verifier-speculation-evidence.json'),rust_log,
)
assert len(speculation_reviewed)==a['v1_speculation_audit_rows']
assert not (set(speculation_reviewed) & (set(memory_reviewed) | set(register_reviewed) | set(reviewed)))
reviewed.update(speculation_reviewed)
assert declaration['catalog_sha256']==inventory['catalog_sha256']
marker=f"V1_OPCODE_INVENTORY opcodes=163 active_opcodes={inventory['active_opcodes']} cases={inventory['cases']} active_cases={inventory['active_cases']} final_gate=false".encode()
assert marker.decode() in rust_log
assert 'false_guards_and_cancelled_bundles_do_not_supply_active_evidence ... ok' in rust_log
binding=a['acceptance_input_binding']
for name,value in binding['inputs'].items():assert hashlib.sha256((root/name).read_bytes()).hexdigest()==value,name
source={r['opcode']:r for r in inventory['rows']}
assert len(source)==163
catalog=json.loads((root/'isa/v1/isa.json').read_text())
types=catalog['types']
for row in declaration['rows']:
    if row['kind']=='opcode':candidates=source[row['scope']]['positive_cases']
    elif row['kind']=='typed-mode':
        scope=row['scope'];candidates=[c for c in source[scope['opcode']]['positive_cases'] if len(c['encoded_words'])>1 and c['encoded_words'][1]&15==types[scope['type']] and (c['encoded_words'][1]>>16)&15==scope['mode']]
    elif row['kind']=='conversion':
        scope=row['scope'];candidates=[c for c in source['vcvt']['positive_cases'] if len(c['encoded_words'])>1 and c['encoded_words'][1]&15==types[scope['source']] and (c['encoded_words'][1]>>4)&15==types[scope['destination']]]
    else:candidates=[]
    row['positive_evidence']=[{'fixture':'src/v1/verify/coverage_tests.rs','encoded_words':c['encoded_words'],'checked_sites':c['checked_sites']} for c in candidates if c['active_non_cancelled']]
    row['pending_fixture_reasons']=sorted(set(c['pending_reason'] for c in candidates if not c['active_non_cancelled']))
    # Active issue alone does not establish implicit effects, adversarial behavior,
    # or independent system coverage. No automatic audit completion promotion.
    assert row['audit_complete'] is False
    if row['id'] in reviewed:
        review=reviewed[row['id']]
        row.update(enforcement=review['enforcement'], independent_checking=review['independent_checking'],
                   conservative_limits=review['limits'], audit_complete=True)
        if 'effect_assertion' in review:
            row['effect_assertion']=review['effect_assertion']
        for role,evidence in review['evidence'].items():
            row[f'{role}_evidence']=evidence
    elif row['id'] in register_reviewed:
        ref=register_reviewed[row['id']]
        row.update(
            audit_complete=True,
            positive_evidence=[dict(ref, assertion='Active encoded issue, exact physical destinations and cycle reservations with an earliest legal consumer')],
            negative_evidence=[dict(ref, assertion='Unreadable operands, occupied destinations, excess slots or ports, and guard/poison alternatives')],
            checker_evidence=[dict(ref, assertion='Independently checked reachable states reject omitted pending destinations or port reservations')],
        )
    elif row['id'] in memory_reviewed:
        ref=memory_reviewed[row['id']]
        row.update(
            audit_complete=True,
            positive_evidence=[dict(ref, assertion='Active encoded memory issue with exact byte footprint and physical post/load destinations at independent latencies')],
            negative_evidence=[dict(ref, assertion='False guards suppress effects; overlap and invalid addresses cancel both memory and base updates; illegal schedules and encodings reject')],
            checker_evidence=[dict(ref, assertion='Checked transitions preserve exact readiness and port reservations; certificates that drop them reject')],
        )
    elif row['id'] in manifest['pending']:
        row['pending_review']=manifest['pending'][row['id']]

pending = [row['id'] for row in declaration['rows'] if not row['audit_complete']]
report={
 'scope':'final verifier acceptance in progress; system, register, local memory and speculation evidence',
 'full_verifier_complete':False,'production_approval_enabled':False,
 'source_commit':subprocess.check_output(['git','rev-parse','HEAD'],cwd=root,text=True).strip(),
 'declared_obligations':len(declaration['rows']),'audited_complete_obligations':sum(r['audit_complete'] for r in declaration['rows']),
 'opcodes':163,'active_opcodes':inventory['active_opcodes'],'cases':inventory['cases'],'active_cases':inventory['active_cases'],
 'acceptance_checkpoint_sha256':a['acceptance_checkpoint_sha256'],
 'source_sha256':a['source_sha256'],'acceptance_input_binding':binding,
 'acceptance_log_sha256':hashlib.sha256(log).hexdigest(),
 'inventory_sha256':hashlib.sha256((root/'build/v1-opcode-inventory.json').read_bytes()).hexdigest(),
 'system_audit':a['v1_system_audit'],
 'register_audit_rows':len(register_reviewed),
 'local_memory_audit_rows':len(memory_reviewed),
 'speculation_audit_rows':len(speculation_reviewed),
 'qualification': {'passed': not pending, 'pending_rows': pending},
 'resume_stage_count':a['reused_stage_count'],'acceptance_stages':len(a['checks']),
 'remaining':['complete remaining memory, resource, control and implicit-effect audits','enable and validate public approval against the complete audited matrix','Phase 1 executable production, installation and concrete replay/state interfaces','functional interpreter, then independent cycle/event engine, then conformance'],
 'rows':declaration['rows'],
}
(root/'reports/v1-final-audit-progress.json').write_text(json.dumps(report,indent=2)+'\n')
(root/'reports/v1-opcode-inventory.json').write_bytes((root/'build/v1-opcode-inventory.json').read_bytes())
(root/'reports/v1-register-effect-report.json').write_bytes((root/'build/v1-register-effect-report.json').read_bytes())
(root/'reports/v1-local-memory-effect-report.json').write_bytes((root/'build/v1-local-memory-effect-report.json').read_bytes())
print(f"Final audit in progress: {inventory['active_opcodes']}/163 opcodes have active issue evidence; {report['audited_complete_obligations']}/{len(declaration['rows'])} audit rows closed; approval disabled")

if args.qualify and pending:
    parser.exit(1, f'Full verifier qualification pending: {len(pending)} obligations remain open.\n')
