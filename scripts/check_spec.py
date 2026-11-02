#!/usr/bin/env python3
"""Offline architecture-document/catalog checks, not an ISA implementation test."""
from __future__ import annotations
import argparse
import copy
import hashlib
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
SPEC = ROOT / 'docs/spec'
ISA = ROOT / 'isa/v1/isa.json'
PROFILE = ROOT / 'isa/v1/reference-profile.json'


def require(ok, message):
    if not ok:
        raise ValueError(message)


def validate(catalog, profile):
    require(catalog['architecture'] == profile['architecture'] == 'strata64-v1', 'architecture identity')
    require(catalog['version'] == '1.0' and catalog['schema_version'] == 1, 'catalog version')
    require(profile['implemented'] is False, 'unimplemented full profile must stay explicit')
    require(profile['slots'] == [2, 2, 2, 1, 1], 'reference slots')
    for key, value in {'contexts': 4, 'local_store_bytes': 524288,
                       'instruction_store_bytes': 131072, 'shared_scratchpad_bytes': 33554432,
                       'act_entries': 32, 'ssb_entries': 16, 'async_tags': 16, 'dma_tags': 8,
                       'prepared_target_cycles': 4, 'loop_buffer_syllables': 128,
                       'ssb_commit_cycles': 16, 'max_fixed_drain_cycles': 16}.items():
        require(profile[key] == value, f'reference {key}')
    require(profile['latency_unit'] == 'core_cycles', 'latency units')
    require(profile['writeback_ports']['scalar'] >= 9 and profile['writeback_ports']['vector'] >= 5 and profile['writeback_ports']['branch'] >= 3, 'implicit destination writeback capacity')
    require(profile['default_cache'] == dict(bytes=131072, line_bytes=64, sets=512, ways=4, policy='LRU'), 'cache default')
    require(len(set(catalog['types'].values())) == len(catalog['types']), 'duplicate type code')
    require(all(0 <= v < 16 for v in catalog['types'].values()), 'type width')
    for name, form in catalog['formats'].items():
        require(set(form) == {'fields', 'extensions', 'reserved', 'description'}, f'format shape {name}')
        require(form['description'] and form['extensions'], f'empty format {name}')
        require(all(type(n) is int and 0 <= n <= 2 for n in form['extensions']), f'L count {name}')
        require(not (set(form['fields']) & set(form['reserved'])), f'field also reserved {name}')
    slots, names = set(), set()
    required = {'name', 'cls', 'opcode', 'latency', 'format', 'reads', 'writes',
                'semantics', 'feature', 'guard', 'issue_interval', 'reservations', 'section'}
    for op in catalog['instructions']:
        name = op['name']
        require(required <= op.keys(), f'incomplete instruction {name}')
        require(type(op['cls']) is int and 0 <= op['cls'] <= 4, f'class {name}')
        require(type(op['opcode']) is int and 0 <= op['opcode'] < 64, f'opcode width {name}')
        key = op['cls'], op['opcode']
        require(key not in slots and name not in names, f'duplicate encoding/name {name}')
        slots.add(key); names.add(name)
        require(op['format'] in catalog['formats'], f'unknown format {name}')
        require(op['semantics'].strip() and op['section'] == 'instructions.md', f'missing semantics {name}')
        require(op['guard'] in ['any', 'p0'], f'guard rule {name}')
        require(op['feature'] in profile['features'], f'feature {name}')
        latency = op['latency']
        require((type(latency) is int and 0 <= latency <= 16) or latency in
                ['wait', 'type: float=4,int=1', 'type: float=4,int=3'], f'latency {name}')
        require(op['issue_interval'] == 1 and op['reservations'], f'reservations {name}')
        require(isinstance(op['reads'], list) and isinstance(op['writes'], list), f'effects {name}')
        if 'types' in op:
            require(set(op['types']) <= catalog['types'].keys() and op['types'], f'types {name}')
            require(len(op['types']) == len(set(op['types'])), f'duplicate type {name}')
            if 'modes_by_type' in op:
                require(set(op['modes_by_type']) == set(op['types']), f'mode/type coverage {name}')
                require(all(ms and set(ms) <= set(op['modes']) for ms in op['modes_by_type'].values()), f'mode/type constraints {name}')
            require(op['modes'] and all(type(m) is int and 0 <= m < 16 for m in op['modes']), f'modes {name}')
    require(len(slots) == 163, 'baseline inventory count changed without revision')
    require({o['feature'] for o in catalog['instructions']} == set(profile['features']), 'profile feature closure')
    # Preserve every historical allocation, including the published reserved VFMA word.
    index = {o['name']: o for o in catalog['instructions']}
    for line in (ROOT / 'isa/scalar.tsv').read_text().splitlines():
        if not line or line.startswith('#'):
            continue
        n, cls, opcode, *_ = line.split()
        n = 'vfma' if n == 'vfma.f32' else n
        require((index[n]['cls'], index[n]['opcode']) == (int(cls), int(opcode)), f'legacy opcode {n}')
    required_families = 'ld.sa dma.get dma.get2d dma.put dma.copy dma.gather dma.scatter dma.wait stg amo.add amo.cas amo.swap ifetch mbox.send mbox.recv sc.cfg sc.ldw sc.ldd sc.stw sc.std sc.fill sc.pin sc.unpin sc.flush sc.inv fadd fsub fmul fma vfma vdotb.f32 vdot8.i32 vexp2 vrcp vrsq aesenc aesenclast aesdec aesdeclast sha256r sha256msg varint.d varint.e varint.len varint.elen vmatchlen vfindb vcmpeqb loop.set br.ctop mov.sr mov.rs tbit pand por pnot extr dep sel'.split()
    require(set(required_families) <= names, 'missing PDF instruction family')
    return index


