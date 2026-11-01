#!/usr/bin/env python3
"""Generic synthesis only: not FPGA mapping, timing closure or board validation."""
from pathlib import Path
from collections import Counter
import json, subprocess
root=Path(__file__).resolve().parents[1];(root/'build').mkdir(exist_ok=True)
script='read_verilog -sv -Irtl rtl/strata_i1.sv; hierarchy -check -top strata_i1; synth -noabc -top strata_i1; check -assert; stat; write_json build/strata_i1.json'
with (root/'build/synthesis.stdout').open('w') as out:
    subprocess.run(['yosys','-Q','-T','-l','build/synthesis.log','-p',script],cwd=root,stdout=out,check=True)
net=json.loads((root/'build/strata_i1.json').read_text())
cells=Counter(x['type'] for x in net['modules']['strata_i1']['cells'].values())
assert not any('LATCH' in name.upper() for name in cells),cells
report={'tool':subprocess.check_output(['yosys','-V'],text=True).strip(),'profile':'rtl-i1','stage':'generic synthesis, no ABC or FPGA mapping','total_generic_cells':sum(cells.values()),'cells':dict(sorted(cells.items())),'latches':0,'check_problems':0,'fpga_part':None,'clock_frequency_hz':None,'board_tested':False}
(root/'build/synthesis-report.json').write_text(json.dumps(report,indent=2)+'\n')
print(json.dumps(report,indent=2))
