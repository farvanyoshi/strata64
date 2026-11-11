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
        evidence = review['evidence']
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
        result[row_id] = review
    for row_id, reason in manifest['pending'].items():
        require(row_id in declared and row_id not in result and isinstance(reason, str) and reason.strip(),
                f'invalid pending review: {row_id}')
    return result


def checked_source(root, name, sources):
    path = Path(name)
    require(not path.is_absolute() and '..' not in path.parts and path.suffix == '.rs',
            f'invalid audit source locator: {name}')
    require(name in sources, f'audit source is outside the bound source set: {name}')
    full = root / path
    require(full.is_file() and full.resolve().is_relative_to(root.resolve()), f'missing audit source: {name}')
    return full
