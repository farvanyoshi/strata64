#!/usr/bin/env python3
"""Software division/remainder lowering, using Python integer oracles."""
from pathlib import Path
from baseline import command as baseline_command
import json,random,re,subprocess
root=Path(__file__).resolve().parents[1];tool=str(root/'target/debug/strata')
def cmd(*args,ok=True):
    p=subprocess.run(baseline_command(args),cwd=root,text=True,capture_output=True)
    if ok and p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p
cmd('cargo','build','--offline')
work=root/'build/division';work.mkdir(parents=True,exist_ok=True)
rng=random.Random(0xd164);comparisons=0;records=[];mask64=(1<<64)-1
def check(path,a,b,expected):
    global comparisons
    cycles=[]
    for engine in ['run','interpret']:
        out=cmd(tool,engine,str(path),'--arg',str(a&mask64),'--arg',str(b&mask64)).stdout
        assert int(out.split('r8=')[1].split()[0])==expected,(path,a,b,expected,out)
        cycles.append(int(out.split('cycles=')[1].split()[0]));comparisons+=1
    assert cycles[0]==cycles[1]
    return cycles[0]
def ir(bits,op):
    head='define i64 @kernel(i64 %arg_a,i64 %arg_b){\n'
    if bits<64:head+=f'%a=trunc i64 %arg_a to i{bits}\n%b=trunc i64 %arg_b to i{bits}\n'
    else:head+='%a=add i64 %arg_a,0\n%b=add i64 %arg_b,0\n'
    head+=f'%value={op} i{bits} %a,%b\n'
    return head+(f'%result=zext i{bits} %value to i64\nret i64 %result\n}}' if bits<64 else 'ret i64 %value\n}')
def signed(value,bits):return value-(1<<bits) if value>>(bits-1) else value
for bits in [1,8,16,32,64]:
    limit=1<<bits;mask=limit-1
    for op in ['udiv','urem','sdiv','srem']:
        if bits==1 and op[0]=='s':continue
        source=work/f'{op}-{bits}.ll';source.write_text(ir(bits,op));output=source.with_suffix('.elf')
        cmd(tool,'compile-llvm',str(source),'kernel',str(output),'--profile','rtl-scalar-core-test')
        if op[0]=='s':
            minimum=-(1<<(bits-1));maximum=(1<<(bits-1))-1
            pairs=[(minimum,1),(minimum,-1),(minimum,minimum),(maximum,-1),(-1,maximum),(-7,3),(7,-3),(-7,-3),(0,-1)]
            pairs+=[(signed(rng.randrange(limit),bits),signed(rng.randrange(1,limit),bits)) for _ in range(12)]
        else:
            pairs=[(0,1),(mask,1),(mask,mask),(mask,limit//2),(limit//2,max(1,limit//2-1)),(0,mask),(max(0,mask-1),mask),(1,mask)]
            pairs+=[(rng.randrange(limit),rng.randrange(1,limit)) for _ in range(12)]
        totals=set()
        for a,b in pairs:
            if op=='sdiv' and a==-(1<<(bits-1)) and b==-1:continue
            q=abs(a)//abs(b)
            if (a<0)!=(b<0):q=-q
            expected=(a-q*b if op.endswith('rem') else q)&mask
            totals.add(check(output,a,b,expected))
        assert len(totals)==1,(bits,op,'data-dependent normal-path timing',totals)
        records.append({'width':bits,'operation':op,'cycles':next(iter(totals)),'code_bytes':output.stat().st_size-4096,'fixed_normal_path_timing':True})
# Source frontends, multiple live values and a spill-all reference strategy.
for language in ['c','rs']:
    output=work/f'frontend-{language}.elf'
    cmd(tool,'compile-calls',f'examples/division.{language}','kernel',str(output),'--profile','rtl-scalar-core-test')
    for a,b in [(0,1),(17,3),(mask64,mask64),(mask64,1<<63),(mask64-1,7)]:
        d=b|1 if language=='rs' else b
        expected=((a//d)*13+(a%d)+(a^17 if language=='c' else 0))&mask64
        check(output,a,b,expected)
source=work/'live.ll';source.write_text('define i64 @kernel(i64 %a,i64 %b){%live=xor i64 %a,17\n%q=udiv i64 %a,%b\n%r=urem i64 %a,%b\n%p=mul i64 %q,13\n%t=add i64 %p,%r\n%v=add i64 %t,%live\nret i64 %v}')
for flag in [[],['--spill-all']]:
    asm=work/'live.s';output=work/'live.elf'
    cmd('build/strata-llc',str(source),'kernel',str(asm),'1024',*flag)
    cmd(tool,'asm',str(asm),str(output),'--profile','rtl-scalar-core-test')
    for a,b in [(0,1),(17,3),(mask64,1<<63)]:check(output,a,b,((a//b)*13+a%b+(a^17))&mask64)
# Generated arithmetic failure is an explicit existing data fault. Both engines
# reject the generated invalid access; no new ISA trap code is invented.
faults=0
for op,args in [('udiv',[7,0]),('urem',[7,0]),('sdiv',[7,0]),('srem',[7,0]),('sdiv',[1<<63,mask64])]:
    output=work/f'{op}-64.elf';messages=[]
    for engine in ['run','interpret']:
        p=cmd(tool,engine,str(output),'--arg',str(args[0]),'--arg',str(args[1]),ok=False)
        assert p.returncode and 'out-of-bounds' in p.stderr,(op,p.stdout,p.stderr)
        messages.append(p.stderr);faults+=1
    # CLI diagnostics have different context prefixes. Structured fault PCs,
    # cycles and causes are compared separately by the Rust/RTL regression.
    assert re.sub(r'pc \d+: ', '', messages[0])==messages[1]
(root/'build/division-test-report.json').write_text(json.dumps({'result':'pass','oracle_comparisons':comparisons,'fault_executions':faults,'records':records,'checks':['all_supported_integer_widths','unsigned_high_bit_divisors','signed_sign_combinations','minimum_values','seeded_inputs','fixed_normal_path_iteration_count','C_and_Rust_frontends','resident_and_spilled_live_values','divide_by_zero_and_signed_overflow_faults']},indent=2)+'\n')
print(f'PASS: {comparisons} division/remainder oracle comparisons and {faults} arithmetic fault executions')
