#!/usr/bin/env python3
"""Coarse RTL synthesis of full-size fetched cores; preserve SRAM macros.
No technology mapping, FPGA fit or frequency is implied by word-level cells.
"""
from pathlib import Path
from collections import Counter
import argparse, json, subprocess
root=Path(__file__).resolve().parents[1]
(root/'build').mkdir(exist_ok=True)
parser = argparse.ArgumentParser(description=__doc__)
variants = parser.add_mutually_exclusive_group()
variants.add_argument('--v1', action='store_true', help='synthesize the fetched V1 scalar profile')
variants.add_argument('--v1-vector', action='store_true', help='synthesize fetched V1 vector and binary32 RTL')
variants.add_argument('--v1-crypto', action='store_true', help='synthesize fetched V1 CRC32C and AES RTL')
variants.add_argument('--v1-x', action='store_true', help='synthesize the full fetched V1 X class')
variants.add_argument('--v1-typed-vectors', action='store_true', help='synthesize two typed-vector F slots')
variants.add_argument('--v1-ieee', action='store_true', help='synthesize all IEEE arithmetic formats')
variants.add_argument('--v1-full-f', action='store_true', help='synthesize every V1 F and X opcode')
variants.add_argument('--v1-base', action='store_true', help='synthesize scalar integer, predicates and ordinary local memory')
variants.add_argument('--v1-rotating', action='store_true', help='synthesize physical register rotation')
variants.add_argument('--v1-store-buffer', action='store_true', help='synthesize local store forwarding and commit')
variants.add_argument('--v1-poison', action='store_true', help='synthesize bounds speculation and poison sidebands')
variants.add_argument('--v1-act', action='store_true', help='synthesize the alias-capture table')
variants.add_argument('--v1-trap-record', action='store_true', help='synthesize explicit traps with host service')
variants.add_argument('--v1-handler', action='store_true', help='synthesize verified supervisor dispatch and shadow banks')
variants.add_argument('--v1-repair', action='store_true', help='synthesize the checked physical repair window')
variants.add_argument('--v1-eret', action='store_true', help='synthesize the epoch-bound quiet return interface')
variants.add_argument('--v1-async', action='store_true', help='synthesize the single-context global memory and wait profile')
variants.add_argument('--v1-dma-get', action='store_true', help='synthesize leased inbound DMA and its local service ports')
variants.add_argument('--v1-dma-put', action='store_true', help='synthesize shared inbound and outbound DMA service')
variants.add_argument('--v1-dma-list', action='store_true', help='synthesize gather and scatter with local address lists')
variants.add_argument('--v1-dma-copy', action='store_true', help='synthesize tagged global copy and its fabric interface')
variants.add_argument('--v1-ifetch', action='store_true', help='synthesize inactive instruction staging')
variants.add_argument('--v1-ifetch-activate', action='store_true', help='synthesize checked stopped activation')
variants.add_argument('--v1-cache', action='store_true', help='synthesize fetched V1 software-cache DMA')
args = parser.parse_args()
repair_profile = args.v1_repair or args.v1_eret
handler_profile = args.v1_handler or repair_profile
trap_profile = args.v1_trap_record or handler_profile
act_profile = args.v1_act or trap_profile
poison = args.v1_poison or act_profile
store_buffer = args.v1_store_buffer or poison
rotating = args.v1_rotating or store_buffer
ifetch = args.v1_ifetch or args.v1_ifetch_activate or args.v1_cache
copy_dma = args.v1_dma_copy or ifetch
list_dma = args.v1_dma_list or copy_dma
outbound_dma = args.v1_dma_put or list_dma
dma = args.v1_dma_get or outbound_dma
base = args.v1_base or rotating or args.v1_async or dma
full_f = args.v1_full_f or base
ieee_formats = args.v1_ieee or full_f
typed_vectors = args.v1_typed_vectors or ieee_formats
complete_x = args.v1_x or typed_vectors
crypto = args.v1_crypto or complete_x
vector = crypto or args.v1_vector
if args.v1_cache:
    profile, artifact, netlist = 'rtl-v1-cache-fetch', 'v1-cache-core', 'strata_v1_cache_core'
