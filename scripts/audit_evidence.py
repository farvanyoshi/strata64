"""Validate source-bound audit evidence for reporting, never execution authority."""
import json
import re
from pathlib import Path

from acceptance_runner import digest, source_files

RUST_STAGE = ['cargo', 'test', '--offline', '--', '--nocapture']
ROLES = ('positive', 'negative', 'checker')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def load_json(path):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            require(key not in result, f'duplicate JSON key: {key}')
            result[key] = value
        return result

    return json.loads(path.read_text(), object_pairs_hook=unique)


def bound_rust_log(root, acceptance):
    binding = acceptance['acceptance_input_binding']
    require(binding['inputs'] == source_files(root), 'acceptance input source set changed')
    directory = root / 'build/acceptance-checkpoints'
    path = directory / 'prefix.json'
    require(digest(path) == acceptance['acceptance_checkpoint_sha256'], 'acceptance checkpoint changed')
    checkpoint = load_json(path)
    require(checkpoint['binding'] == binding, 'checkpoint input binding changed')
    require(checkpoint['complete'] is False, 'unexpected checkpoint format')
    records = checkpoint['records']
    commands = binding['commands']
    require(len(records) == len(commands) and len(acceptance['checks']) == len(commands),
            'acceptance did not finish all stages')
    rust_log = None
    for index, (record, check, command) in enumerate(zip(records, acceptance['checks'], commands)):
        require(record['command'] == check['command'] == command
                and record['passed'] is check['passed'] is True,
                f'acceptance stage {index + 1} not passed')
        name = f'{index:02}.log'
        require(record['log'] == name, f'bad acceptance log locator: {name}')
        path = directory / name
        require(digest(path) == record['log_sha256'], f'changed acceptance log: {name}')
        if command == RUST_STAGE:
            require(rust_log is None, 'duplicate Rust acceptance stage')
            rust_log = path.read_text()
    require(rust_log is not None, 'missing Rust acceptance stage')
    inventory = root / 'build/v1-opcode-inventory.json'
    require(checkpoint['artifacts'].get('build/v1-opcode-inventory.json') == digest(inventory),
            'opcode inventory missing or changed')
    return rust_log


def reviews(root, rows, manifest, rust_log=None):
    """Check reviewed assertions and optionally bind them to actual passed tests.

    The index records reviewed semantics; a test-name match alone is not a
    semantic proof. Rows absent from the index remain pending.
    """
    require(set(manifest) == {'format', 'reviews', 'pending'} and manifest['format'] == 1,
            'unsupported audit evidence format')
    sources = source_files(root)
    declared = {row['id']: row['kind'] for row in rows}
    require(len(declared) == len(rows), 'duplicate obligation declaration')
    passed = set(re.findall(r'^test ([\w:]+) \.\.\. ok\s*$', rust_log, re.M)) if rust_log is not None else None
    result = {}
    for review in manifest['reviews']:
        row_id = review['id']
        require(row_id in declared and row_id not in result, f'unknown or duplicate review: {row_id}')
        require(declared[row_id] in {'system', 'required-dynamic-check'},
                f'instruction effects require separate active-effect evidence: {row_id}')
        require(set(review) == {'id', 'enforcement', 'independent_checking', 'limits', 'evidence'},
                f'invalid review fields: {row_id}')
        require(isinstance(review['limits'], str) and review['limits'].strip(), f'missing limits: {row_id}')
        for role in ('enforcement', 'independent_checking'):
            require(review[role] and len(set(review[role])) == len(review[role]), f'bad {role}: {row_id}')
            for name in review[role]:
                checked_source(root, name, sources)
        checked_refs(root, row_id, review['evidence'], sources, passed)
        result[row_id] = review
    for row_id, reason in manifest['pending'].items():
        require(row_id in declared and row_id not in result and isinstance(reason, str) and reason.strip(),
                f'invalid pending review: {row_id}')
    return result


