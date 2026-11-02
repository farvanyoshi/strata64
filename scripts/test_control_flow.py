#!/usr/bin/env python3
"""Four lowering modes x three allocators, independent oracles and fetched RTL."""
from pathlib import Path
import csv,json,os,random,re,subprocess,time,sys,hashlib
root=Path(__file__).resolve().parents[1];work=root/'build/control';work.mkdir(parents=True,exist_ok=True)
tool=str(root/'target/debug/strata');mask=(1<<64)-1
exit_mode=sys.argv[sys.argv.index('--loop-exits')+1] if '--loop-exits' in sys.argv else 'staged'
assert exit_mode in ['staged','split']
def cmd(*args,ok=True,env=None):
    args=list(args)
    typed=Path(args[0]).name=='strata' and len(args)>1 and args[1] in ['compile-llvm','compile-native','compile-calls','compile-units']
    backend=Path(args[0]).name=='strata-llc' and len(args)>=5 and args[1]!='--link'
    if (typed or backend) and '--loop-exits' not in args:args+=['--loop-exits',exit_mode]
    p=subprocess.run(args,cwd=root,text=True,capture_output=True,env=env)
    if ok and p.returncode:raise RuntimeError(f'{args}\n{p.stdout}\n{p.stderr}')
    return p
cmd('cargo','build','--offline')
for full in [False,True]:
    cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core',*(['-Ptb_scalar_core.CODE_WORDS=32768','-Ptb_scalar_core.LOCAL_BYTES=524288'] if full else []),'-o',str(work/('core-full' if full else 'core')),'rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