elif args.v1_ifetch_activate:
    profile, artifact, netlist = ('rtl-v1-ifetch-activate-fetch', 'v1-ifetch-activate-core',
                                  'strata_v1_ifetch_activate_core')
elif args.v1_ifetch:
    profile, artifact, netlist = 'rtl-v1-ifetch-fetch', 'v1-ifetch-core', 'strata_v1_ifetch_core'
elif args.v1_dma_copy:
    profile, artifact, netlist = 'rtl-v1-dma-copy-fetch', 'v1-dma-copy-core', 'strata_v1_dma_copy_core'
elif args.v1_dma_list:
    profile, artifact, netlist = 'rtl-v1-dma-list-fetch', 'v1-dma-list-core', 'strata_v1_dma_list_core'
elif args.v1_dma_put:
    profile, artifact, netlist = 'rtl-v1-dma-put-fetch', 'v1-dma-put-core', 'strata_v1_dma_put_core'
elif args.v1_dma_get:
    profile, artifact, netlist = 'rtl-v1-dma-get-fetch', 'v1-dma-get-core', 'strata_v1_dma_get_core'
elif args.v1_async:
    profile, artifact, netlist = 'rtl-v1-async-fetch', 'v1-async-core', 'strata_v1_async_core'
elif args.v1_eret:
    profile, artifact, netlist = 'rtl-v1-eret-fetch', 'v1-eret-core', 'strata_v1_eret_core'
elif args.v1_repair:
    profile, artifact, netlist = 'rtl-v1-repair-fetch', 'v1-repair-core', 'strata_v1_repair_core'
elif args.v1_handler:
    profile, artifact, netlist = 'rtl-v1-handler-fetch', 'v1-handler-core', 'strata_v1_handler_core'
elif args.v1_trap_record:
    profile, artifact, netlist = ('rtl-v1-trap-record-fetch', 'v1-trap-record-core',
                                  'strata_v1_trap_record_core')
elif args.v1_act:
    profile, artifact, netlist = 'rtl-v1-act-fetch', 'v1-act-core', 'strata_v1_act_core'
elif args.v1_poison:
    profile, artifact, netlist = 'rtl-v1-poison-fetch', 'v1-poison-core', 'strata_v1_poison_core'
elif args.v1_store_buffer:
    profile, artifact, netlist = ('rtl-v1-store-buffer-fetch', 'v1-store-buffer-core',
                                  'strata_v1_store_buffer_core')
elif args.v1_rotating:
    profile, artifact, netlist = 'rtl-v1-rotating-fetch', 'v1-rotating-core', 'strata_v1_rotating_core'
elif args.v1_base:
    profile, artifact, netlist = 'rtl-v1-base-fetch', 'v1-base-core', 'strata_v1_base_core'
elif args.v1_full_f:
    profile, artifact, netlist = 'rtl-v1-full-f-fetch', 'v1-full-f-core', 'strata_v1_full_f_core'
elif args.v1_ieee:
    profile, artifact, netlist = 'rtl-v1-ieee-fetch', 'v1-ieee-core', 'strata_v1_ieee_core'
elif args.v1_typed_vectors:
    profile, artifact, netlist = ('rtl-v1-typed-vector-fetch', 'v1-typed-vector-core',
                                  'strata_v1_typed_vector_core')
elif args.v1_x:
    profile, artifact, netlist = 'rtl-v1-x-fetch', 'v1-x-core', 'strata_v1_x_core'
elif args.v1_crypto:
    profile, artifact, netlist = 'rtl-v1-crypto-fetch', 'v1-crypto-core', 'strata_v1_crypto_core'
elif args.v1_vector:
    profile, artifact, netlist = 'rtl-v1-vector-fetch', 'v1-vector-core', 'strata_v1_vector_core'
