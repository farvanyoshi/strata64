#!/usr/bin/env python3
"""Challenge deployment CLI routing with canonical malformed manifests and budgets."""
from pathlib import Path
import hashlib,json,subprocess
root=Path(__file__).resolve().parents[1]
work=root/'build/v1-joint-cli'
exe=root/'target/debug/strata'
manifest=work/'deployment.json'
raw=manifest.read_bytes();base=json.loads(raw)
def call(path,*options):
    return subprocess.run([str(exe),'verify-v1',str(path),*options],cwd=root,capture_output=True,text=True)
def reject(path,reason,*options):
    p=call(path,*options)
    assert p.returncode!=0 and reason in p.stderr,(reason,p.stdout,p.stderr)
    assert '"verified":true' not in p.stdout
p=call(manifest)
summary=json.loads(p.stdout)
enabled=summary.get('verified') is True
if enabled:
    assert p.returncode==0 and not p.stderr
    assert len(bytes.fromhex(summary['approval_digest']))==32
else:
    assert p.returncode!=0 and 'completion gate' in p.stderr
assert summary['execution_approval'] is False and len(summary['images'])==2
assert summary['state_model_revision']==16 and summary['checker_revision']==18
cases=0
for flag,word in [('--max-expansions','budget'),('--max-retained-bytes','memory'),('--max-transition-bytes','memory')]:
    reject(manifest,word,flag,'1');cases+=1
    reject(manifest,'zero',flag,'0');cases+=1
reject(work/'missing.json','external proof backend unavailable','--proof-solver','external');cases+=1
mutations=[
 ('version',lambda j:j.update(version=99)),
 ('profile',lambda j:j.update(profile_digest='00'*32)),
 ('extra',lambda j:j.update(approval=True)),
 ('missing',lambda j:j['images'].pop()),
 ('duplicate',lambda j:j['images'][1].update(core=0)),
 ('outside',lambda j:j['images'][1].update(core=255)),
 ('stale',lambda j:j['images'][1].update(sha256='00'*32)),
 ('contract',lambda j:j['deployment'].update(mode=2)),
 ('order',lambda j:j['images'].reverse()),
]
for name,mutate in mutations:
    j=json.loads(raw);mutate(j)
    path=work/(name+'.json');path.write_text(json.dumps(j,sort_keys=True,separators=(',',':')))
    result=call(path)
    assert result.returncode!=0 and 'completion gate' not in result.stderr,(name,result.stdout,result.stderr)
    cases+=1
# Altering a locator preserves the exact member/deployment identity.
j=json.loads(raw)
(work/'copy.elf').write_bytes((work/'left.elf').read_bytes())
j['images'][0]['path']='copy.elf'
path=work/'relocated.json';path.write_text(json.dumps(j,sort_keys=True,separators=(',',':')))
again=call(path)
assert again.returncode==p.returncode and json.loads(again.stdout)==summary
print(f'V1_DEPLOYMENT_CLI mutations={cases} locator_equivalence=1 production_gate={str(enabled).lower()}')
(work/'cli-report.json').write_text(json.dumps({'mutations':cases,'locator_equivalence':1,'approval_available':enabled,'manifest_sha256':hashlib.sha256(raw).hexdigest()},indent=2)+'\n')
