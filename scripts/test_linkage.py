#!/usr/bin/env python3
"""Code-object CLI integration and independent, seeded branch-graph oracles."""
from pathlib import Path
from baseline import command as baseline_command
import hashlib,json,random,subprocess
root=Path(__file__).resolve().parents[1]
def cmd(*args,ok=True):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if ok and p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p
cmd('cargo','build','--offline')
work=root/'build/linkage';work.mkdir(parents=True,exist_ok=True)
tool=str(root/'target/debug/strata')
def assemble(name,text,profile='rtl-scalar-core-test'):
    path=work/(name+'.s');path.write_text(text)
    output=path.with_suffix('.o');cmd(tool,'object',str(path),str(output),'--profile',profile)
    return output
comparisons=0;random_cases=[];rng=random.Random(0x5764)
for case in range(24):
    count=rng.randrange(2,8);objects=[];expected=0
    for n in range(count):
        value=rng.randrange(-10000,10000);expected=(expected+value)&((1<<64)-1)
        text=f'.global f{n}\n'+(f'.extern f{n+1}\n' if n+1<count else '')
        text+=f'f{n}: {{ br common }}\ncommon: {{ addi r8 = r8, {value} }}\n'
        text+=f'{{ br f{n+1} }}\n' if n+1<count else '{ halt }\n'
        objects.append(assemble(f'graph-{case}-{n}',text))
    rng.shuffle(objects);out=work/'graph.elf'
    cmd(tool,'link',*map(str,objects),'-o',str(out),'--entry','f0')
    for engine in ['run','interpret']:
        result=cmd(tool,engine,str(out)).stdout
        assert int(result.split('r8=')[1].split()[0])==expected,(case,result,expected)
        comparisons+=1
    random_cases.append({'objects':count,'result':expected,'code_bytes':out.stat().st_size-4096})
    # An identical link order reproduces exact executable bytes and map text.
    before=out.read_bytes(),out.with_suffix('.map').read_bytes()
    cmd(tool,'link',*map(str,objects),'-o',str(out),'--entry','f0')
    assert before==(out.read_bytes(),out.with_suffix('.map').read_bytes())
start=assemble('start',(root/'examples/link-start.s').read_text())
multiply=assemble('multiply',(root/'examples/link-multiply.s').read_text())
listing=cmd(tool,'symbols',str(start)).stdout
assert 'undefined\tglobal\tmultiply' in listing and 'Branch18' in listing
cmd(tool,'link',str(start),str(multiply),'-o',str(work/'example.elf'))
for engine in ['run','interpret']:
    assert cmd(tool,engine,str(work/'example.elf')).stdout.startswith('r8=42 ');comparisons+=1
# Preserve the existing source-concatenation command, without object directives.
(work/'legacy-a.s').write_text('{ movi r8 = 41 }\n{ br next }\n')
(work/'legacy-b.s').write_text('next: { addi r8 = r8, 1 }\n{ halt }\n')
cmd(tool,'link',str(work/'legacy-a.s'),str(work/'legacy-b.s'),'-o',str(work/'legacy.elf'))
assert cmd(tool,'run',str(work/'legacy.elf')).stdout.startswith('r8=42 ');comparisons+=1
bad=work/'rejected.elf';bad_map=bad.with_suffix('.map')
def reject(args,diagnostic):
    bad.unlink(missing_ok=True);bad_map.unlink(missing_ok=True)
    p=cmd(tool,*args,ok=False)
    assert p.returncode and diagnostic in p.stderr,(args,p.stdout,p.stderr)
    assert not bad.exists() and not bad_map.exists()
missing=assemble('missing','.extern missing\n{ br missing }')
duplicate=assemble('duplicate','.global multiply\nmultiply: { halt }')
other=assemble('other','{ halt }','rtl-scalar-core')
load=assemble('load','{ ld.lsd r8 = [r0] }')
consumer=assemble('consumer','{ add r9 = r8, r0 }\n{ halt }')
reject(['link',str(missing),'-o',str(bad)],'unresolved')
reject(['link',str(multiply),str(duplicate),'-o',str(bad)],'duplicate')
reject(['link',str(multiply),str(other),'-o',str(bad)],'profile')
reject(['link',str(multiply),'-o',str(bad),'--profile','rtl-scalar-core'],'profile')
reject(['link',str(start),str(work/'legacy-b.s'),'-o',str(bad)],'mix')
reject(['link',str(load),str(consumer),'-o',str(bad)],'read before ready')
reject(['link',str(multiply),'-o',str(bad),'--entry','absent'],'entry')
reject(['link',str(multiply),'-o',str(bad),'--entry','multiply','--entry','multiply'],'duplicate')
original=hashlib.sha256(start.read_bytes()).hexdigest()
p=cmd(tool,'link',str(start),'-o',str(start),ok=False)
assert p.returncode and 'overwrite' in p.stderr and hashlib.sha256(start.read_bytes()).hexdigest()==original
(root/'build/linkage-test-report.json').write_text(json.dumps({'result':'pass','oracle_comparisons':comparisons,'seeded_graphs':random_cases,'cli_rejections':9,'checks':['scoped_labels','entry_stub','reproducible_bytes_and_maps','legacy_source_link','cross_object_timing','profile_binding','output_preservation']},indent=2)+'\n')
print(f'PASS: {comparisons} linked-object oracle comparisons and 9 CLI rejection cases')