elif args.v1:
    profile, artifact, netlist = 'rtl-v1-scalar-fetch', 'v1-core', 'strata_v1_scalar_core'
else:
    profile, artifact, netlist = 'rtl-scalar-core', 'core', 'strata_scalar_core'
descriptor = json.loads((root / f'profiles/{profile}.json').read_text())
parameters = descriptor.get('encoding_parameter', {})
settings = ' '.join(f'-set {name} {value}' for name, value in parameters.items())
parameter = f'chparam {settings} strata_scalar_core; ' if settings else ''
sources = ('rtl/strata_scalar_core.sv rtl/strata_scalar_issue.sv rtl/strata_binary32.sv '
           'rtl/strata_crc32c.sv rtl/strata_aes_round.sv rtl/strata_sha256.sv '
           'rtl/strata_x_integer.sv rtl/strata_mask_permute.sv rtl/strata_f_issue.sv '
           'rtl/strata_vector_integer.sv rtl/strata_f32_reduce.sv rtl/strata_ieee_pipeline.sv '
           'rtl/strata_ieee_vector.sv rtl/strata_float_convert.sv rtl/strata_bf16_dot.sv '
           'rtl/strata_f32_reciprocal.sv rtl/strata_f32_exp2.sv rtl/strata_store_buffer.sv rtl/strata_act.sv '
           'rtl/strata_async_port.sv rtl/strata_dma_inbound.sv rtl/strata_dma_two_tags.sv '
           'rtl/strata_dma_service_split.sv rtl/strata_dma_geometry.sv '
           'rtl/strata_dma_read_window.sv rtl/strata_dma_write_progress.sv rtl/strata_dma_list_geometry.sv '
           'rtl/strata_dma_list_target.sv rtl/strata_dma_list_cursor.sv rtl/strata_dma_lists.sv '
           'rtl/strata_dma_copy_geometry.sv rtl/strata_ifetch_geometry.sv rtl/strata_ifetch_split.sv '
           'rtl/strata_ifetch_load_guard.sv rtl/strata_ifetch_append_guard.sv')
if args.v1_cache:
    sources += (' rtl/strata_dma_cache_tags.sv rtl/strata_sc_config.sv rtl/strata_sc_directory.sv'
                ' rtl/strata_sc_dirty_order.sv'
                ' rtl/strata_sc_geometry.sv rtl/strata_sc_lookup.sv rtl/strata_sc_lookup_pipe.sv'
                ' rtl/strata_sc_order_state.sv rtl/strata_sc_probe.sv rtl/strata_sc_reservations.sv'
                ' rtl/strata_sc_tag_bank.sv rtl/strata_sc_transaction.sv rtl/strata_sc_ways.sv'
                ' rtl/strata_sc_writeback.sv')
# These configurations expose all compute ports explicitly. Keep the large
# decoder out of the optional mutual-exclusion SAT search.
memory_share = 'memory_share -nosat' if ieee_formats else 'memory_share'
script=f'read_verilog -sv -Irtl {sources}; {parameter}hierarchy -check -top strata_scalar_core; proc; opt; memory_dff; {memory_share}; memory_collect; opt; check -assert; stat; write_json build/{netlist}.json'
with (root/f'build/{artifact}-synthesis.stdout').open('w') as out:
    subprocess.run(['yosys','-Q','-T','-l',f'build/{artifact}-synthesis.log','-p',script],cwd=root,stdout=out,check=True)
net=json.loads((root/f'build/{netlist}.json').read_text())
def instance_of(actual, target):
    return actual == target or (
        actual.startswith('$paramod') and target in actual.split('\\')[1:]
    )

def physical_instances(target, module='strata_scalar_core'):
    return sum(1 if instance_of(cell['type'], target) else
               physical_instances(target, cell['type']) if cell['type'] in net['modules'] else 0
               for cell in net['modules'][module].get('cells', {}).values())

