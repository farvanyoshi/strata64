#!/usr/bin/env python3
"""Declare every final-verifier obligation. Pending rows never authorize code."""
from pathlib import Path
import hashlib,json,sys,re
root=Path(__file__).resolve().parents[1]
catalog_path=root/'isa/v1/isa.json';catalog=json.loads(catalog_path.read_text())
assert len(catalog['instructions'])==163, 'update the frozen architecture audit explicitly'
rows=[]
def row(identity,kind,scope,enforcement,checking):
    return {'id':identity,'kind':kind,'scope':scope,'enforcement':enforcement,'independent_checking':checking,'positive_evidence':[],'negative_evidence':[],'conservative_limits':'builtin bounded domains; unsupported obligations and exhausted budgets reject','audit_complete':False}
for op in catalog['instructions']:
    base=row('opcode:'+op['name'],'opcode',op['name'],['src/v1/verify/transfer.rs','src/v1/verify/memory.rs','src/v1/verify/faults.rs','src/v1/verify/kernel.rs'],['src/v1/verify/checker/mod.rs','src/v1/verify/checker/validate.rs','src/v1/verify/checker/include.rs','src/v1/verify/checker/resources.rs'])
    base['declared_effects']={k:op[k] for k in ('format','reads','writes','latency','write_latencies','reservations','feature','issue_interval') if k in op}
    rows.append(base)
    for direction, key in [('read','reads'),('write','writes'),('reservation','reservations')]:
        for index,effect in enumerate(op.get(key,[])):
            rows.append(row(f"effect:{op['name']}:{direction}:{index}",'instruction-effect',{'opcode':op['name'],'direction':direction,'effect':effect},base['enforcement'],base['independent_checking']))

    for ty in op.get('types',[]):
        for mode in op.get('modes_by_type',{}).get(ty,op.get('modes',[0])):
            rows.append(row(f"typed:{op['name']}:{ty}:{mode}",'typed-mode',{'opcode':op['name'],'type':ty,'mode':mode},base['enforcement'],base['independent_checking']))
    if op['name']=='vcvt':
        for src in catalog['types']:
            for dst in catalog['types']:
                rows.append(row(f'conversion:vcvt:{src}:{dst}','conversion',{'source':src,'destination':dst},base['enforcement'],base['independent_checking']))
    if op.get('write_latencies') or any('if post' in w or 'acc' in w or 'associated' in w for w in op['writes']):
        rows.append(row('implicit:'+op['name'],'implicit-effect',base['declared_effects'],base['enforcement'],base['independent_checking']))
systems={
 'A':['memory byte footprints and nonwrapping calculations','same-bundle conflicts and guard exclusion','local reserved ranges and physical remote leases','tag allocation/completion/consumption/stale generations','DMA list/2D/zero/nonzero publication and partial failures','cache outcomes/pinning/dirty eviction/freshness','separate ordinary/DMA/commit/writeback services'],
 'B':['captured addresses and controlling bounds across all incoming paths','physical speculative generation dependencies and poison','ACT insertion/eviction/invalidation and ld.c alternatives','ordered per-byte store forwarding and protected commit','recovery without alias/bounds/poison laundering'],
 'C':['actual scheduling phases and idle opportunities','all permitted completion/interrupt orders','shared writebacks and wait-result service','checked producer release/acquire and ownership freshness','per-core code/control targets and instruction staging'],
 'D':['whole-bundle cancellation/drain and DoubleFault','saved banks/original deadlines/delays and irreversible effects','handler privileges/repairs/authorized retry/discard/alternate','concrete whole-deployment resume contracts and exact identity'],
 'E':['range/congruence assertions with readiness and mappings','disjoint assertions on full decoded footprints','loop initialization/preservation and nonwrapping ranking','speculation assertion identities/paths/checks/recovery','unnecessary/unreachable/stale/ambiguous assertions'],
}
for area,obligations in systems.items():
    for i,obligation in enumerate(obligations):rows.append(row(f'system:{area}:{i+1}','system',obligation,['src/v1/verify/kernel.rs','src/v1/verify/analysis.rs'],['src/v1/verify/checker/mod.rs','tests/support/v1_oracle.rs','tests/support/v1_boundary_oracle.rs']))