def checked_refs(root, row_id, evidence, sources, passed):
    require(set(ROLES) <= set(evidence) <= {*ROLES, 'oracle'}, f'missing or unknown evidence role: {row_id}')
    for role, refs in evidence.items():
        require(refs, f'empty {role} evidence: {row_id}')
        seen = set()
        for ref in refs:
            require(set(ref) == {'file', 'test', 'assertion'}, f'invalid evidence reference: {row_id}')
            path = checked_source(root, ref['file'], sources)
            name = ref['test']
            require(name not in seen, f'duplicate {role} evidence: {row_id}: {name}')
            seen.add(name)
            symbol = name.split('::')[-1]
            require(re.fullmatch(r'[A-Za-z_][A-Za-z_0-9]*', symbol)
                    and re.search(r'\bfn\s+' + re.escape(symbol) + r'\s*\(', path.read_text()),
                    f'missing test function: {ref["file"]}: {name}')
            require(isinstance(ref['assertion'], str) and ref['assertion'].strip(),
                    f'missing tested assertion: {row_id}: {name}')
            require(passed is None or name in passed, f'no passing acceptance test: {row_id}: {name}')


def checked_source(root, name, sources):
    path = Path(name)
    require(not path.is_absolute() and '..' not in path.parts and path.suffix == '.rs',
            f'invalid audit source locator: {name}')
    require(name in sources, f'audit source is outside the bound source set: {name}')
    full = root / path
    require(full.is_file() and full.resolve().is_relative_to(root.resolve()), f'missing audit source: {name}')
    return full


REGISTER_ARTIFACT = 'build/v1-register-effect-report.json'
REGISTER_TEST = (
    'v1::verify::register_audit::'
    'independently_expected_register_effects_pass_encoded_and_adversarial_cases'
)
LOCAL_MEMORY_ARTIFACT = 'build/v1-local-memory-effect-report.json'
LOCAL_MEMORY_TEST = (
    'v1::verify::local_memory_audit::'
    'ordinary_memory_effects_match_encoded_footprints_and_visibility'
)


def register_reviews(root, declaration, rust_log):
    """Bind individual register effect assertions to their tested encodings."""
    path = root / REGISTER_ARTIFACT
    artifact = load_json(path)
    checkpoint = load_json(root / 'build/acceptance-checkpoints/prefix.json')
    fingerprint = digest(path)
    require(checkpoint['artifacts'].get(REGISTER_ARTIFACT) == fingerprint,
            'register effect evidence missing or changed')
    return register_rows(declaration, artifact, rust_log, fingerprint)


def local_memory_reviews(root, declaration, rust_log):
    path = root / LOCAL_MEMORY_ARTIFACT
    checkpoint = load_json(root / 'build/acceptance-checkpoints/prefix.json')
    fingerprint = digest(path)
    require(checkpoint['artifacts'].get(LOCAL_MEMORY_ARTIFACT) == fingerprint,
            'local memory effect evidence missing or changed')
    return local_memory_rows(declaration, load_json(path), rust_log, fingerprint)


def local_memory_rows(declaration, artifact, rust_log, fingerprint):
    require(artifact['format'] == 1 and artifact['catalog_sha256'] == declaration['catalog_sha256'],
            'local memory effect evidence catalog changed')
    opcodes = artifact['opcodes']
    require(opcodes, 'empty local memory effect evidence')
    marker = (f'V1_LOCAL_MEMORY_EFFECT_AUDIT opcodes={len(opcodes)} '
              f'cases={sum(map(len, opcodes.values()))} sha256={fingerprint}')
    lines = set(rust_log.splitlines())
    require(marker in lines and f'test {LOCAL_MEMORY_TEST} ... ok' in lines,
            'missing passing local memory effect audit with this fingerprint')
    rows = {row['id']: row for row in declaration['rows']}
    result = {}
    for opcode, cases in opcodes.items():
        parent = rows[f'opcode:{opcode}']
        effects = parent['declared_effects']
        data = 'v[rd]' if effects['format'] == 'vmem' else 'r[rd]'
        store = 'local bytes' in effects['writes']
        require(effects['format'] in ('mem', 'vmem')
                and effects['reads'] == ['r[ra]', data if store else 'local bytes']
                and effects['writes'] == ['local bytes' if store else data, 'r[ra] if post']
                and effects['write_latencies'] == {'data_result': 'latency', 'post_base': 1}
                and effects['reservations'] == ['class-slot@issue', 'destinations@latency'],
                f'unsupported local memory effects: {opcode}')
        encodings = set()
        forms = {}
        lengths = {'direct': 1, 'compact-post': 1, 'extended-post': 2, 'offset': 3}
        for index, case in enumerate(cases):
            form, words = case['form'], tuple(case['encoded_words'])
            require(form in lengths and len(words) == lengths[form] and words not in encodings
                    and case['latency'] == effects['latency'] and case['write'] is store
                    and case['post'] is form.endswith('post')
                    and case['width'] in (1, 2, 4, 8, 32),
                    f'invalid local memory evidence: {opcode} case {index}')
            encodings.add(words)
            forms.setdefault(form, []).append(index)
        require(set(forms) == set(lengths), f'missing addressing form evidence: {opcode}')
        post = forms['compact-post'] + forms['extended-post']
        for row_id, indices in {
            f'opcode:{opcode}': list(range(len(cases))),
            f'effect:{opcode}:read:0': list(range(len(cases))),
            f'effect:{opcode}:read:1': list(range(len(cases))),
            f'effect:{opcode}:write:0': list(range(len(cases))),
            f'effect:{opcode}:write:1': post,
            f'effect:{opcode}:reservation:0': list(range(len(cases))),
            f'effect:{opcode}:reservation:1': post if store else list(range(len(cases))),
            f'implicit:{opcode}': post,
        }.items():
            require(row_id in rows, f'missing declared obligation: {row_id}')
            result[row_id] = {
                'file': 'src/v1/verify/local_memory_audit.rs',
                'test': LOCAL_MEMORY_TEST,
                'artifact': 'reports/v1-local-memory-effect-report.json',
                'opcode': opcode,
                'case_indices': indices,
            }
    return result