cells=Counter();memories=[]
for module,body in net['modules'].items():
    for name,cell in body.get('cells',{}).items():
        kind=cell['type'];cells[kind]+=1
        assert 'LATCH' not in kind.upper(),(module,name,kind)
        if kind=='$mem_v2':
            p=cell['parameters'];integer=lambda key:int(p[key],2)
            memories.append({'module':module,'name':name,'bits':integer('SIZE')*integer('WIDTH'),'width':integer('WIDTH'),'words':integer('SIZE'),'read_ports':integer('RD_PORTS'),'write_ports':integer('WR_PORTS'),'synchronous_read_ports':p['RD_CLK_ENABLE'].count('1')})
code=[m for m in memories if m['name'].startswith('banks[') and m['name'].endswith('.words')]
local=[m for m in memories if m['name']=='scalar_local.local_words'
       or (m['name'].startswith('vector_extension.banks[') and m['name'].endswith('.words'))]
assert len(code)==16 and sum(m['bits'] for m in code)==131072*8
assert all(m['synchronous_read_ports']==2 for m in code)
assert len(local)==descriptor.get('local_store_banks', 1),local
local_read_ports = descriptor.get('local_read_ports_per_bank', 2)
assert all(m['bits']==524288*8//len(local) and m['synchronous_read_ports']==local_read_ports
           for m in local),local
if vector:
    vectors=[m for m in memories if m['name']=='vector_extension.v']
    assert len(vectors)==1 and vectors[0]['bits']==32*256,vectors
    fp_instances=physical_instances('strata_binary32')
    assert fp_instances==descriptor['binary32_lanes'],cells
targets=[m for m in memories if m['name']=='return_targets']
branches=[m for m in memories if m['name']=='breg']
assert len(targets)==1 and targets[0]['bits']==32768 and targets[0]['synchronous_read_ports']==0,targets
assert len(branches)==1 and branches[0]['bits']==512,branches
loop_memories=[m for m in memories if '.loop_words' in m['name'] or '.loop_tags' in m['name']]
assert len(loop_memories)==32 and sum(m['bits'] for m in loop_memories)==8192,loop_memories
assert descriptor['instruction_banks']==len(code) and descriptor['instruction_read_ports_per_bank']==2
assert descriptor['prepared_target_entries']==8 and descriptor['preparation_target_max_syllables']==12 and descriptor['loop_counter_bits']==64 and descriptor['loop_buffer_syllables']==128 and descriptor['loop_buffer_banks']==16
report={'preparation_tag_bits':256,'preparation_age_bits':24,'preparation_length_bits':32,'preparation_valid_bits':16,'next_bundle_handoff_bits':421,'loop_payload_bits':4096,'loop_tag_bits':4096,'loop_valid_bits':128,'counter_bits':64,'preparation_payload_bits':8*12*32,'preparation_slots':8,'instruction_read_ports_per_bank':2,'native_return_bitmap_bits':32768,'branch_register_bits':512,'tool':subprocess.check_output(['yosys','-V'],text=True).strip(),'profile':profile,'stage':'coarse synthesis with word-level operators and SRAM macros; not comparable to mapped or generic gate counts','cells_by_type':dict(sorted(cells.items())),'memories':memories,'latches':0,'check_problems':0,'fpga_part':None,'clock_frequency_hz':None,'board_tested':False,'mapping_limitations':['register file and branch-register bank require multiport mapping','return bitmap has an asynchronous lookup requiring device-specific mapping',f'local SRAM has {local_read_ports} synchronous compute read ports per bank and an asynchronous debug read port','host/local byte write ports require target-specific mapping or port arbitration; no such arbitration is claimed here','multipliers and register bypass must meet device timing']}
if vector:
    report.update(vector_register_bits=vectors[0]['bits'], binary32_lanes=fp_instances,
                  binary32_arithmetic_latency=descriptor['latencies']['binary32_arithmetic'],
                  local_store_banks=len(local), local_read_ports_per_bank=local_read_ports)