checks={
 'LocalBoundsAlignment':('issue; suppressed speculative loads retain poison instead of ordinary Data fault','cancel whole bundle on ordinary Data fault; no architectural effects'),
 'GlobalBoundsAlignment':('request issue before external command allocation','cancel bundle for invalid address/alignment; completion errors remain separate'),
 'OperandPoison':('issue and defined poison/compare/check consumers','architectural poison handling or whole-bundle fault as specified'),
 'BundleMemoryOverlap':('pre-issue footprint check','cancel whole bundle; never bypass mandatory lease/resource proofs'),
 'TagGeneration':('allocation and response/completion/consuming wait','reject stale generation; preserve actual allocation lifecycle'),
 'WaitDeadlineAndExternalError':('fixed publication boundary/original wait deadline','retain errors/progress and original deadline across suspension'),
 'ReturnMembership':('pre-transfer issue against exact legal return map','Fetch fault before transfer/link effects'),
 'PreparedTargetMembership':('pre-transfer issue and current preparation token','Fetch fault before architectural transfer'),
 'ActIdentityAddressWidth':('speculative check/checked load at its defined boundary','only exact generation/address/width may validate; otherwise recovery/reload'),
 'CacheHitMiss':('cache lookup/publication','all permitted outcomes preserve poison/resources; misses cannot silently authorize data'),
 'DoubleFaultStop':('second fault while handler/suspension is active','terminal DoubleFault; never overwrite original suspended context'),
 'ParsingValidity':('parsing instruction issue','defined Varint fault with whole-bundle cancellation'),
 'SupervisorAccess':('privileged issue','Privilege fault before effects; static handler restrictions still mandatory'),
 'IssueValueConstraints':('opcode-specific issue constraints','architectural fault/cancellation; no substitution for static schedule safety'),
 'ResumeContract':('atomic return/host-retry capture before resumption','reject incompatible concrete joint state; no renewed deadlines or replay'),
}
enum=(root/'src/v1/verify/memory.rs').read_text().split('pub enum DynamicCheckKind {',1)[1].split('}',1)[0]
assert set(re.findall(r'\b(\w+),',enum))==set(checks), 'dynamic check missing from final audit'
for name,(boundary,fault) in checks.items():
    item=row('dynamic:'+name,'required-dynamic-check',name,['src/v1/verify/memory.rs','src/v1/verify/faults.rs','src/v1/verify/kernel.rs','src/v1/verify/resume/mod.rs'],['src/v1/verify/checker/mod.rs'])
    item.update(boundary=boundary,fault_behavior=fault,deferral_reason='ordinary runtime values/events or concrete repair state; mandatory static scheduling/resource proofs remain required')
    rows.append(item)
result={'format':1,'catalog_sha256':hashlib.sha256(catalog_path.read_bytes()).hexdigest(),'opcode_count':163,'full_verifier_complete':False,'rows':rows}
assert len({r['id'] for r in rows})==len(rows)
for r in rows:
    for p in r['enforcement']+r['independent_checking']:assert(root/p).is_file(),p
raw=json.dumps({k:v for k,v in result.items() if k!='rows'},indent=2,sort_keys=True).rstrip()[:-1]+',\n  "rows": [\n'+',\n'.join('    '+json.dumps(r,sort_keys=True,separators=(',',':')) for r in rows)+'\n  ]\n}\n';target=root/'audits/verifier-obligations.json'
if sys.argv[1:]==['--check']:assert target.read_text()==raw,'stale obligation declaration'
elif not sys.argv[1:]:target.write_text(raw)
else:raise SystemExit('usage: generate_verifier_obligations.py [--check]')
print(f'Verifier matrix declaration: {len(rows)} obligations; see the source-bound audit report for results')
