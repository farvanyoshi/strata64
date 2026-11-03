#!/usr/bin/env python3
"""Record a historical Step 2 gate only for committed, regression-tested bytes."""
from pathlib import Path
import hashlib
import json
import re
import subprocess

root = Path(__file__).resolve().parents[1]
destination = root / 'reports/v1-step2-gate.json'
assert not destination.exists(), 'historical checkpoint already recorded; do not overwrite it'
acceptance = json.loads((root / 'build/acceptance-report.json').read_text())
log = (root / 'build/check-v02.log').read_bytes()
assert acceptance['v1_step_2_complete'] is True
assert len(acceptance['checks']) == 33
assert all(c['passed'] for c in acceptance['checks'])
assert b'All subset acceptance checks passed.' in log
assert acceptance['v1_full_verifier_complete'] is False
commit = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=root, text=True).strip()
paths = sorted([
    *root.joinpath('src/v1').rglob('*.rs'),
    *root.joinpath('tests').glob('v1_*.rs'),
    *root.joinpath('tests/support').glob('v1_*.rs'),
    root / 'src/main.rs', root / 'isa/v1/isa.json',
    root / 'isa/v1/reference-profile.json',
])
hashes = {}
for path in paths:
    name = str(path.relative_to(root))
    committed = subprocess.check_output(['git', 'show', f'{commit}:{name}'], cwd=root)
    assert committed == path.read_bytes(), f'uncommitted analysis source: {name}'
    hashes[name] = hashlib.sha256(committed).hexdigest()
tests = sum(map(int, re.findall(rb'test result: ok\. (\d+) passed; 0 failed', log)))
assert tests >= 203
report = {
    'scope': 'Step 2 common analysis and proof-checking foundation',
    'complete': True,
    'partial_state_model_replaced': True,
    'independent_inferred_facts_complete': True,
    'architectural_fault_behavior_complete': True,
    'state_model_revision': acceptance['v1_state_model_revision'],
    'checker_revision': acceptance['v1_checker_revision'],
    'tested_commit': commit,
    'rust_tests': tests,
    'regression_stages': len(acceptance['checks']),
    'full_verifier_complete': False,
    'execution_approval_available': False,
    'regression_log_sha256': hashlib.sha256(log).hexdigest(),
    'regression_log': 'reports/v1-step2-check.log',
    'source_sha256': hashes,
}
(root / 'reports/v1-step2-check.log').write_bytes(log)
destination.write_text(json.dumps(report, indent=2) + '\n')
print(f'Step 2 gate recorded for {commit}: {tests} Rust tests, 33 stages')