assert cells['strata_crc32c'] == int(crypto), cells
assert cells['strata_aes_round'] == descriptor.get('aes_blocks', 0), cells
if crypto:
    report.update(crc32c_units=cells['strata_crc32c'], aes_blocks=cells['strata_aes_round'],
                  crc32c_input_bytes=descriptor['crc_input_bytes'],
                  crc32c_latency=descriptor['latencies']['crc32c'],
                  aes_round_latency=descriptor['latencies']['aes_round'])
assert cells['strata_sha256'] == int(complete_x), cells
assert cells['strata_x_integer'] == cells['strata_mask_permute'] == int(complete_x), cells
if complete_x:
    report.update(sha_units=cells['strata_sha256'], integer_x_units=cells['strata_x_integer'],
                  bit_permutation_units=cells['strata_mask_permute'],
                  sha_latency=descriptor['latencies']['sha256'],
                  vmatchlen_latency=descriptor['latencies']['vmatchlen'])
if typed_vectors:
    integer_f=physical_instances('strata_vector_integer')
    reductions=physical_instances('strata_f32_reduce')
    assert integer_f==reductions==descriptor['issue_slots']['F']==2
    report.update(f_slots=integer_f, integer_vector_lanes=integer_f,
                  binary32_reduction_lanes=reductions)
if ieee_formats:
    ieee_lanes=physical_instances('strata_ieee_pipeline')
    conversions=physical_instances('strata_float_convert')
    bf16_dot=physical_instances('strata_bf16_dot')
    assert ieee_lanes==descriptor['non_f32_arithmetic_lanes']==72
    assert conversions==descriptor['issue_slots']['F']==2 and bf16_dot==16
    report.update(non_f32_arithmetic_lanes=ieee_lanes, conversion_units=conversions,
                  bf16_dot_lanes=bf16_dot)
if full_f:
    reciprocal=physical_instances('strata_f32_reciprocal')
    exp2=physical_instances('strata_f32_exp2')
    assert reciprocal==exp2==descriptor['approximation_lanes']==16
    report.update(reciprocal_lanes=reciprocal, exp2_lanes=exp2,
                  approximation_latency=descriptor['latencies']['binary32_approximation'])
if base and not dma:
    assert descriptor['gather_ports_per_bank'] == 16
    assert local_read_ports == 2 + descriptor['gather_ports_per_bank']
    assert all(m['read_ports'] == local_read_ports + 1 for m in local), local
    report.update(gather_ports_per_bank=descriptor['gather_ports_per_bank'],
                  gather_latency=descriptor['latencies']['gather'])
if rotating:
    issue = next(module for module in net['modules'].values()
                 if 'rrb' in module['netnames'] and 'issue_count' in module['netnames'])
    expected_widths = {'rrb': 'rotation_bits', 'ec': 'epilogue_bits'}
    for signal, specification in expected_widths.items():
        assert len(issue['netnames'][signal]['bits']) == descriptor[specification]
    assert len(issue['netnames']['issue_count']['bits']) == 64
    report.update({key: descriptor[key] for key in expected_widths.values()})
    report['issue_counter_bits'] = 64
if store_buffer:
    assert physical_instances('strata_store_buffer') == 1
    epoch_storage = {m['name']: m['bits'] for m in memories if instance_of(m['module'], 'strata_store_buffer')}
    assert epoch_storage == {'addresses': 16*16, 'data': 16*64}, epoch_storage
    assert descriptor['store_buffer_entries'] == descriptor['latencies']['store_epoch_commit'] == 16
    assert descriptor['commit_service_words_per_cycle'] == 1
    report.update(store_buffer_entries=descriptor['store_buffer_entries'],
                  store_buffer_bits=sum(epoch_storage.values()),
                  commit_cycles=descriptor['latencies']['store_epoch_commit'],
                  commit_service_words_per_cycle=descriptor['commit_service_words_per_cycle'])
