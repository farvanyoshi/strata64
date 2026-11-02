#!/usr/bin/env python3
"""The gated all-mode default must preserve ABI/allocation/legacy defaults."""
from pathlib import Path
import json,subprocess,os,shutil
root=Path(__file__).resolve().parents[1];work=root/'build/control-defaults';work.mkdir(parents=True,exist_ok=True)
def cmd(*args):
    p=subprocess.run(args,cwd=root,text=True,capture_output=True)
    if p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p.stdout
src=work/'input.c';src.write_text('''typedef unsigned long U;
static volatile U table[4];
__attribute__((noinline)) static U leaf(U i){table[i]=i+1;return i+1;}
U kernel(U n){U sum=0;for(U i=0;i<n;i++)sum+=leaf(i);return sum;}
''')
comparisons=0
for compiler in ['compile-llvm','compile-calls','compile-native','compile-units']:
    for mode in ['default','all','baseline']:
        out=work/(compiler+'-'+mode+'.elf')
        args=[compiler,'kernel',str(out),str(src)] if compiler=='compile-units' else [compiler,str(src),'kernel',str(out)]
        cmd('target/debug/strata',*args,'--profile','rtl-scalar-core-test',*(['--control-flow',mode] if mode!='default' else []))
        assembly=out.with_suffix('.s').read_text();assert 'regalloc=block-local' in assembly
        if mode=='baseline':assert 'control-flow=baseline' in assembly and 'br.cloop' not in assembly and 'bprep' not in assembly
        else:assert 'loop-exits=split' in assembly and 'control-flow=all' in assembly and 'br.cloop' in assembly and 'fallback to baseline' not in assembly
        if compiler in ['compile-calls','compile-units']:assert 'L_return_dispatch' in assembly and 'br.call' not in assembly
        if compiler=='compile-llvm':assert 'abi=inlined' in assembly and 'br.call' not in assembly
        if compiler=='compile-native':assert 'abi=native' in assembly and 'br.call b0' in assembly
        for engine in ['run','interpret']:
            assert cmd('target/debug/strata',engine,str(out),'--arg','4').startswith('r8=10 ');comparisons+=1
    assert (work/(compiler+'-default.elf')).read_bytes()==(work/(compiler+'-all.elf')).read_bytes(),compiler
    explicit=work/(compiler+'-split.elf');args=[compiler,'kernel',str(explicit),str(src)] if compiler=='compile-units' else [compiler,str(src),'kernel',str(explicit)]
    cmd('target/debug/strata',*args,'--profile','rtl-scalar-core-test','--control-flow','all','--loop-exits','split')
    assert explicit.read_bytes()==(work/(compiler+'-default.elf')).read_bytes(),compiler

cmd('target/debug/strata','compile-units','kernel',str(work/'mixed.elf'),'examples/units-main.c','examples/units-leaf.c','examples/units-mix.rs','--profile','rtl-scalar-core-test')
assert 'L_return_dispatch' in (work/'mixed.s').read_text() and 'control-flow=all' in (work/'mixed.s').read_text()
for engine in ['run','interpret']:
    assert cmd('target/debug/strata',engine,str(work/'mixed.elf'),'--arg','6','--arg','7').startswith('r8=72 ');comparisons+=1
cmd('clang','--target=riscv64-unknown-none-elf','-S','-emit-llvm','-O1','-ffreestanding','-fno-vectorize','-fno-slp-vectorize',str(src),'-o',str(work/'input.ll'))
for mode in ['default','all']:
    cmd('build/strata-llc',str(work/'input.ll'),'kernel',str(work/(mode+'.s')),'1024',*(['--control-flow','all'] if mode=='all' else []))
assert (work/'default.s').read_text()==(work/'all.s').read_text()
cmd('target/debug/strata','compile','examples/sum.ll','sum',str(work/'legacy.elf'))
assembly=(work/'legacy.s').read_text();assert 'br.cloop' not in assembly and 'bprep' not in assembly
assert cmd('target/debug/strata','run',str(work/'legacy.elf'),'--arg','10').startswith('r8=45 ')
# Relocated/release CLI entry points must verify using the running CLI rather
# than an assumed debug-build path. The proxy checks the exact process argument.
relocated=work/'relocated'/'strata';relocated.parent.mkdir(exist_ok=True);shutil.copy2(root/'target/debug/strata',relocated)
proxy=work/'verifier-proxy.py';proxy.write_text('#!/usr/bin/env python3\nimport os,sys\nassert sys.argv[sys.argv.index("--verify-tool")+1]==os.environ["EXPECTED_VERIFIER"]\nos.execv('+repr(str(root/'build/strata-llc'))+',sys.argv)\n');proxy.chmod(0o700)
env=os.environ.copy();env.pop('STRATA_VERIFY_TOOL',None);env['EXPECTED_VERIFIER']=str(relocated);env['STRATA_LLC']=str(proxy)
p=subprocess.run([str(relocated),'compile-llvm',str(src),'kernel',str(work/'relocated.elf'),'--profile','rtl-scalar-core-test'],cwd=root,env=env,text=True,capture_output=True)
assert p.returncode==0,(p.stdout,p.stderr)
assert cmd('target/debug/strata','run',str(work/'relocated.elf'),'--arg','4').startswith('r8=10 ')
(root/'build/control-default-test-report.json').write_text(json.dumps({'result':'pass','oracle_comparisons':comparisons,'typed_default':'all','loop_exits_default':'split','native_calls_opt_in':True,'allocator_default':'block-local','legacy_text_compiler_unchanged':True,'standalone_default_verified':True,'relocated_verifier_path_checked':True,'checks':['default_equals_explicit_all_bytes','four_typed_commands','baseline_retained','call_ABI_defaults_retained','standalone_deterministic_output']},indent=2)+'\n')
print(f'PASS: {comparisons} default/explicit/baseline oracle comparisons; ABI/allocator/legacy defaults preserved')