def register_rows(declaration, artifact, rust_log, fingerprint):
    require(artifact['format'] == 1 and artifact['catalog_sha256'] == declaration['catalog_sha256'],
            'register effect evidence catalog changed')
    opcodes = artifact['opcodes']
    require(opcodes, 'empty register effect evidence')
    marker = (f'V1_REGISTER_EFFECT_AUDIT opcodes={len(opcodes)} '
              f'cases={sum(map(len, opcodes.values()))} sha256={fingerprint}')
    lines = set(rust_log.splitlines())
    require(marker in lines and f'test {REGISTER_TEST} ... ok' in lines,
            'missing passing register effect audit with this fingerprint')
    rows = declaration['rows']
    result = {}
    for opcode, cases in opcodes.items():
        parent = next((r for r in rows if r['id'] == f'opcode:{opcode}'), None)
        require(parent is not None and cases, f'unknown or untested opcode: {opcode}')
        effects = parent['declared_effects']
        require(effects['reservations'] == ['class-slot@issue', 'destinations@latency'],
                f'unsupported register reservations: {opcode}')
        words = set()
        for case in cases:
            encoding = tuple(case['encoded_words'])
            require(encoding and encoding not in words and 1 <= case['latency'] <= 16,
                    f'duplicate or invalid register effect case: {opcode}')
            words.add(encoding)
            for direction in ('reads', 'writes'):
                labels = [effect['effect'] for effect in case[direction]]
                require(len(labels) == len(set(labels)) and set(labels) <= set(effects[direction]),
                        f'undeclared {direction} in {opcode}')
        for direction in ('reads', 'writes'):
            actual = {effect['effect'] for case in cases for effect in case[direction]}
            require(actual == set(effects[direction]), f'uncovered {direction} in {opcode}')

        for row in rows:
            kind, scope = row['kind'], row['scope']
            if row['id'] == parent['id']:
                indices = list(range(len(cases)))
            elif kind == 'instruction-effect' and scope['opcode'] == opcode:
                direction = scope['direction']
                if direction == 'reservation':
                    indices = list(range(len(cases)))
                else:
                    indices = [i for i, case in enumerate(cases)
                               if any(e['effect'] == scope['effect'] for e in case[f'{direction}s'])]
            elif kind == 'typed-mode' and scope['opcode'] == opcode:
                indices = [i for i, case in enumerate(cases)
                           if case.get('type') == scope['type'] and case.get('mode') == scope['mode']]
            elif kind == 'conversion' and opcode == 'vcvt':
                indices = [i for i, case in enumerate(cases)
                           if case.get('source_type') == scope['source']
                           and case.get('destination_type') == scope['destination']]
            else:
                continue
            require(indices, f'uncovered register effect obligation: {row["id"]}')
            result[row['id']] = {
                'file': 'src/v1/verify/register_audit.rs',
                'test': REGISTER_TEST,
                'artifact': 'reports/v1-register-effect-report.json',
                'opcode': opcode,
                'case_indices': indices,
            }
    return result