if poison:
    for signal, key in (('scalar_poison', 'scalar_poison_bits'),
                        ('vector_extension.poison', 'vector_poison_bits')):
        assert len(issue['netnames'][signal]['bits']) == descriptor[key]
        report[key] = descriptor[key]
    report['failed_speculative_load_cycles'] = descriptor['latencies']['failed_speculative_load']
if act_profile:
    assert physical_instances('strata_act') == 1
    act = next(body for name, body in net['modules'].items() if instance_of(name, 'strata_act'))
    assert len(act['netnames']['occupied']['bits']) == len(act['netnames']['valid']['bits']) == 32
    assert len(act['netnames']['generation']['bits']) == descriptor['act_generation_bits'] == 128
    assert descriptor['act_entries'] == 32 and descriptor['latencies']['act_checked_load'] == 3
    report.update(act_entries=descriptor['act_entries'], act_generation_bits=descriptor['act_generation_bits'],
                  checked_load_cycles=descriptor['latencies']['act_checked_load'])
if trap_profile:
    assert len(issue['ports']['fault_cause']['bits']) == descriptor['fault_cause_bits'] == 5
    assert len(issue['ports']['fault_address']['bits']) == 64
    report.update(fault_cause_bits=5, fault_address_bits=64, trap_vector=descriptor['trap_vector'])
if handler_profile:
    shadow_layout = {
        'suspended_scalar': 64*64,
        'vector_extension.suspended_vector': 32*256,
        'suspended_branch': 8*64,
    }
    shadow_bits = 0
    for name, payload_bits in shadow_layout.items():
        bits = sum(m['bits'] for m in memories if m['name'] == name)
        if not bits:
            bits = sum(len(wire['bits']) for signal, wire in issue['netnames'].items()
                       if signal.startswith(name + '['))
        permitted = (payload_bits-64, payload_bits) if name == 'suspended_scalar' else (payload_bits,)
        assert bits in permitted, (name, bits, permitted)
        shadow_bits += bits
    assert sum(shadow_layout.values()) == descriptor['shadow_register_payload_bits']
    assert descriptor['latencies']['trap_entry_fetch'] == 1
    assert len(issue['ports']['saved_fault_cause']['bits']) == 5
    report.update(shadow_register_storage_bits=shadow_bits,
                  shadow_register_payload_bits=descriptor['shadow_register_payload_bits'], trap_entry_fetch_cycles=1)
if repair_profile:
    restart = [m for m in memories if m['name'] == 'restart_geometry.bundle_starts']
    assert len(restart) == 1 and restart[0]['bits'] == 8*descriptor['restart_boundary_bitmap_bytes']
    assert restart[0]['synchronous_read_ports'] == 0 and restart[0]['read_ports'] == 1
    assert len(issue['netnames']['repair_selector']['bits']) == 10
    report.update(restart_boundary_bitmap_bits=restart[0]['bits'], repair_selector_bits=10)
if args.v1_eret:
    ports = net['modules']['strata_scalar_core']['ports']
    epoch_bits = len(ports['execution_epoch']['bits'])
    assert epoch_bits == len(ports['resume_grant_epoch']['bits']) == descriptor['resume_epoch_bits']
    assert len(ports['resume_grant_cycle']['bits']) == descriptor['resume_cycle_bits'] == 64
    assert ports['execution_epoch']['bits'] == net['modules']['strata_scalar_core']['netnames']['resume_epoch.current']['bits']
    assert descriptor['latencies']['eret_fetch'] == 1
    report.update(resume_epoch_bits=epoch_bits, resume_boundary_cycle_bits=64, eret_fetch_cycles=1)
