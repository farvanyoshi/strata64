#!/usr/bin/env python3
"""Coarse RTL synthesis of the full-size scalar core; preserve SRAM macros.
No technology mapping, FPGA fit or frequency is implied by word-level cells.
"""
from pathlib import Path
from collections import Counter
import argparse, json, subprocess
root=Path(__file__).resolve().parents[1]
(root/'build').mkdir(exist_ok=True)
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--v1', action='store_true', help='synthesize the fetched V1 scalar profile')
args = parser.parse_args()
artifact = 'v1-core' if args.v1 else 'core'
netlist = 'strata_v1_scalar_core' if args.v1 else 'strata_scalar_core'
parameter = 'chparam -set V1_ENCODING 1 strata_scalar_core; ' if args.v1 else ''
script=f'read_verilog -sv -Irtl rtl/strata_scalar_core.sv rtl/strata_scalar_issue.sv; {parameter}hierarchy -check -top strata_scalar_core; proc; opt; memory_dff; memory_share; memory_collect; opt; check -assert; stat; write_json build/{netlist}.json'
with (root/f'build/{artifact}-synthesis.stdout').open('w') as out:
    subprocess.run(['yosys','-Q','-T','-l',f'build/{artifact}-synthesis.log','-p',script],cwd=root,stdout=out,check=True)
net=json.loads((root/f'build/{netlist}.json').read_text())
cells=Counter();memories=[]
for module,body in net['modules'].items():
    for name,cell in body.get('cells',{}).items():
        kind=cell['type'];cells[kind]+=1
        assert 'LATCH' not in kind.upper(),(module,name,kind)
        if kind=='$mem_v2':
            p=cell['parameters'];integer=lambda key:int(p[key],2)
            memories.append({'module':module,'name':name,'bits':integer('SIZE')*integer('WIDTH'),'width':integer('WIDTH'),'words':integer('SIZE'),'read_ports':integer('RD_PORTS'),'write_ports':integer('WR_PORTS'),'synchronous_read_ports':p['RD_CLK_ENABLE'].count('1')})
code=[m for m in memories if m['name'].startswith('banks[') and m['name'].endswith('.words')]
local=[m for m in memories if m['name']=='local_words']
assert len(code)==16 and sum(m['bits'] for m in code)==131072*8
assert all(m['synchronous_read_ports']==2 for m in code)
assert len(local)==1 and local[0]['bits']==524288*8
assert local[0]['synchronous_read_ports']==2,local
targets=[m for m in memories if m['name']=='return_targets']
branches=[m for m in memories if m['name']=='breg']
assert len(targets)==1 and targets[0]['bits']==32768 and targets[0]['synchronous_read_ports']==0,targets
assert len(branches)==1 and branches[0]['bits']==512,branches
loop_memories=[m for m in memories if '.loop_words' in m['name'] or '.loop_tags' in m['name']]
assert len(loop_memories)==32 and sum(m['bits'] for m in loop_memories)==8192,loop_memories
profile = 'rtl-v1-scalar-fetch' if args.v1 else 'rtl-scalar-core'
descriptor=json.loads((root / f'profiles/{profile}.json').read_text())
assert descriptor['instruction_banks']==len(code) and descriptor['instruction_read_ports_per_bank']==2
assert descriptor['prepared_target_entries']==8 and descriptor['preparation_target_max_syllables']==12 and descriptor['loop_counter_bits']==64 and descriptor['loop_buffer_syllables']==128 and descriptor['loop_buffer_banks']==16
report={'preparation_tag_bits':256,'preparation_age_bits':24,'preparation_length_bits':32,'preparation_valid_bits':16,'next_bundle_handoff_bits':421,'loop_payload_bits':4096,'loop_tag_bits':4096,'loop_valid_bits':128,'counter_bits':64,'preparation_payload_bits':8*12*32,'preparation_slots':8,'instruction_read_ports_per_bank':2,'native_return_bitmap_bits':32768,'branch_register_bits':512,'tool':subprocess.check_output(['yosys','-V'],text=True).strip(),'profile':profile,'stage':'coarse synthesis with word-level operators and SRAM macros; not comparable to mapped or generic gate counts','cells_by_type':dict(sorted(cells.items())),'memories':memories,'latches':0,'check_problems':0,'fpga_part':None,'clock_frequency_hz':None,'board_tested':False,'mapping_limitations':['register file and branch-register bank require multiport mapping','return bitmap has an asynchronous lookup requiring device-specific mapping','local SRAM has two synchronous compute read ports and an asynchronous debug read port','host/local byte write ports require target-specific mapping or port arbitration; no such arbitration is claimed here','multipliers and register bypass must meet device timing']}
(root/f'build/{artifact}-synthesis-report.json').write_text(json.dumps(report,indent=2)+'\n')
print(f"PASS: scalar-core synthesis; {len(code)} synchronous instruction banks, {local[0]['synchronous_read_ports']} synchronous local read ports, zero latches")
