"""Audit the Phase 4 inventory against source-bound acceptance evidence."""

import re
from pathlib import Path

from acceptance_runner import digest
from audit_evidence import checked_source, load_json, require

MATRIX = 'audits/reference-conformance.json'
REPORT = 'v1-reference-conformance-report.json'
KINDS = {'boundary', 'component', 'timing', 'single-engine'}


def rust_tests(log):
    """Attribute a passing test to its integration binary or lib harness."""
    target = None
    passed = set()
    for line in log.splitlines():
        running = re.match(r'^\s*Running (?:unittests )?((?:tests|src)/[\w/.-]+\.rs) \(', line)
        if running:
            target = running[1]
        elif line.startswith('test result:') or line.startswith('   Doc-tests'):
            target = None
        elif target and (test := re.fullmatch(r'test ([\w:]+) \.\.\. ok', line)):
            passed.add((target, test[1]))
    return passed


def review(root, matrix, sources, acceptance=None, rust_log=None):
    require(set(matrix) == {'format', 'specification', 'profiles', 'fixtures', 'rows'}
            and matrix['format'] == 1, 'unsupported reference conformance matrix')
    spec = matrix['specification']
    name = 'docs/spec/conformance.md'
    require(spec['file'] == name and spec['sha256'] == sources[name] == digest(root / name),
            'reference conformance specification changed; review the matrix')
    section = (root / name).read_text().split('## Required executable conformance evidence\n', 1)[1]
    required = {int(n) for n in re.findall(r'^(\d+)\. ', section.split('\n## ', 1)[0], re.M)}

    profiles = matrix['profiles']
    require(profiles['reference'] == ['full-reference-v1']
            and set(profiles['legacy']) == {'reference-scalar', 'rtl-i1', 'rtl-scalar-core',
                                            'rtl-scalar-core-test'},
            'wrong reference or legacy profile classification')
    commands = None if acceptance is None else [check['command'] for check in acceptance['checks']
                                                 if check['passed']]
    for paths in profiles['legacy'].values():
        require(paths and len(paths) == len(set(paths)), 'bad legacy profile evidence')
        for path in paths:
            require(path.startswith('scripts/') and path in sources
                    and (root / path).resolve().is_relative_to(root.resolve()),
                    f'legacy script outside the bound source set: {path}')
            require(commands is None or any(command[:2] == ['python3', path] for command in commands),
                    f'no passing acceptance stage for legacy script: {path}')

    passed = None if rust_log is None else rust_tests(rust_log)
    fixtures = matrix['fixtures']
    for key, fixture in fixtures.items():
        require(set(fixture) == {'file', 'test', 'kind'} and fixture['kind'] in KINDS,
                f'invalid reference fixture: {key}')
        path = checked_source(root, fixture['file'], sources)
        test = fixture['test']
        require(re.fullmatch(r'[A-Za-z_]\w*(?:::[A-Za-z_]\w*)*', test)
                and re.search(r'\bfn\s+' + re.escape(test.split('::')[-1]) + r'\s*\(', path.read_text()),
                f'no test function for reference fixture: {key}')
        target = 'src/lib.rs' if fixture['file'].startswith('src/') else fixture['file']
        require(passed is None or (target, test) in passed,
                f'no passing reference fixture in {target}: {test}')

    ids, spec_items, used, open_rows, witnessed = set(), set(), set(), [], []
    for row in matrix['rows']:
        require(set(row) == {'id', 'specification_item', 'obligation', 'independent_expectation',
                             'boundary', 'fixtures', 'remaining', 'scope'}, 'invalid reference row fields')
        key = row['id']
        require(re.fullmatch(r'v1-[a-z][a-z0-9-]*', key) and key not in ids,
                f'invalid or duplicate reference obligation: {key}')
        ids.add(key)
        item = row['specification_item']
        require(type(item) is int and item in required, f'unknown specification item: {key}')
        spec_items.add(item)
        require(row['scope'] == 'reference' or item == 10 and row['scope'] == 'compiler',
                f'invalid reference obligation scope: {key}')
        require(all(row[field].strip() for field in ('obligation', 'independent_expectation', 'boundary')),
                f'missing expectation or boundary: {key}')
        refs = row['fixtures']
        require(len(refs) == len(set(refs)) and set(refs) <= fixtures.keys(),
                f'unknown or duplicate fixture: {key}')
        used.update(refs)
        if row['remaining'].strip():
            open_rows.append({'id': key, 'scope': row['scope'], 'remaining': row['remaining']})
        else:
            require(row['scope'] == 'reference', f'compiler claim requires a separate gate: {key}')
            kinds = {fixtures[ref]['kind'] for ref in refs}
            # Component-only claims are scoped to the codec/loader. An
            # execution claim needs an end-to-end boundary witness.
            require('boundary' in kinds or item in {1, 9} and 'component' in kinds,
                    f'closure lacks the required kind of witness: {key}')
            witnessed.append(key)
    require(required == spec_items, 'reference matrix omits specification items')
    require(used == fixtures.keys(), 'unreferenced conformance fixture')
    return {
        'format': 1,
        'matrix_sha256': digest(root / MATRIX),
        'specification_sha256': spec['sha256'],
        'specification_items': sorted(spec_items),
        'declared_obligations': len(ids),
        'witnessed_obligations': witnessed,
        'open_obligations': open_rows,
        'passing_fixtures': None if passed is None else len(fixtures),
        'profiles': profiles,
        'acceptance_checkpoint_sha256': None if acceptance is None else acceptance['acceptance_checkpoint_sha256'],
    }


def measure(root, acceptance, rust_log):
    sources = acceptance['acceptance_input_binding']['inputs']
    require(digest(root / MATRIX) == sources.get(MATRIX), 'reference conformance matrix changed')
    return review(root, load_json(root / MATRIX), sources, acceptance, rust_log)