if args.v1_async:
    name, read_port = next((name, body) for name, body in net['modules'].items()
                           if instance_of(name, 'strata_async_port'))
    bits = {}
    for array, width in [('state', 2), ('generation', 128), ('order', 128), ('data', 64), ('opcode', 6)]:
        bits[array] = sum(m['bits'] for m in memories if m['module'] == name and m['name'] == array)
        if not bits[array]:
            bits[array] = sum(len(value['bits']) for signal, value in read_port['netnames'].items()
                              if signal.startswith(array + '['))
        assert bits[array] == descriptor['async_tags'] * width, bits
    ports = net['modules']['strata_scalar_core']['ports']
    assert len(ports['global_request_valid']['bits']) == descriptor['global_request_ports'] == 2
    assert len(ports['global_response_valid']['bits']) == descriptor['global_response_ports'] == 1
    assert len(ports['execution_epoch']['bits']) == descriptor['fabric_epoch_bits'] == 128
    countdown = len(read_port['netnames']['remaining']['bits'])
    assert countdown == descriptor['wait_countdown_bits'] == 64
    irreversible = len(ports['global_irreversible']['bits'])
    assert irreversible == descriptor['async_irreversible_bits'] == 16
    assert len(read_port['ports']['irreversible']['bits']) == irreversible
    report.update(async_tags=descriptor['async_tags'], generation_bits=descriptor['async_generation_bits'],
                  global_request_ports=2, global_response_ports=1,
                  async_storage_bits=sum(bits.values())+irreversible, wait_result_ports=1, fabric_epoch_bits=128,
                  wait_countdown_bits=countdown, irreversible_result_bits=irreversible)