def speculation_reviews(root, declaration, manifest, rust_log):
    return instruction_reviews(
        root, declaration, manifest, rust_log, {'src/v1/verify/speculation_audit.rs'},
        lambda effects: effects['feature'] == 'speculation' or effects['format'] == 'gather',
    )


def resource_control_reviews(root, declaration, manifest, rust_log):
    return instruction_reviews(
        root, declaration, manifest, rust_log,
        {'src/v1/verify/request_audit.rs', 'src/v1/verify/cache_tests.rs',
         'src/v1/verify/control_audit.rs'},
        lambda effects: True,
    )


def instruction_reviews(root, declaration, manifest, rust_log, positive_sources, eligible):
    """Bind reviewed effects and explicit absent effects to active encoded tests."""
    require(set(manifest) == {'format', 'opcodes'} and manifest['format'] == 1,
            'unsupported instruction audit format')
    sources = source_files(root)
    passed = set(re.findall(r'^test ([\w:]+) \.\.\. ok\s*$', rust_log, re.M))
    rows = {row['id']: row for row in declaration['rows']}
    result = {}
    for review in manifest['opcodes']:
        require(set(review) == {'opcode', 'effects', 'limits', 'evidence'},
                'unknown instruction review fields')
        opcode = review['opcode']
        parent_id = f'opcode:{opcode}'
        require(parent_id in rows and parent_id not in result,
                f'unknown or duplicate instruction review: {opcode}')
        parent = rows[parent_id]
        effects = parent['declared_effects']
        require(eligible(effects), f'operation is outside this review scope: {opcode}')
        require(isinstance(review['limits'], str) and review['limits'].strip(),
                f'missing conservative limits: {opcode}')
        checked_refs(root, parent_id, review['evidence'], sources, passed)
        require(any(ref['file'] in positive_sources
                    for ref in review['evidence']['positive']),
                f'missing encoded effect audit: {opcode}')
        covered = {parent_id}
        for direction in ('read', 'write', 'reservation'):
            for index in range(len(effects[f'{direction}s'])):
                covered.add(f'effect:{opcode}:{direction}:{index}')
        implicit = f'implicit:{opcode}'
        if implicit in rows:
            covered.add(implicit)
        require(set(review['effects']) == covered - {parent_id},
                f'missing or unknown reviewed effect: {opcode}')
        for row_id in covered:
            detail = review['effects'].get(row_id, 'Active issue and independent effect assertions')
            require(row_id in rows and isinstance(detail, str) and detail.strip(),
                    f'invalid effect assertion: {row_id}')
            result[row_id] = {
                'enforcement': rows[row_id]['enforcement'],
                'independent_checking': rows[row_id]['independent_checking'],
                'limits': review['limits'],
                'evidence': review['evidence'],
                'effect_assertion': detail,
            }
    return result


def collect_audits(root, declaration, rust_log):
    manifests = root / 'audits'
    groups = {
        'system': reviews(root, declaration['rows'],
                          load_json(manifests / 'verifier-system-evidence.json'), rust_log),
        'register': register_reviews(root, declaration, rust_log),
        'local_memory': local_memory_reviews(root, declaration, rust_log),
        'speculation': speculation_reviews(root, declaration,
                                           load_json(manifests / 'verifier-speculation-evidence.json'), rust_log),
        'resource_control': resource_control_reviews(root, declaration,
                                                     load_json(manifests / 'verifier-resource-control-evidence.json'), rust_log),
    }
    seen = set()
    for group in groups.values():
        require(not seen.intersection(group), 'duplicate qualification rows across audits')
        seen.update(group)
    return groups


def approval_mode(root, rust_log):
    marker = re.findall(r'V1_APPROVAL_SEAL positives=1 budget_solver_rejections=4 production_gate=(true|false)',
                        rust_log)
    require(len(marker) == 1, 'missing unique public approval test result')
    enabled = marker[0] == 'true'
    artifact = 'build/v1-joint-cli/cli-report.json'
    checkpoint = load_json(root / 'build/acceptance-checkpoints/prefix.json')
    require(checkpoint['artifacts'].get(artifact) == digest(root / artifact),
            'approval CLI evidence missing or changed')
    require(load_json(root / artifact)['approval_available'] is enabled,
            'CLI did not demonstrate the tested approval mode')
    return enabled