fixtures=[]
# (name,source,extension,ABI,full-capacity,inputs,independent result oracle)
fixtures.append(('memory',(root/'examples/memory_kernel.c').read_text(),'c','inline',False,[(128,0),(128,1),(128,10)],lambda base,n:(s:=sum(i*7+3 for i in range(n)))+(s>>3)))
fixtures.append(('nested_calls','''#include <stdint.h>
__attribute__((noinline)) uint64_t leaf(uint64_t n,uint64_t seed){volatile uint64_t *p=(volatile uint64_t*)(uintptr_t)128;for(uint64_t j=0;j<n;j++)p[j]=seed+j;return seed+1;}
uint64_t kernel(uint64_t n,uint64_t m){uint64_t result=0;for(uint64_t i=0;i<n;i++)for(uint64_t j=0;j<m;j++)result+=leaf(j,i);return result;}
''','c','native',False,[(0,0),(1,0),(1,1),(3,4)],lambda n,m:m*n*(n+1)//2))
fixtures.append(('recursive','''#include <stdint.h>
static volatile uint64_t tick;
__attribute__((noinline)) uint64_t fold(uint64_t depth,uint64_t n){tick=tick+1;if(!depth)return 1;uint64_t result=0;for(uint64_t i=0;i<n;i++)result+=fold(depth-1,n)+i;return result;}
uint64_t kernel(uint64_t depth,uint64_t n){return fold(depth,n);}
''','c','native',True,[(0,0),(1,0),(2,2)],lambda d,n:sum(n**k for k in range(d))*n*(n-1)//2+n**d))
fixtures.append(('borrowed','''#include <stdint.h>
__attribute__((noinline)) void update(uint64_t *p,uint64_t n,uint64_t x){for(uint64_t j=0;j<n;j++)p[j]+=x;}
uint64_t kernel(uint64_t n,uint64_t seed){uint64_t values[2]={seed,seed+1};for(uint64_t i=0;i<n;i++)update(values,2,i+1);return values[0]*3+values[1]*5;}
''','c','native',False,[(0,7),(1,7),(4,7)],lambda n,seed:(8*seed+5+4*n*(n+1))&mask))
def mutual_oracle(d,n):
    e,o=1,2
    for _ in range(d):e,o=n*o+n*(n-1)//2,n*e+n*(n-1)//2
    return e
fixtures.append(('mutual','''#include <stdint.h>
static volatile uint64_t tick;
uint64_t odd(uint64_t,uint64_t);
__attribute__((noinline)) uint64_t even(uint64_t depth,uint64_t n){tick++;if(!depth)return 1;uint64_t result=0;for(uint64_t i=0;i<n;i++)result+=odd(depth-1,n)+i;return result;}
__attribute__((noinline)) uint64_t odd(uint64_t depth,uint64_t n){tick++;if(!depth)return 2;uint64_t result=0;for(uint64_t i=0;i<n;i++)result+=even(depth-1,n)+i;return result;}
uint64_t kernel(uint64_t depth,uint64_t n){return even(depth,n);}
''','c','native',True,[(0,0),(1,2),(2,2)],mutual_oracle))
phi='''define i64 @kernel(i64 %n, i64 %seed) {
entry: br label %header
header:
 %i = phi i64 [0,%entry], [%inc,%body]
 %a = phi i64 [%seed,%entry], [%b,%body]
 %b = phi i64 [1,%entry], [%sum,%body]
 %test = icmp ult i64 %i,%n
 br i1 %test,label %body,label %exit
body:
 %sum = add i64 %a,%b
 %inc = add nuw i64 %i,1
 br label %header
exit:
 %a3 = mul i64 %a,3
 %b5 = mul i64 %b,5
 %v = add i64 %a3,%b5
 %v2 = add i64 %v,%i
 ret i64 %v2
}
'''
def phi_oracle(n,seed):
    a,b=seed,1
    for _ in range(n):a,b=b,(a+b)&mask
    return (3*a+5*b+n)&mask
fixtures.append(('phi_cycles',phi,'ll','inline',False,[(0,3),(1,3),(2,3),(7,3)],phi_oracle))
fixtures.append(('rust_memory',(root/'examples/memory_kernel.rs').read_text(),'rs','native',True,[(128,0),(128,1),(128,10)],lambda base,n:sum(i*7+3 for i in range(n))))
fixtures.append(('division_loop',"""#include <stdint.h>
uint64_t kernel(uint64_t n,uint64_t seed){volatile uint64_t *p=(volatile uint64_t*)(uintptr_t)128;uint64_t sum=0,d=(seed&7)+1;for(uint64_t i=0;i<n;i++){sum+=((i+seed)/d)^((i*7+5)%d);p[i]=sum;}return sum;}
""",'c','inline',False,[(0,7),(1,7),(4,7)],lambda n,seed:sum(((i+seed)//((seed&7)+1))^((i*7+5)%((seed&7)+1)) for i in range(n))))
# Forty live cyclic PHIs force pressure overflow and preserve final exit values.
pressure='define i64 @kernel(i64 %n,i64 %seed) {\nentry: br label %header\nheader:\n%i = phi i64 [0,%entry],[%inc,%body]\n'
for k in range(40):pressure+=f'%v{k} = phi i64 [{k+1},%entry],[%u{k},%body]\n'
pressure+='%test = icmp ult i64 %i,%n\nbr i1 %test,label %body,label %exit\nbody:\n%inc = add nuw i64 %i,1\n'
for k in range(40):pressure+=f'%u{k} = add i64 %v{k},%v{(k+1)%40}\n'
pressure+='br label %header\nexit:\n'
for k in range(40):pressure+=f'%w{k} = mul i64 %v{k},{k+1}\n'
pressure+='%s1 = add i64 %w0,%w1\n'
for k in range(2,40):pressure+=f'%s{k} = add i64 %s{k-1},%w{k}\n'
pressure+='ret i64 %s39\n}\n'
def pressure_oracle(n,seed):
    v=list(range(1,41))
    for _ in range(n):v=[(v[k]+v[(k+1)%40])&mask for k in range(40)]
    return sum((k+1)*v[k] for k in range(40))&mask
fixtures.append(('pressure',pressure,'ll','inline',True,[(0,0),(1,0),(3,0)],pressure_oracle))
rng=random.Random(640311)
for case in range(4):
    multiplier=rng.randrange(3,20)|1;xor=rng.randrange(1,65536)
    source=f'''#include <stdint.h>
uint64_t kernel(uint64_t n,uint64_t seed){{volatile uint64_t *p=(volatile uint64_t*)(uintptr_t)128;uint64_t acc=seed;for(uint64_t i=0;i<n;i++){{acc=acc*{multiplier}+(i^seed);if((i+seed)&1)acc^={xor};p[i]=acc;}}return acc;}}
'''
    def oracle(n,seed,mul=multiplier,x=xor):
        acc=seed
        for i in range(n):
            acc=(acc*mul+(i^seed))&mask
            if (i+seed)&1:acc^=x
        return acc
    fixtures.append((f'random_{case}',source,'c','inline',False,[(0,7),(1,7),(5,7)],oracle))
op_classes={row.split()[0]:['M','I','F','X','B'][int(row.split()[1])] for row in (root/'isa/scalar.tsv').read_text().splitlines() if row and not row.startswith('#')}
if '--tail' in sys.argv:fixtures=[]
records=[];comparisons=0;rtl_cases=0
for name,source,ext,abi,full,inputs,oracle in fixtures:
    src=work/(name+'.'+ext);src.write_text(source);profile='rtl-scalar-core' if full else 'rtl-scalar-core-test'
    for allocator in ['spill-all','block-local','global']:
        results={}
        for mode in ['baseline','prepared','counted','all']:
            executable=work/(name+'-'+allocator+'-'+mode+'.elf');start=time.monotonic()
            command='compile-native' if abi=='native' else 'compile-llvm'
            out=cmd(tool,command,str(src),'kernel',str(executable),'--profile',profile,'--regalloc',allocator,'--control-flow',mode)
            elapsed=time.monotonic()-start;text=executable.with_suffix('.s').read_text();stats=None
            for index,args in enumerate(inputs):
                outputs=[];memories=[];controls=[]
                for engine in ['run','interpret']:
                    out=cmd(tool,engine,str(executable),'--arg',str(args[0]),'--arg',str(args[1]),'--trace',str(work/(engine+'.csv')),'--dump-local',str(work/(engine+'.bin')),'--dump-control',str(work/(engine+'.control'))).stdout
                    stats={k:int(v) for k,v in re.findall(r'(\w+)=(\d+)',out)}
                    assert stats['r8']==oracle(*args),(name,allocator,mode,engine,args,stats,oracle(*args))
                    outputs.append(stats);memories.append((work/(engine+'.bin')).read_bytes());controls.append((work/(engine+'.control')).read_text());comparisons+=1
                assert outputs[0]==outputs[1] and memories[0]==memories[1] and controls[0]==controls[1],(name,allocator,mode,'engine difference')
                if name in ['recursive','mutual']:assert int.from_bytes(memories[0][32:40],'little')==sum(args[1]**k for k in range(args[0]+1)),(name,'one-time initialization/recursive side effects')
                if name=='nested_calls' and args[0] and args[1]>1:assert memories[0][128:128+8*(args[1]-1)]==b''.join((args[0]-1+k).to_bytes(8,'little') for k in range(args[1]-1))
                if name=='memory':assert memories[0][128:128+args[1]*8]==b''.join((k*7+3).to_bytes(8,'little') for k in range(args[1]))
                if name.startswith('random'):
                    expected=b''.join(oracle(i+1,args[1]).to_bytes(8,'little') for i in range(args[0]));assert memories[0][128:128+args[0]*8]==expected
            assert stats is not None
            results[mode]=stats
            dis=cmd(tool,'dis',str(executable)).stdout.splitlines();bundles={int(label[1:-1]):line for label,line in zip(dis[0::2],dis[1::2])}
            slots={cls:0 for cls in ['M','I','F','X','B']};issue_rows=[row for row in csv.DictReader((work/'run.csv').open()) if not row['register']]
            for row in issue_rows:
                for instruction in bundles[int(row['pc'])].strip('{} ').split(' ; '):slots[op_classes[instruction.split(') ')[-1].split()[0]]]+=1
            code_bytes=int.from_bytes(executable.read_bytes()[96:104],'little')
            record={'case':name,'abi':abi,'profile':profile,'arguments':inputs[-1],'allocator':allocator,'mode':mode,'cycles':stats['cycles'],'code_bytes':code_bytes,'code_sha256':hashlib.sha256(executable.read_bytes()).hexdigest(),'frame_bytes':sum(map(int,re.findall(r'frame=(\d+)',text))),'spills':sum(map(int,re.findall(r'spills=(\d+)',text))),'data_bytes':stats['memory_bytes'],'compile_seconds':round(elapsed,5),'counted_loops':sum(map(int,re.findall(r'counted=(\d+)',text))),'fallback':'control-flow fallback' in text,'slot_reservations':slots,'reference_slot_utilization':sum(slots.values())/(8*stats['cycles']),'implemented_slot_utilization':sum(slots.values())/(5*stats['cycles'])}
            # Compare fetched RTL for all modes on core cross-block/PHI fixtures,
            # plus all allocators on nested calls, recursion and pressure.
            if (name in ['memory','phi_cycles'] or mode=='all') and not name.startswith('random'):
                args=inputs[-1];(work/'boot.s').write_text(f'{{ movi r8 = {args[0]} ; movi r9 = {args[1]} }}\n'+text)
                cmd(tool,'asm',str(work/'boot.s'),str(work/'boot.elf'),'--profile',profile);cmd(tool,'image',str(work/'boot.elf'),'build/core.hex','--profile',profile)
                expected=cmd(tool,'run',str(work/'boot.elf'),'--trace',str(work/'trace.csv'),'--dump-local',str(work/'expected.bin'),'--dump-control',str(work/'expected.control')).stdout
                issues=[];regs=[0]*64
                for row in csv.DictReader((work/'trace.csv').open()):
                    if not row['register']:issues.append((int(row['cycle']),int(row['pc'])))
                    elif row['register'].startswith('r'):regs[int(row['register'][1:])]=int(row['value'])
                rtl=cmd('vvp',str(work/('core-full' if full else 'core')),'+native','+all_memory','+write_while_running','+stale_bitmap').stdout.splitlines()
                cycles=int(next(l.split()[1] for l in rtl if l.startswith('CYCLES ')));actual_issues=[tuple(map(int,l.split()[1:])) for l in rtl if l.startswith('ISSUE ')]
                actual_regs=[int(l.split()[2]) for l in rtl if l.startswith('REG ')];memory=b''.join(int(l.split()[2]).to_bytes(8,'little') for l in rtl if l.startswith('MEM '))
                control='\n'.join(l for l in rtl if l.split()[0] in ['BREG','PREP','PWORD','FETCHES','LC','LOOP','LWORD'])+'\n'
                assert actual_regs==regs and actual_issues==issues and cycles==int(expected.split('cycles=')[1].split()[0]),(name,allocator,mode,'RTL state/timing')
                assert memory==(work/'expected.bin').read_bytes() and control==(work/'expected.control').read_text(),(name,allocator,mode,'RTL memory/control')
                fetch=list(map(int,next(l for l in control.splitlines() if l.startswith('FETCHES ')).split()[1:]));record['fetch_counters']=fetch;record['rtl_cycles']=cycles;record['local_bytes_compared']=len(memory);rtl_cases+=1
                if name=='memory' and mode in ['counted','all']:assert fetch[2]>0,(name,'buffer unused')
            records.append(record)
        if name=='memory':assert results['all']['cycles']<results['baseline']['cycles'],(name,allocator,'control overhead not reduced')
# A malformed optimized schedule must trigger a fresh baseline emission.
wrapper=work/'bad-backend.py';wrapper.write_text('#!/usr/bin/env python3\nimport os,sys\nfrom pathlib import Path\nif sys.argv[sys.argv.index("--control-flow")+1]=="baseline":os.execv('+repr(str(root/'build/strata-llc'))+',sys.argv)\nPath(sys.argv[3]).write_text("{ ld.lsd r8 = [r0] }\\n{ add r8 = r8, r8 }\\n{ halt }\\n")\n');wrapper.chmod(0o700)
env=os.environ.copy();env['STRATA_LLC']=str(wrapper)
out=cmd(tool,'compile-llvm',str(work/'phi_cycles.ll'),'kernel',str(work/'fallback.elf'),'--profile','rtl-scalar-core-test','--control-flow','all',env=env)
assert 'fallback' in out.stderr and 'control-flow fallback' in (work/'fallback.s').read_text()
for flags in [['--control-flow','unknown'],['--control-flow','all','--control-flow','prepared'],['--control-flow']]:
    assert cmd('build/strata-llc',str(work/'phi_cycles.ll'),'kernel',str(work/'bad.s'),'1024',*flags,ok=False).returncode
    assert cmd(tool,'compile-llvm',str(work/'phi_cycles.ll'),'kernel',str(work/'bad.elf'),*flags,ok=False).returncode
# Standalone emission also verifies bytes and reloads original IR on capacity
# failure; this fixture fits baseline but exceeds the optimized code capacity.
n=18
capacity='define i64 @kernel(i64 %n,i64 %seed) {\nentry: br label %header\nheader:\n%i = phi i64 [0,%entry],[%inc,%body]\n'
capacity+=''.join(f'%v{k} = phi i64 [{k+1},%entry],[%u{k},%body]\n' for k in range(n))
capacity+='%test = icmp ult i64 %i,%n\nbr i1 %test,label %body,label %exit\nbody:\n%inc = add nuw i64 %i,1\n'
capacity+=''.join(f'%u{k} = add i64 %v{k},%v{(k+1)%n}\n' for k in range(n))
capacity+='br label %header\nexit:\n'+''.join(f'%w{k} = mul i64 %v{k},{k+1}\n' for k in range(n))+'%s1 = add i64 %w0,%w1\n'+''.join(f'%s{k} = add i64 %s{k-1},%w{k}\n' for k in range(2,n))+f'ret i64 %s{n-1}\n}}\n'
(work/'capacity.ll').write_text(capacity)
out=cmd('build/strata-llc',str(work/'capacity.ll'),'kernel',str(work/'capacity.s'),'1024','--regalloc','global','--control-flow','all')
assert 'fallback' in out.stderr and 'control-flow fallback' in (work/'capacity.s').read_text()
cmd(tool,'asm',str(work/'capacity.s'),str(work/'capacity.elf'),'--profile','rtl-scalar-core-test')
assert cmd(tool,'run',str(work/'capacity.elf'),'--arg','3').stdout.startswith('r8=15144 ')
# Unknown exits and irreducible CFGs retain ordinary lowering, with diagnostics.
unsupported={
 'early':('c','typedef unsigned long U; U kernel(U n,U stop){volatile U *p=(volatile U*)128;U result=0;for(U i=0;i<n;i++){if(p[i]==stop)break;result+=p[i];p[i]=i+1;}return result;}',0),
 'unknown':('c','typedef unsigned long U; U kernel(U n,U seed){volatile U *p=(volatile U*)128;U result=seed;while(*p){result+=*p;p++;}return result;}',7),
 'irreducible':('ll','''define i64 @kernel(i64 %n,i64 %seed) {
entry: %c = icmp eq i64 %seed,0
 br i1 %c,label %A,label %B
A: %a = phi i64 [0,%entry],[%bn,%B]
 %an = add i64 %a,1
 %ac = icmp ult i64 %an,%n
 br i1 %ac,label %B,label %exit
B: %b = phi i64 [0,%entry],[%an,%A]
 %bn = add i64 %b,1
 %bc = icmp ult i64 %bn,%n
 br i1 %bc,label %A,label %exit
exit: ret i64 %seed
}''',7),
}
for name,(extension,source,expected) in unsupported.items():
    path=work/(name+'.'+extension);path.write_text(source);out=work/(name+'.elf')
    cmd(tool,'compile-llvm',str(path),'kernel',str(out),'--control-flow','all','--profile','rtl-scalar-core-test')
    assert 'counted fallback' in out.with_suffix('.s').read_text() and 'br.cloop' not in out.with_suffix('.s').read_text(),name
    for engine in ['run','interpret']:assert cmd(tool,engine,str(out),'--arg','5','--arg','7').stdout.startswith('r8='+str(expected)+' ')
# A fault inside a call made by a counted loop must preserve the frame's LC,
# prepared entries and legal native return. Repair the actual failing load input.
(work/'fault.c').write_text('''#include <stdint.h>
static volatile uint64_t enabled=1;
__attribute__((noinline)) uint64_t leaf(volatile uint64_t *p){return *p;}
__attribute__((noinline)) uint64_t worker(uint64_t n){uint64_t result=3;volatile uint64_t *p=(volatile uint64_t*)(uintptr_t)128;for(uint64_t i=0;i<n;i++){if(enabled){enabled=0;result+=leaf((volatile uint64_t*)(uintptr_t)1);}p[i]=result+i;}return result;}
uint64_t kernel(void){return worker(3);}
''')
cmd('rustc','--edition=2024','tests/support/control_fault_probe.rs','--extern','strata64=target/debug/libstrata64.rlib','-L','dependency=target/debug/deps','-o',str(work/'fault-probe'))
cmd('iverilog','-g2012','-Irtl','-s','tb_scalar_core','-Ptb_scalar_core.TRAP_REGISTER=16','-o',str(work/'core-repair'),'rtl/strata_scalar_core.sv','rtl/strata_scalar_issue.sv','rtl/tb_scalar_core.sv')
for allocator in ['spill-all','block-local','global']:
    for mode in ['counted','all']:
        cmd(tool,'compile-native',str(work/'fault.c'),'kernel',str(work/'fault.elf'),'--control-flow',mode,'--regalloc',allocator,'--profile','rtl-scalar-core-test')
        assert 'br.cloop' in (work/'fault.s').read_text()
        cmd(tool,'image',str(work/'fault.elf'),'build/core.hex','--profile','rtl-scalar-core-test')
        expected=cmd(str(work/'fault-probe'),str(work/'fault.s'),'16').stdout
        rtl=cmd('vvp',str(work/'core-repair'),'+native','+fault','+repair').stdout
        for key in ['REG','BREG','MEM','PREP','PWORD','FETCHES','ISSUE','CYCLES','LC','LOOP','LWORD','TRAP','CAUSE']:
            want=[l for l in expected.splitlines() if l.split()[0]==key];got=[l for l in rtl.splitlines() if l.split()[0]==key];assert want==got,(allocator,mode,key,want,got)
        assert 'REG 8 3' in expected
if '--tail' in sys.argv:
    print('PASS: standalone capacity fallback, unsupported-loop diagnostics and six counted-callee fault repairs');sys.exit(0)
report={'loop_exits':exit_mode,'result':'pass','oracle_comparisons':comparisons,'rtl_cases':rtl_cases,'compiler_fault_cases':6,'records':records,'metrics':'cycles are core cycles at the last listed input; frame bytes sum static function frames; data bytes count explicit local transfers; compile time includes frontend and independent verification; fetch counters include startup/retry','all_mode_tested':True,'fetch_counter_order':['primary','preparation','loop_hits'],'slot_utilization_definition':'issued operations including false guards and nops, excluding L syllables, divided by core cycles times 8 reference slots or 5 implemented scalar slots','fallback_cases':['malformed_schedule_driver','code_capacity_standalone','early_exit','unknown_trip_count','irreducible_CFG']}
(root/('build/control-flow-split-test-report.json' if exit_mode=='split' else 'build/control-flow-test-report.json')).write_text(json.dumps(report,indent=2)+'\n')
print(f'PASS ({exit_mode}): {comparisons} four-mode/three-allocator oracle comparisons and {rtl_cases} fetched RTL programs')