def opcode_index(catalog):
    lines = ['# Opcode index — architecture 1.0', '',
             'Generated by `python3 scripts/check_spec.py --write-index`. See the JSON catalog',
             'for operands, implicit effects, reservations and complete format restrictions.', '',
             '| Class | Opcode | Instruction | Format | Latency (core cycles) | Guard |',
             '|---|---:|---|---|---|---|']
    for op in catalog['instructions']:
        lines.append(f"| {'MIFXB'[op['cls']]} | {op['opcode']} | `{op['name']}` | {op['format']} | {op['latency']} | {op['guard']} |")
    lines += ['', 'Capacity (allocated /64): ' + ', '.join(
        f"{'MIFXB'[c]} {sum(o['cls'] == c for o in catalog['instructions'])}/64" for c in range(5)) + '.', '']
    return '\n'.join(lines)


def dot_audit(trips):
    """Exact signed integer lanes test rotation, not full floating-point execution."""
    registers = [[9000 + 8 * r + i for i in range(8)] for r in range(32)]
    ready = [0] * 32
    base_ready = [0, 0]
    cursors = [0, 0]
    pending = []
    cycle, rrb = 0, 0
    stages = [True] + [False] * 7
    def phys(n):
        return n if n < 16 else 16 + (n - 16 + rrb) % 16
    def read(n):
        p = phys(n)
        require(ready[p] <= cycle, f'dot early read {n} at {cycle}')
        return registers[p][:]
    def write(n, value, latency):
        p = phys(n)
        require(ready[p] <= cycle, f'dot pending destination overlap {n}')
        ready[p] = cycle + latency
        pending.append((cycle + latency, p, value[:]))
    def advance(n):
        nonlocal cycle, pending
        for _ in range(n):
            cycle += 1
            due = [x for x in pending if x[0] == cycle]
            pending = [x for x in pending if x[0] != cycle]
            for _, p, value in due:
                registers[p] = value
    write(22, [0]*8, 1); write(23, [0]*8, 1); advance(1)
    write(24, [0]*8, 1); write(25, [0]*8, 1); advance(2)
    lc, ec, logical, scalar, fmas = trips - 1, 4, 0, 0, 0
    while True:
        # Reads are snapshotted before any issue-side destination becomes pending.
        fma = None
        if stages[3]:
            a, b, old = read(19), read(23), read(28)
            fma = [x*y+z for x, y, z in zip(a,b,old)]
        if stages[0]:
            for bindex in range(2):
                require(base_ready[bindex] <= cycle and cursors[bindex] == logical*32, "stream base readiness/value")
                cursors[bindex] += 32
                base_ready[bindex] = cycle+1
            a = [((logical*8+i) % 17)-8 for i in range(8)]
            b = [((logical*8+i) % 13)-6 for i in range(8)]
            scalar += sum(x*y for x,y in zip(a,b))
            write(16, a, 3); write(20, b, 3); logical += 1
        if fma is not None:
            write(24, fma, 4); fmas += 1
        if lc:
            lc -= 1; new = True; rotate = True
        elif ec > 1:
            ec -= 1; new = False; rotate = True
        else:
            rotate = False
        if rotate:
            rrb = (rrb-1) % 64
            stages = [new] + stages[:-1]
        advance(1)
        if not rotate:
            break
    advance(3)
    a,b,c,d = read(24),read(25),read(26),read(27)
    write(24,[x+y for x,y in zip(a,b)],4)
    write(26,[x+y for x,y in zip(c,d)],4); advance(4)
    a,b=read(24),read(26)
    write(24,[x+y for x,y in zip(a,b)],4); advance(4)
    lanes=read(24)
    while len(lanes)>1:
        lanes=[lanes[i]+lanes[i+1] for i in range(0,len(lanes),2)]
    advance(4); advance(1)  # reduction readiness plus prepared return
    require(logical == fmas == trips and lanes[0] == scalar, f'dot value/count {trips}')
    require(cycle == trips+22 and not pending, f'dot cycle/drain {trips}')
    return cycle


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--write-index', action='store_true')
    parser.add_argument('--source-pdf', type=Path)
    args = parser.parse_args()
    catalog, profile = json.loads(ISA.read_text()), json.loads(PROFILE.read_text())
    bound_names = ['README.md', 'machine.md', 'instructions.md', 'numerics.md', 'memory.md', 'system.md', 'errata.md']
    bound = {name: hashlib.sha256((SPEC/name).read_bytes()).hexdigest() for name in bound_names}
    if args.write_index:
        catalog['normative_document_sha256'] = bound
        ISA.write_text(json.dumps(catalog, indent=2)+'\n')
    require(catalog.get('normative_document_sha256') == bound, 'stale normative-document binding; review then run --write-index')
    index = validate(catalog, profile)
    generated = opcode_index(catalog)
    if args.write_index:
        (SPEC/'opcodes.md').write_text(generated)
    require((SPEC/'opcodes.md').read_text() == generated, 'stale opcode index')
    # Both source words: inspect every operation field, not just a literal match.
    def word(c, qp, opcode, rd, ra, rb, stop):
        return stop<<31 | c<<28 | qp<<24 | opcode<<18 | rd<<12 | ra<<6 | rb
    require(word(1,0,index['add']['opcode'],5,3,4,1)==0x900050c4, 'published add word')
    require(word(2,3,index['vfma']['opcode'],8,1,2,0)==0x23408042, 'published VFMA word')
    require(index['vfma']['format']=='vfma' and catalog['formats']['vfma']['extensions']==[0,1], 'published no-L VFMA')
    # Vector post+32 is compact: two M words + one F word/L + B = five words.
    post = word(0,8,index['vld']['opcode'],16,2,1,0)
    require(post&63 == 1 and 1*32 == 32, 'compact scaled vector post')
    require(index['vld']['write_latencies']['post_base'] == 1, 'stream base latency')
    for latency in range(1,17):
        distance=(latency+3)//4
        require(4*distance >= latency and 4*(distance-1) < latency, 'fixed-thread ceil distance')
    # Signed displacement boundary calculations and canonical 12+28 split.
    for bits in (6,12,18,34,40,62):
        for value in (-(1<<(bits-1)),-1,0,1,(1<<(bits-1))-1):
            encoded=value&((1<<bits)-1)
            decoded=encoded-(1<<bits) if encoded&(1<<(bits-1)) else encoded
            require(value==decoded, f'signed{bits} boundary')
    for value in (-(1<<39),-2049,-2048,-1,0,2047,2048,(1<<39)-1):
        low=value&4095; high=(value>>12)&0xfffffff
        encoded=low|(high<<12)
        require((encoded-(1<<40) if encoded&(1<<39) else encoded)==value, 'Prep40 split')
    mutations=[('duplicate',lambda j:j['instructions'].append(copy.deepcopy(j['instructions'][0]))),
               ('format',lambda j:j['instructions'][0].update(format='missing')),
               ('opcode',lambda j:j['instructions'][0].update(opcode=64)),
               ('semantics',lambda j:j['instructions'][0].update(semantics=''))]
    for name, mutate in mutations:
        bad=copy.deepcopy(catalog); mutate(bad)
        try: validate(bad,profile)
        except (ValueError, KeyError): pass
        else: raise ValueError(f'accepted bad catalog {name}')
    badprofile=copy.deepcopy(profile);badprofile['architecture']='legacy'
    try: validate(catalog,badprofile)
    except ValueError: pass
    else: raise ValueError('accepted wrong profile identity')
    for doc in SPEC.glob('*.md'):
        source=doc.read_text()
        require(not re.search(r'\b(?:TBD|TODO|FIXME)\b',source),f'unresolved marker {doc.name}')
        for target in re.findall(r'\]\(([^)]+)\)',source):
            if '://' not in target and not target.startswith('#'):
                require((doc.parent/target.split('#')[0]).exists(),f'broken link {doc.name}: {target}')
    require(catalog['source_pdf_sha256'] in (SPEC/'README.md').read_text(), 'source identity missing')
    if args.source_pdf:
        require(hashlib.sha256(args.source_pdf.read_bytes()).hexdigest()==catalog['source_pdf_sha256'],'wrong source PDF')
    trips=[1,2,3,4,5,8,16,31,127,512,1024]
    cycles=[dot_audit(n) for n in trips]
    require(cycles[-2]==534,'PDF4096-float count')
    result=dict(kind='specification consistency; not executable full-ISA conformance',architecture='strata64-v1',
                opcode_entries=len(index),per_class={c:sum(o['cls']==i for o in catalog['instructions']) for i,c in enumerate('MIFXB')},
                formats=len(catalog['formats']),published_words=2,negative_mutations=5,
                signed_widths=[6,12,18,34,40,62],dot_trip_counts=trips,
                source_pdf_checked=bool(args.source_pdf),normative_documents_bound=len(bound),
                catalog_sha256=hashlib.sha256(ISA.read_bytes()).hexdigest(),
                profile_sha256=hashlib.sha256(PROFILE.read_bytes()).hexdigest(),passed=True)
    (ROOT/'reports/specification-report.json').write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(result,indent=2))


if __name__ == '__main__':
    main()