if dma:
    staging = [m for m in memories if m['name'] == 'payload' and instance_of(m['module'], 'strata_dma_inbound')]
    undo = [m for m in memories if m['name'].endswith('.before_dma')]
    slots = physical_instances('strata_dma_inbound')
    geometry_units = physical_instances('strata_dma_geometry')
    assert slots == len(descriptor['dma_tags']) == 2
    assert geometry_units == 1
    assert len(staging) == 1 and staging[0]['width'] == 256
    assert staging[0]['bits'] == 8 * descriptor['dma_staging_bytes']
    assert len(undo) == 4 and sum(m['bits'] for m in undo) == 8 * descriptor['dma_debug_shadow_bytes']
    assert descriptor['dma_service_bytes_per_cycle'] == 32
    wait_timer = next(body for name, body in net['modules'].items() if instance_of(name, 'strata_dma_wait'))
    assert physical_instances('strata_dma_wait') == slots * (2 if args.v1_cache else 1)
    countdown = len(wait_timer['netnames']['remaining']['bits'])
    assert countdown == descriptor['dma_wait_countdown_bits'] == 64
    report['mapping_limitations'].append('DMA uses two byte-masked writes and two undo reads per local bank')
    report.update(dma_slots=slots, dma_service_bytes_per_cycle=32,
                  dma_geometry_units=geometry_units,
                  dma_staging_bits=slots * staging[0]['bits'],
                  dma_debug_shadow_bits=sum(m['bits'] for m in undo),
                  local_read_ports_with_dma=[m['read_ports'] for m in local],
                  dma_wait_countdown_bits=countdown)
    if outbound_dma:
        reads = descriptor['dma_source_read_ports_per_bank']
        list_reads = descriptor.get('dma_list_read_ports_per_bank', 0)
        assert local_read_ports == 2 + reads + list_reads and reads == 2
        assert physical_instances('strata_dma_read_window') == 1 + int(list_dma)
        assert physical_instances('strata_dma_write_progress') == slots * (2 if args.v1_cache else 1)
        ports = net['modules']['strata_scalar_core']['ports']
        confirmed = len(ports['dma_confirmed']['bits'])
        assert confirmed == 64*slots
        report['mapping_limitations'].append('Outbound DMA needs two additional synchronous reads per local bank')
        report.update(dma_source_read_ports_per_bank=reads, dma_confirmed_bytes_bits=confirmed)
        if list_dma:
            assert list_reads == 1
            assert physical_instances('strata_dma_list_geometry') == 1
            assert physical_instances('strata_dma_list_target') == 1 + 2*int(copy_dma) + int(ifetch)
            assert physical_instances('strata_dma_list_cursor') == slots
            blocks = len(ports['dma_confirmed_blocks']['bits'])
            assert blocks == 64*slots
            report['mapping_limitations'].append('DMA lists need a separate synchronous descriptor read per local bank')
            report.update(dma_list_read_ports_per_bank=list_reads, dma_confirmed_blocks_bits=blocks)
        if copy_dma:
            assert physical_instances('strata_dma_copy_geometry') == 1
            assert descriptor['dma_copy_max_bytes'] == 16*1024*1024
            assert len(ports['dma_offer_source']['bits']) == 64
            assert len(ports['dma_copy_snapshot']['bits']) == 1
            report.update(dma_copy_geometry_units=1, dma_copy_source_bits=64,
                          dma_copy_snapshot_in_fabric=True)
    if ifetch:
        assert physical_instances('strata_ifetch_geometry') == 1
        assert physical_instances('strata_ifetch_split') == 1
        assert physical_instances('strata_ifetch_load_guard') == 1
        assert len(ports['ifetch_write']['bits']) == len(ports['ifetch_publish']['bits']) == 1
        assert len(ports['ifetch_data']['bits']) == descriptor['ifetch_service_data_bits'] == 256
        assert all(m['write_ports'] == 1 for m in code)
        report.update(ifetch_geometry_units=1, ifetch_split_units=1, ifetch_upload_guard_units=1,
                      ifetch_service_data_bits=256, instruction_write_ports_per_bank=1,
                      dynamic_activation_implemented=args.v1_ifetch_activate)
    if args.v1_ifetch_activate:
        shadow = [m for m in memories if m['name'] == 'verified_append.target_shadow']
        assert len(shadow) == 1 and shadow[0]['bits'] == 32768
        assert shadow[0]['synchronous_read_ports'] == 0 and shadow[0]['write_ports'] == 1
        assert physical_instances('strata_ifetch_append_guard') == 1
        assert len(ports['activate_read_data']['bits']) == 32
        assert len(ports['activate_read_valid']['bits']) == 1
        assert descriptor['return_bitmap_banks'] == 2
        report.update(activation_guard_units=1, return_bitmap_banks=2,
                      return_bitmap_total_bits=targets[0]['bits'] + shadow[0]['bits'],
                      activation_readback_bits=32, readback_borrows_primary_port=True)
    if args.v1_cache:
        assert physical_instances('strata_dma_cache_tags') == 1
        assert physical_instances('strata_sc_lookup') == 1
        assert physical_instances('strata_sc_transaction') == slots
        assert physical_instances('strata_sc_writeback') == slots
        tag_banks = physical_instances('strata_sc_tag_bank')
        tags = [m for m in memories if m['name'] == 'backing'
                and instance_of(m['module'], 'strata_sc_tag_bank')]
        orders = [m for m in memories if m['name'] == 'order_by_set']
        fills = [m for m in memories if m['name'] == 'payload'
                 and instance_of(m['module'], 'strata_sc_transaction')]
        assert tag_banks == descriptor['cache_tag_banks'] == 4
        assert len(tags) == len(orders) == len(fills) == 1
        assert tag_banks * tags[0]['words'] == descriptor['cache_entries'] == 2048
        assert tags[0]['width'] == 64
        assert orders[0]['words'] == 2048 and orders[0]['width'] == 10
        assert fills[0]['words'] == 32 and fills[0]['width'] == 256
        assert fills[0]['synchronous_read_ports'] == fills[0]['write_ports'] == 1
        report.update(cache_tag_banks=tag_banks, cache_entries=descriptor['cache_entries'],
                      cache_tag_payload_bits=tag_banks * tags[0]['bits'],
                      cache_order_bits=orders[0]['bits'],
                      cache_fill_payload_bits=slots * fills[0]['bits'],
                      local_write_ports_with_cache=[m['write_ports'] for m in local])
(root/f'build/{artifact}-synthesis-report.json').write_text(json.dumps(report,indent=2)+'\n')
print(f"PASS: {profile} synthesis; {len(code)} instruction banks, {len(local)} local banks with {local_read_ports} synchronous reads each, zero latches")
