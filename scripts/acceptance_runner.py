#!/usr/bin/env python3
"""Source/tool/artifact-bound checked prefixes. A prefix is never final approval."""
from pathlib import Path
import hashlib,json,os,shutil,subprocess,sys,time
FORMAT=1
def digest(path):
    h=hashlib.sha256()
    with path.open('rb') as f:
        for block in iter(lambda:f.read(1048576),b''):h.update(block)
    return h.hexdigest()
def atomic_json(path,value):
    tmp=path.with_suffix('.tmp')
    tmp.write_text(json.dumps(value,sort_keys=True,indent=2)+'\n');tmp.replace(path)
def source_files(root):
    # Tracked files plus newly introduced source; generated evidence is output.
    names=subprocess.check_output(['git','ls-files','-z','--cached','--others','--exclude-standard'],cwd=root).decode().split('\0')
    return {name:digest(root/name) for name in sorted(set(names)) if name and (root/name).is_file() and Path(name).parts[0] not in ('build','target','reports','.git')}
def build_configuration():
    # Hash additional build options without copying potential credential values.
    return {k:hashlib.sha256(v.encode()).hexdigest() for k,v in sorted(os.environ.items()) if k.startswith(('CARGO_','RUST','LLVM_','CLANG_','STRATA_V1_NATIVE_')) or k in ('CPATH','C_INCLUDE_PATH','CPLUS_INCLUDE_PATH','LIBRARY_PATH','LD_LIBRARY_PATH','CC','CXX','CFLAGS','CXXFLAGS','LDFLAGS','PYTHONHASHSEED')}
def tool_description(executable,args):
    p=subprocess.run([executable,*args],capture_output=True,timeout=20)
    if p.returncode:
        raise RuntimeError(f'tool identity probe failed: {executable} {args!r} (status {p.returncode})')
    return (p.stdout+p.stderr).decode(errors='replace')[:8192]
def tools_identity():
    result={}
    for name,args in [('python3',['--version']),('cargo',['--version']),('rustc',['-vV']),('verilator',['--version']),('yosys',['-V']),('clang',['--version']),('clang++',['--version']),('gcc',['--version']),('g++',['--version']),('rustup',['--help']),('llvm-config',['--version']),('llvm-tblgen-22',['--version']),('llvm-tblgen',['--version']),('iverilog',['-V']),('vvp',['-V']),('c++',['--version']),('make',['--version'])]:
        executable=shutil.which(name)
        if executable is None:result[name]=None;continue
        if name in ('cargo','rustc') and Path(executable).resolve().name=='rustup':
            chosen=subprocess.run([str(Path(executable).resolve()),'which',name],capture_output=True,text=True,timeout=20)
            if chosen.returncode==0:executable=chosen.stdout.strip()
        # rustup --help includes its version without its sandbox-incompatible
        # active-rustc subprocess probe. Bind actual cargo/rustc separately.
        description=tool_description(executable,args)
        result[name]={'path':str(Path(executable).resolve()),'binary_sha256':digest(Path(executable).resolve()),'status':0,'version':description}
    result['configuration']={key:os.environ.get(key) for key in ('PATH','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS','RUSTUP_TOOLCHAIN','LLVM_CONFIG','CXX','CC','CFLAGS','CXXFLAGS','LDFLAGS','PYTHONPATH','CARGO_TARGET_DIR','LLVM_INCLUDE_DIR','LLVM_LIB_DIR','LD_LIBRARY_PATH')}
    # Build scripts use installed/private LLVM headers and libLLVM directly.
    root=Path(__file__).resolve().parents[1]
    includes=[Path(os.environ.get('LLVM_INCLUDE_DIR','/nonexistent')),Path('/usr/include'),Path('/usr/lib64/llvm22/include'),root/'build/deps/sysroot/usr/include']
    include=next((p for p in includes if (p/'llvm/Target/TargetMachine.h').exists()),None)
    dependencies=[]
    if include:
        dependencies.extend(p for directory in (include/'llvm',include/'llvm-c') if directory.exists() for p in directory.rglob('*') if p.is_file())
    dependencies.extend(p for p in Path(os.environ.get('LLVM_LIB_DIR','/usr/lib64/llvm22/lib64')).glob('libLLVM-22.so*') if p.is_file())
    result['build_configuration_fingerprints']=build_configuration()
    # System and compiler configuration/header changes can alter include order
    # even when executable version strings have not changed.
    dependencies.extend(p for directory in (Path('/usr/include'),Path('/usr/lib/clang')) if directory.exists() for p in directory.rglob('*') if p.is_file())
    dependencies.extend(p for p in Path('/etc/clang').glob('*.cfg') if p.is_file())
    result['llvm_build_dependencies']={str(p.resolve()):digest(p) for p in sorted(set(dependencies))}
    return result
