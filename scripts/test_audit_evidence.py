#!/usr/bin/env python3
"""Challenge audit closure with absent, mismatched and stale evidence."""
import copy
import json
from pathlib import Path
import subprocess
import tempfile
import unittest

from acceptance_runner import digest, source_files
from audit_evidence import (
    LOCAL_MEMORY_TEST, REGISTER_TEST, RUST_STAGE, approval_mode, bound_rust_log, load_json,
    local_memory_rows, register_rows, resource_control_reviews, reviews, speculation_reviews,
)


class AuditEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        subprocess.run(['git', 'init', '-q'], cwd=self.root, check=True)
        self.code = self.root / 'audit.rs'
        self.code.write_text('fn safe() {}\nfn forged() {}\nfn checked() {}\n')
        self.rows = [{'id': 'system:A:1', 'kind': 'system'}]
        self.manifest = {'format': 1, 'pending': {}, 'reviews': [{
            'id': 'system:A:1', 'limits': 'test-only fixture',
            'enforcement': ['audit.rs'], 'independent_checking': ['audit.rs'],
            'evidence': {role: [{'file': 'audit.rs', 'test': name, 'assertion': role}]
                         for role, name in [('positive', 'safe'), ('negative', 'forged'),
                                            ('checker', 'checked')]},
        }]}
        self.log = 'test safe ... ok\ntest forged ... ok\ntest checked ... ok\n'

    def test_explicit_review_and_pending_rows(self):
        self.assertEqual(set(reviews(self.root, self.rows, self.manifest, self.log)), {'system:A:1'})
        pending = {'format': 1, 'reviews': [], 'pending': {'system:A:1': 'needs proof'}}
        self.assertEqual(reviews(self.root, self.rows, pending, self.log), {})

    def test_missing_duplicate_unknown_or_failed_evidence_rejects(self):
        mutations = [
            lambda m: m['reviews'].append(m['reviews'][0]),
            lambda m: m['reviews'][0].update(id='unknown'),
            lambda m: m['reviews'][0]['evidence'].pop('negative'),
            lambda m: m['reviews'][0]['evidence']['checker'].clear(),
            lambda m: m['reviews'][0]['evidence']['positive'].extend(m['reviews'][0]['evidence']['positive']),
            lambda m: m['reviews'][0]['evidence']['positive'][0].update(test='not_a_test'),
            lambda m: m['reviews'][0]['evidence']['positive'][0].update(file='../outside.rs'),
            lambda m: m['pending'].update({'system:A:1': 'already reviewed'}),
        ]
        for mutate in mutations:
            with self.subTest(mutate=mutate):
                changed = copy.deepcopy(self.manifest)
                mutate(changed)
                with self.assertRaises(ValueError):
                    reviews(self.root, self.rows, changed, self.log)
        for outcome in ['FAILED', 'ignored', 'ok (other case)']:
            with self.assertRaisesRegex(ValueError, 'no passing acceptance test'):
                reviews(self.root, self.rows, self.manifest, self.log.replace('safe ... ok', f'safe ... {outcome}'))

    def test_active_issue_inventory_cannot_close_an_instruction_effect(self):
        rows = [{'id': 'system:A:1', 'kind': 'instruction-effect'}]
        with self.assertRaisesRegex(ValueError, 'separate active-effect evidence'):
            reviews(self.root, rows, self.manifest, self.log)

    def test_duplicate_json_keys_reject(self):
        file = self.root / 'duplicate.json'
        file.write_text('{"reviews": [], "reviews": []}')
        with self.assertRaisesRegex(ValueError, 'duplicate JSON key'):
            load_json(file)

    def test_exact_source_checkpoint_log_and_inventory_bindings(self):
        (self.root / '.gitignore').write_text('/build/\n')
        directory = self.root / 'build/acceptance-checkpoints'
        directory.mkdir(parents=True)
        log = directory / '00.log'
        log.write_text(self.log)
        inventory = directory.parent / 'v1-opcode-inventory.json'
        inventory.write_text('{}')
        binding = {'inputs': source_files(self.root), 'commands': [RUST_STAGE]}
        checkpoint = directory / 'prefix.json'
        record = {'command': RUST_STAGE, 'passed': True, 'log': '00.log', 'log_sha256': digest(log)}
        checkpoint.write_text(json.dumps({'binding': binding, 'records': [record], 'complete': False,
                                          'artifacts': {'build/v1-opcode-inventory.json': digest(inventory)}}))
        acceptance = {'acceptance_input_binding': binding, 'checks': [record],
                      'acceptance_checkpoint_sha256': digest(checkpoint)}
        self.assertEqual(bound_rust_log(self.root, acceptance), self.log)
        for path in [log, inventory, checkpoint, self.code]:
            old = path.read_text()
            path.write_text(old + ' ')
            with self.assertRaises(ValueError):
                bound_rust_log(self.root, acceptance)
            path.write_text(old)
        (self.root / 'new.rs').write_text('new input')
        with self.assertRaisesRegex(ValueError, 'source set changed'):
            bound_rust_log(self.root, acceptance)

    def test_repository_system_evidence_schema(self):
        root = Path(__file__).resolve().parents[1]
        declaration = load_json(root / 'audits/verifier-obligations.json')
        manifest = load_json(root / 'audits/verifier-system-evidence.json')
        validated = reviews(root, declaration['rows'], manifest)
        tracked = {row['id'] for row in declaration['rows'] if row['kind'] in {'system', 'required-dynamic-check'}}
        self.assertEqual(set(validated) | set(manifest['pending']), tracked)


class RegisterEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.declaration = {'catalog_sha256': 'fixture', 'rows': [
            {'id': 'opcode:fadd', 'kind': 'opcode', 'scope': 'fadd',
             'declared_effects': {'reads': ['r[ra]'], 'writes': ['r[rd]'],
                                  'reservations': ['class-slot@issue', 'destinations@latency']}},
            {'id': 'effect:fadd:read:0', 'kind': 'instruction-effect',
             'scope': {'opcode': 'fadd', 'direction': 'read', 'effect': 'r[ra]'}},
            {'id': 'typed:fadd:f32:0', 'kind': 'typed-mode',
             'scope': {'opcode': 'fadd', 'type': 'f32', 'mode': 0}},
        ]}
        self.evidence = {'format': 1, 'catalog_sha256': 'fixture', 'opcodes': {'fadd': [
            {'encoded_words': [1, 2], 'latency': 4, 'reads': [{'effect': 'r[ra]'}],
             'writes': [{'effect': 'r[rd]'}], 'type': 'f32', 'mode': 0},
        ]}}
        self.log = (
            'V1_REGISTER_EFFECT_AUDIT opcodes=1 cases=1 sha256=fingerprint\n'
            f'test {REGISTER_TEST} ... ok\n'
        )

    def test_each_effect_and_type_must_have_measured_cases(self):
        rows = register_rows(self.declaration, self.evidence, self.log, 'fingerprint')
        self.assertEqual(set(rows), {r['id'] for r in self.declaration['rows']})
        self.assertEqual(rows['typed:fadd:f32:0']['case_indices'], [0])
        for change, reason in [
            ({'reads': []}, 'uncovered reads'),
            ({'mode': 7}, 'uncovered register effect obligation'),
            ({'writes': [{'effect': 'v[rd]'}]}, 'undeclared writes'),
        ]:
            evidence = copy.deepcopy(self.evidence)
            evidence['opcodes']['fadd'][0].update(change)
            with self.assertRaisesRegex(ValueError, reason):
                register_rows(self.declaration, evidence, self.log, 'fingerprint')

    def test_inventory_or_stale_fingerprint_cannot_close_effects(self):
        for log, fingerprint in [
            ('V1_OPCODE_INVENTORY opcodes=163 active_opcodes=163', 'fingerprint'),
            (self.log, 'stale'),
            (self.log.replace('... ok', '... FAILED'), 'fingerprint'),
        ]:
            with self.assertRaisesRegex(ValueError, 'missing passing register effect audit'):
                register_rows(self.declaration, self.evidence, log, fingerprint)


class LocalMemoryEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.declaration = {'catalog_sha256': 'fixture', 'rows': [
            {'id': 'opcode:st.lsd', 'declared_effects': {
                'format': 'mem', 'latency': 1, 'reads': ['r[ra]', 'r[rd]'],
                'writes': ['local bytes', 'r[ra] if post'],
                'write_latencies': {'data_result': 'latency', 'post_base': 1},
                'reservations': ['class-slot@issue', 'destinations@latency'],
            }},
            {'id': 'implicit:st.lsd'},
            *({'id': f'effect:st.lsd:{direction}:{index}'}
              for direction in ('read', 'write', 'reservation') for index in (0, 1)),
        ]}
        self.cases = [
            dict(form=form, encoded_words=words, post=form.endswith('post'),
                 write=True, latency=1, width=8)
            for form, words in [
                ('direct', [1]), ('compact-post', [2]),
                ('extended-post', [3, 4]), ('offset', [5, 6, 7]),
            ]
        ]

    def validate(self, fingerprint='fingerprint'):
        evidence = {'format': 1, 'catalog_sha256': 'fixture', 'opcodes': {'st.lsd': self.cases}}
        log = (f'V1_LOCAL_MEMORY_EFFECT_AUDIT opcodes=1 cases={len(self.cases)} sha256=fingerprint\n'
               f'test {LOCAL_MEMORY_TEST} ... ok\n')
        return local_memory_rows(self.declaration, evidence, log, fingerprint)

    def test_post_reservation_uses_only_post_encodings(self):
        rows = self.validate()
        self.assertEqual(set(rows), {r['id'] for r in self.declaration['rows']})
        for row in ('implicit:st.lsd', 'effect:st.lsd:write:1', 'effect:st.lsd:reservation:1'):
            self.assertEqual(rows[row]['case_indices'], [1, 2])
        with self.assertRaisesRegex(ValueError, 'missing passing local memory'):
            self.validate(fingerprint='stale')
        self.cases.pop(2)
        with self.assertRaisesRegex(ValueError, 'missing addressing form evidence'):
            self.validate()

    def test_direct_encoding_cannot_claim_post_effect(self):
        self.cases[0]['post'] = True
        with self.assertRaisesRegex(ValueError, 'invalid local memory evidence'):
            self.validate()


class SpeculationEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(__file__).resolve().parents[1]
        self.declaration = load_json(self.root / 'audits/verifier-obligations.json')
        self.manifest = load_json(self.root / 'audits/verifier-speculation-evidence.json')
        self.log = '\n'.join(
            f'test {ref["test"]} ... ok'
            for review in self.manifest['opcodes']
            for refs in review['evidence'].values() for ref in refs
        )

    def test_requires_review_for_each_declared_effect(self):
        rows = speculation_reviews(self.root, self.declaration, self.manifest, self.log)
        self.assertEqual(len(rows), 80)
        self.assertIn('implicit:ld.c', rows)
        self.assertIn('effect:vgather:read:2', rows)
        self.manifest['opcodes'][0]['effects'].pop('effect:vgather:read:2')
        with self.assertRaisesRegex(ValueError, 'missing or unknown reviewed effect'):
            speculation_reviews(self.root, self.declaration, self.manifest, self.log)

    def test_requires_active_effect_audit_to_pass(self):
        with self.assertRaisesRegex(ValueError, 'no passing acceptance test'):
            speculation_reviews(self.root, self.declaration, self.manifest, self.log.replace(
                'gather_audit_matches_lane_geometry_readiness_and_cancellation ... ok',
                'gather_audit_matches_lane_geometry_readiness_and_cancellation ... FAILED',
            ))


