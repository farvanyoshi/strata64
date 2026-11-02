"""Keep historical v0.10 measurements independent of the new compiler default."""
from pathlib import Path

def command(args):
    args=list(args)
    typed=['compile-llvm','compile-calls','compile-native','compile-units']
    driver=bool(args) and Path(args[0]).name=='strata' and len(args)>1 and args[1] in typed
    backend=bool(args) and Path(args[0]).name=='strata-llc' and len(args)>=5 and args[1]!='--link'
    if (driver or backend) and '--control-flow' not in args:args+=['--control-flow','baseline']
    return args