def artifacts(root):
    paths=list((root/'build').glob('*-report.json'))
    paths += [root/'build/strata-llc',root/'target/debug/strata']
    paths += list((root/'build/v1-joint-cli').glob('*.elf'))
    paths += list((root/'build/v1-compiled-workloads').glob('*.elf'))
    paths += [root/'build/v1-joint-cli/deployment.json',root/'build/v1-joint-cli/cli-report.json',
              root/'build/v1-opcode-inventory.json']
    return {str(p.relative_to(root)):digest(p) for p in sorted(paths) if p.is_file() and p.name not in ('acceptance-report.json', 'v1-reference-conformance-report.json')}
class Runner:
    def __init__(self,root,commands,resume=False,tool_identity=None,output=None,additional_tools=None):
        self.root=Path(root).resolve();self.commands=commands
        self.directory=self.root/'build/acceptance-checkpoints';self.directory.mkdir(parents=True,exist_ok=True)
        self.checkpoint=self.directory/'prefix.json'
        self.output=output if output is not None else sys.stdout.buffer
        # A failed preflight must clear the old final status as well.
        (self.root/'build/acceptance-report.json').unlink(missing_ok=True)
        self.additional_tools=additional_tools
        self.binding={'format':FORMAT,'inputs':source_files(self.root),'tools':self._tool_snapshot() if tool_identity is None else tool_identity,'commands':commands}
        self.test_tools=tool_identity is not None
        self.records=[];self.reused=0
        if resume and self.checkpoint.exists():
            try:
                assert self.checkpoint.stat().st_size <= 8*1024*1024
                saved=json.loads(self.checkpoint.read_text())
                assert saved['binding']==self.binding
                assert saved['complete'] is False # Even all cached stages are only a prefix.
                assert len(saved['records'])<=len(commands)
                for i,r in enumerate(saved['records']):
                    assert r['command']==commands[i] and r['passed'] is True
                    assert r['log']==f'{i:02}.log'
                    assert digest(self.directory/r['log'])==r['log_sha256']
                for name,value in saved['artifacts'].items():
                    p=self.root/name
                    assert not Path(name).is_absolute() and '..' not in Path(name).parts
                    assert p.is_file() and digest(p)==value
                self.records=saved['records'];self.reused=len(self.records)
            except (KeyError,ValueError,AssertionError,OSError,TypeError):
                self.output.write(b'Acceptance checkpoint stale or malformed; rerunning the complete suite.\n')
    def _tool_snapshot(self):
        snapshot=tools_identity()
        if self.additional_tools is not None:
            snapshot.update(self.additional_tools())
        return snapshot
    def run(self):
        for r in self.records:
            self.output.write((self.directory/r['log']).read_bytes());self.output.flush()
        for i,command in enumerate(self.commands[len(self.records):],start=len(self.records)):
            assert source_files(self.root)==self.binding['inputs'],'source changed during acceptance'
            log=self.directory/f'{i:02}.log'
            start=time.monotonic()
            with log.open('wb') as f:
                banner=f'Acceptance stage {i+1}/{len(self.commands)}: {command!r}\n'.encode()
                f.write(banner);f.flush();self.output.write(banner);self.output.flush()
                child=subprocess.Popen(command,cwd=self.root,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
                try:
                    for line in iter(child.stdout.readline,b''):
                        f.write(line);f.flush();self.output.write(line);self.output.flush()
                    status=child.wait()
                except BaseException:
                    child.terminate();child.wait();raise
                finally:
                    child.stdout.close()
                if status:raise subprocess.CalledProcessError(status,command)
            assert source_files(self.root)==self.binding['inputs'],'source changed during acceptance'
            self.records.append({'command':command,'passed':True,'seconds':round(time.monotonic()-start,3),'log':log.name,'log_sha256':digest(log)})
            atomic_json(self.checkpoint,{'binding':self.binding,'complete':False,'records':self.records,'artifacts':artifacts(self.root)})
        assert source_files(self.root)==self.binding['inputs'],'source changed during acceptance'
        if not self.test_tools:
            assert self._tool_snapshot()==self.binding['tools'],'tool identity changed during acceptance'
        return [{k:r[k] for k in ('command','passed','seconds')} for r in self.records]