class FinalQualificationTests(unittest.TestCase):
    def test_resource_control_reviews_cover_each_explicit_effect_once(self):
        root = Path(__file__).resolve().parents[1]
        declaration = load_json(root / 'audits/verifier-obligations.json')
        manifest = load_json(root / 'audits/verifier-resource-control-evidence.json')
        log = '\n'.join(f'test {ref["test"]} ... ok' for review in manifest['opcodes']
                        for refs in review['evidence'].values() for ref in refs)
        self.assertEqual(len(resource_control_reviews(root, declaration, manifest, log)), 302)
        manifest['opcodes'].append(manifest['opcodes'][0])
        with self.assertRaisesRegex(ValueError, 'duplicate instruction review'):
            resource_control_reviews(root, declaration, manifest, log)

    def test_approval_requires_matching_bound_cli_evidence(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            artifact = 'build/v1-joint-cli/cli-report.json'
            cli = root / artifact
            cli.parent.mkdir(parents=True)
            checkpoint = root / 'build/acceptance-checkpoints/prefix.json'
            checkpoint.parent.mkdir()
            marker = 'V1_APPROVAL_SEAL positives=1 budget_solver_rejections=4 production_gate=true'
            cli.write_text('{"approval_available":false}')
            checkpoint.write_text(json.dumps({'artifacts': {artifact: digest(cli)}}))
            with self.assertRaisesRegex(ValueError, 'did not demonstrate'):
                approval_mode(root, marker)
            cli.write_text('{"approval_available":true}')
            with self.assertRaisesRegex(ValueError, 'missing or changed'):
                approval_mode(root, marker)
            checkpoint.write_text(json.dumps({'artifacts': {artifact: digest(cli)}}))
            self.assertTrue(approval_mode(root, marker))


class ReferenceConformanceTests(unittest.TestCase):
    def setUp(self):
        from reference_conformance import MATRIX
        self.root = Path(__file__).resolve().parents[1]
        self.sources = source_files(self.root)
        self.matrix = load_json(self.root / MATRIX)

    def test_reference_matrix_tracks_every_specification_item_and_explicit_gaps(self):
        from reference_conformance import review
        report = review(self.root, self.matrix, self.sources)
        self.assertEqual(report['specification_items'], list(range(1, 11)))
        self.assertTrue(report['witnessed_obligations'])
        self.assertTrue(report['open_obligations'])
        self.assertIn('compiler', {row['scope'] for row in report['open_obligations']})

    def test_rejects_dropped_items_forged_closure_and_changed_specification(self):
        from reference_conformance import review
        for mutate, message in [
            (lambda m: m.update(rows=[r for r in m['rows'] if r['specification_item'] != 10]),
             'omits specification items'),
            (lambda m: m['rows'][-1].update(remaining='', fixtures=[]), 'required kind of witness'),
            (lambda m: m['specification'].update(sha256='stale'), 'specification changed'),
            (lambda m: m['rows'].append(m['rows'][0]), 'duplicate reference obligation'),
        ]:
            with self.subTest(message=message):
                changed = copy.deepcopy(self.matrix)
                mutate(changed)
                with self.assertRaisesRegex(ValueError, message):
                    review(self.root, changed, self.sources)

    def test_fixture_names_require_the_correct_passing_test_binary(self):
        from reference_conformance import review, rust_tests
        log = '''     Running tests/v1_codec.rs (target/debug/deps/v1_codec-hash)
test every_opcode_and_legal_type_mode_roundtrips ... ok
test missing ... ignored
test result: ok. 1 passed
test stray ... ok
'''
        self.assertEqual(rust_tests(log), {
            ('tests/v1_codec.rs', 'every_opcode_and_legal_type_mode_roundtrips'),
        })
        sections = {}
        for fixture in self.matrix['fixtures'].values():
            target = 'src/lib.rs' if fixture['file'].startswith('src/') else fixture['file']
            sections.setdefault(target, []).append(f"test {fixture['test']} ... ok")
        synthetic = '\n'.join(f"Running {target} (bin)\n" + '\n'.join(tests) + '\ntest result: ok.'
                              for target, tests in sections.items())
        self.assertEqual(review(self.root, self.matrix, self.sources, rust_log=synthetic)['passing_fixtures'],
                         len(self.matrix['fixtures']))
        with self.assertRaisesRegex(ValueError, 'no passing reference fixture'):
            review(self.root, self.matrix, self.sources,
                   rust_log=synthetic.replace('Running tests/v1_codec.rs', 'Running tests/other.rs'))


if __name__ == '__main__':
    unittest.main()
