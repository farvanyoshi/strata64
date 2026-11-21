#[path = "support/v1_differential.rs"]
mod differential;

use std::fmt::Write;

use strata64::v1::{
    assembly::assemble,
    deployment::{ContextId, Deployment, ProofInputs},
    diagnostic::{Cause, TagIdentity, TagKind},
    execution::{
        AddressSpace, EventKind, ExecutionStop, ExternalEvent, MemoryBytes, RequestKey,
        RequestOutcome, TraceKind, TraceRecord,
    },
    image::InspectedImage,
    image_writer::{ImageSegment, ImageSpec, SegmentContents},
    profile::MachineProfile,
    verify::{VerificationOptions, VerifiedDeployment, inputs::AnalysisInputs, verify_v1},
};

fn encoded(code: &str) -> VerifiedDeployment {
    let profile = MachineProfile::reference();
    let deployment = Deployment::parse(
        br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":65536,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":65536,"core":0,"kind":"arena","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#,
        &profile,
    )
    .unwrap();
    let bytes = ImageSpec {
        entry: 0,
        core: None,
        segments: &[ImageSegment {
            id: 0,
            base: 0,
            supervisor: false,
            contents: SegmentContents::Code(assemble(code, profile.bundle_limits()).unwrap()),
        }],
        handlers: &[],
        overlays: &[],
        deployment: &deployment,
        proofs: &ProofInputs::parse(b"[]", &profile).unwrap(),
    }
    .emit(&profile)
    .unwrap();
    let image = InspectedImage::parse(&bytes, &profile).unwrap();
    let inputs = AnalysisInputs::new(&image, &profile).unwrap();
    verify_v1(&inputs, &VerificationOptions::default()).unwrap()
}

fn seed(space: AddressSpace, base: u64, bytes: Vec<u8>) -> MemoryBytes {
    MemoryBytes { space, base, bytes }
}

fn local(run: &differential::Outcome) -> &[u8] {
    &run.snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap()
        .bytes
}

fn publications(trace: &[TraceRecord], space: AddressSpace) -> Vec<(u128, u64, usize)> {
    trace
        .iter()
        .filter_map(|r| match &r.event {
            TraceKind::Publication(m) if m.space == space => Some((r.cycle, m.base, m.bytes.len())),
            _ => None,
        })
        .collect()
}

fn request(dma: bool, tag: u8, sequence: u128, generation: u128) -> RequestKey {
    RequestKey {
        context: ContextId { core: 0, thread: 0 },
        tag: TagIdentity {
            bank: if dma { TagKind::Dma } else { TagKind::Async },
            index: tag,
            generation,
        },
        sequence,
    }
}

fn success(cycle: u128, request: RequestKey) -> ExternalEvent {
    ExternalEvent {
        cycle,
        kind: EventKind::Response {
            request,
            outcome: RequestOutcome::Success(vec![]),
        },
    }
}

fn constant(rd: u8, value: u64) -> String {
    format!(
        "movi {rd},0,{} [{},{}]",
        value & 63,
        (value >> 6) & 0xfff_ffff,
        (value >> 34) & 0xfff_ffff
    )
}

const DOT_KERNEL: &str = r#"
dot:
{shri 5,4,3 [0]; vbcast 22,0,0 [1]; vbcast 23,0,0 [1]}
{addi 5,5,63; vbcast 24,0,0 [1]; vbcast 25,0,0 [1]}
{loop.set 0,5,4}
top:
{(p8) vld 16,2,1; (p8) vld 20,3,1; (p11) vfma 24,19,23 [1077249]; br.ctop @top}
{nop.n 0,0,3}
{vadd 24,24,25 [1]; vadd 26,26,27 [1]}
{nop.n 0,0,3}
{vadd 24,24,26 [1]}
{nop.n 0,0,3}
{vred.add 8,24,0 [1]}
{nop.n 0,0,3}
{mov.rs 4,0,0}
{br.ret 0,0,0}
"#;

#[test]
fn encoded_pdf_dot_runs_rotating_kernel_with_zero_and_scalar_tails() {
    for n in [0, 5, 8, 31, 4096] {
        let trips = n / 8;
        let tail = n % 8;
        let mut source = format!("{{{}; {}}}\n", constant(3, 32768), constant(4, n as u64));
        source.push_str(
            "{movi 6,0,8; bprep 1,@tail}\n{cmp.ltu 2,4,6}\n{(p2) br @tail}\n{br.call @dot}\n",
        );
        source.push_str("tail:\n");
        for _ in 0..tail {
            source.push_str("{ld.lsw.u 10,2,1; ld.lsw.u 11,3,1}\n{nop.n 0,0,2}\n{fma 8,10,11 [1]}\n{nop.n 0,0,3}\n");
        }
        source.push_str("{halt 0,0,0}\n");
        source.push_str(DOT_KERNEL);
        let x: Vec<_> = (0..n).map(|k| (k % 11) as i32 - 5).collect();
        let y: Vec<_> = (0..n).map(|k| (k % 7) as i32 - 3).collect();
        let exact: i32 = x.iter().zip(&y).map(|(a, b)| a * b).sum();
        let seed_vector = |ptr, values: &[i32]| {
            seed(
                AddressSpace::Local(0),
                ptr,
                values
                    .iter()
                    .flat_map(|&n| (n as f32).to_le_bytes())
                    .collect(),
            )
        };
        let memory = if n == 0 {
            vec![]
        } else {
            vec![seed_vector(0, &x), seed_vector(32768, &y)]
        };
        let run = differential::run(encoded(&source), memory, vec![], 600, |_, _, _| {});
        assert_eq!(run.stop, ExecutionStop::Halted);
        let bank = &run.snapshot.contexts[0].bank.registers;
        assert_eq!(
            bank.scalar[8],
            u64::from((exact as f32).to_bits()),
            "length {n}"
        );
        assert_eq!(
            (bank.scalar[2], bank.scalar[3], bank.rrb),
            (4 * n as u64, 32768 + 4 * n as u64, 0)
        );
        if trips > 0 {
            let first = 8;
            // N + 22 from PDF section 14 plus one quiet RRB restoration.
            let deadline = first + trips as u128 + 23;
            let pcs: Vec<_> = run
                .trace
                .iter()
                .filter_map(|r| match r.event {
                    TraceKind::Issue { pc } => Some((r.cycle, pc)),
                    _ => None,
                })
                .collect();
            assert_eq!(pcs[5].0, first);
            assert_eq!(pcs[pcs.len() - 1 - 4 * tail].0, deadline);
            let top = pcs[8].1;
            assert!(
                pcs.iter()
                    .filter(|r| r.1 == top)
                    .map(|r| r.0)
                    .eq(first + 3..first + 3 + trips as u128 + 3)
            );
        }
    }
}

fn matrix_program(rows: usize, cols: usize, depth: usize) -> String {
    let mut code = String::new();
    let tiles = cols.div_ceil(8);
    for row in (0..rows).step_by(2) {
        let height = (rows - row).min(2);
        for tile in 0..tiles {
            code.push_str("{vbcast 1,0,0 [3]; vbcast 2,0,0 [3]}\n");
            for inner in 0..depth {
                let packed_b = 2048 + 32 * (inner * tiles + tile);
                writeln!(
                    code,
                    "{{ld.lsw 10,0,0 [0,{}]; vld 3,0,0 [0,{packed_b}]}}",
                    4 * (row * depth + inner)
                )
                .unwrap();
                if height == 2 {
                    writeln!(
                        code,
                        "{{ld.lsw 11,0,0 [0,{}]}}",
                        4 * ((row + 1) * depth + inner)
                    )
                    .unwrap();
                }
                code.push_str("{nop.n 0,0,2}\n{vbcast 4,10,0 [3]; vbcast 5,11,0 [3]}\n");
                if height == 2 {
                    code.push_str("{vfma 1,4,3 [3]; vfma 2,5,3 [3]}\n");
                } else {
                    code.push_str("{vfma 1,4,3 [3]}\n");
                }
                code.push_str("{nop.n 0,0,2}\n");
            }
            let width = (cols - 8 * tile).min(8);
            for r in 0..height {
                let output = 4096 + 32 * ((row + r) * tiles + tile);
                if width == 8 {
                    writeln!(code, "{{vst {},0,0 [0,{output}]}}", 1 + r).unwrap();
                } else {
                    for lane in 0..width {
                        writeln!(
                            code,
                            "{{vext 12,{},0 [{}]}}\n{{st.lsw 12,0,0 [0,{}]}}",
                            1 + r,
                            3 + 16 * lane,
                            output + 4 * lane
                        )
                        .unwrap();
                    }
                }
            }
        }
    }
    code.push_str("{halt 0,0,0}");
    code
}

#[test]
fn tiled_matrix_product_preserves_row_and_column_fringe_canaries() {
    use AddressSpace::Local;
    for (rows, cols, depth) in [(0usize, 9usize, 5usize), (2, 8, 0), (3, 9, 5), (2, 8, 3)] {
        let tiles = cols.div_ceil(8);
        let a = |row: usize, inner: usize| (row * 3 + inner) as i32 - 4;
        let b = |inner: usize, col: usize| ((inner + col * 3) % 11) as i32 - 5;
        let a_bytes: Vec<_> = (0..rows)
            .flat_map(|row| (0..depth).flat_map(move |k| a(row, k).to_le_bytes()))
            .collect();
        let b_bytes: Vec<_> = (0..depth)
            .flat_map(|k| (0..8 * tiles).flat_map(move |col| b(k, col).to_le_bytes()))
            .collect();
        let mut memory = vec![seed(Local(0), 4096, vec![0xa5; 32 * (1 + rows * tiles)])];
        if !a_bytes.is_empty() {
            memory.push(seed(Local(0), 0, a_bytes));
        }
        if !b_bytes.is_empty() {
            memory.push(seed(Local(0), 2048, b_bytes));
        }
        let run = differential::run(
            encoded(&matrix_program(rows, cols, depth)),
            memory,
            vec![],
            240,
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let mut expected = vec![0xa5; 32 * (1 + rows * tiles)];
        for row in 0..rows {
            for col in 0..cols {
                let value: i32 = (0..depth).map(|k| a(row, k) * b(k, col)).sum();
                let i = 4 * (8 * tiles * row + col);
                expected[i..i + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        assert_eq!(&local(&run)[4096..4096 + expected.len()], expected);
        let mut writes = vec![];
        for row in (0..rows).step_by(2) {
            for tile in 0..tiles {
                for r in row..(row + 2).min(rows) {
                    let base = (4096 + 32 * (r * tiles + tile)) as u64;
                    let width = (cols - 8 * tile).min(8);
                    if width == 8 {
                        writes.push((base, 32));
                    } else {
                        writes.extend((0..width).map(|n| (base + 4 * n as u64, 4)));
                    }
                }
            }
        }
        assert_eq!(
            publications(&run.trace, Local(0))
                .iter()
                .map(|&(_, base, len)| (base, len))
                .collect::<Vec<_>>(),
            writes
        );
    }
}

#[test]
fn pointer_chase_uses_only_consumed_links_and_stops_at_null_or_budget() {
    use AddressSpace::{Dram, Local};
    let graph = [0u64, 32, 0, 40, 16, 24, 0, 0];
    for (initial, limit, delay) in [(0u64, 6, 2), (8, 6, 2), (24, 6, 8)] {
        let mut program = format!("{{{}; {}}}\n", constant(10, initial), constant(30, 56));
        for _ in 0..limit {
            program.push_str("{cmp.eq 2,10,0; xor 12,12,10}\n{(p2) br @done}\n{ldg.async 0,10,0}\n{ldg.wait 10,0,0}\n{and 10,10,30}\n");
        }
        program.push_str("done:\n{st.lsd 12,0,0}\n{halt 0,0,0}");
        let (mut ptr, mut xor, mut issue) = (initial, 0, 4);
        let mut expected_events = vec![];
        let mut waits = vec![];
        for index in 1..=limit {
            if ptr == 0 {
                break;
            }
            xor ^= ptr;
            ptr = graph[ptr as usize / 8];
            expected_events.push(success(issue + delay, request(false, 0, index, index)));
            waits.push(issue + delay);
            issue += delay + 3;
        }
        let run = differential::run(
            encoded(&program),
            vec![seed(
                Dram,
                0,
                graph.iter().flat_map(|n| n.to_le_bytes()).collect(),
            )],
            expected_events,
            80,
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        assert_eq!(run.snapshot.contexts[0].bank.registers.scalar[10], ptr);
        assert_eq!(&local(&run)[..8], &xor.to_le_bytes());
        assert_eq!(
            run.trace
                .iter()
                .filter_map(
                    |r| matches!(r.event, TraceKind::WaitPublication { .. }).then_some(r.cycle)
                )
                .collect::<Vec<_>>(),
            waits
        );
        assert_eq!(publications(&run.trace, Local(0)).len(), 1);
    }
}

#[test]
fn overlapping_dma_copy_and_readback_follow_explicit_completion_order() {
    use AddressSpace::{Dram, Local};
    let seed_bytes: Vec<_> = (0..160).map(|i| (i * 13) as u8).collect();
    for (from, to, count, delay) in [(0, 8, 65, 1), (16, 0, 65, 5), (0, 96, 33, 7), (0, 8, 0, 2)] {
        let read = count.min(33);
        let program = format!(
            "{{{}; {}}}\n{{{}; {}}}\n{{dma.copy 1,2,3 [0]}}\n{{dma.get 0,1,4 [1]}}\n{{dma.wait 0,0,0}}\n{{dma.wait 1,0,0}}\n{{halt 0,0,0}}",
            constant(1, to as u64),
            constant(2, from as u64),
            constant(3, count as u64),
            constant(4, read as u64),
        );
        let mut events = vec![];
        let mut next = 4 + delay;
        let copy = request(true, 0, 1, 1);
        let mut written = 0;
        while written + 32 < count {
            written += 32;
            events.push(ExternalEvent {
                cycle: next,
                kind: EventKind::Progress {
                    request: copy,
                    confirmed: written as u64,
                },
            });
            next += delay;
        }
        if count != 0 {
            events.push(success(next, copy));
            events.push(success(next + delay, request(true, 1, 2, 1)));
        }
        let mut expected = seed_bytes.clone();
        expected.copy_within(from..from + count, to);
        let run = differential::run(
            encoded(&program),
            vec![
                seed(Dram, 0, seed_bytes.clone()),
                seed(Local(0), 0, vec![0xa5; 64]),
            ],
            events,
            50,
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let dram = &run
            .snapshot
            .memory
            .iter()
            .find(|m| m.space == Dram && m.base == 0)
            .unwrap()
            .bytes;
        assert_eq!(&dram[..seed_bytes.len()], expected);
        assert_eq!(&local(&run)[..read], &expected[to..to + read]);
        assert_eq!(&local(&run)[read..64], &vec![0xa5; 64 - read]);
        let writes = publications(&run.trace, Dram);
        assert_eq!(writes.iter().map(|&(_, _, n)| n).sum::<usize>(), count);
        assert!(writes.windows(2).all(
            |pair| pair[1].1 == pair[0].1 + pair[0].2 as u64 && pair[1].0 - pair[0].0 == delay
        ));
        if count != 0 {
            assert_eq!(
                publications(&run.trace, Local(0)),
                [(next + delay + 1, 0, read)]
            );
        }
    }
}

fn varint_program(bytes: usize) -> String {
    let mut source = format!(
        "{{{}; {}}}\n{{{}}}\n",
        constant(5, bytes as u64),
        constant(6, 63),
        constant(9, 7)
    );
    source.push_str("{movi 18,0,0 [2]; movi 2,0,5}\n{lc.set 0,2,0}\nrecord:\n");
    source.push_str(
            "{cmp.geu 2,4,5}\n{(p2) br @done}\n\
             {and 1,4,6; and 3,4,9}\n{shri 1,1,3 [0]; shli 3,3,3 [0]}\n{shli 1,1,3 [0]}\n\
             {ld.lsd 16,1,0; ld.lsd 17,1,0 [0,8]; cmp.eq 2,3,0}\n{ld.lsd 13,1,0 [0,16]; sub 12,0,3}\n\
             {nop.n 0,0,1}\n{(p3) shr 16,16,3; (p3) shl 14,17,12}\n\
             {(p3) shr 17,17,3; (p3) shl 13,13,12}\n{(p3) or 16,16,14; (p3) or 17,17,13}\n\
             {varint.len 11,16,17; varint.d 10,16,17}\n{nop.n 0,0,1}\n{add 4,4,11}\n\
             {cmp.gtu 2,4,5}\n{(p2) br @truncated}\n",
        );
    source.push_str(
        "{st.lsd 10,18,0; st.lsd 11,18,0 [0,8]; addi 18,18,16}\n\
         {br.cloop @record}\ndone:\n{halt 0,0,0}\ntruncated:\n{trap 0,0,0}",
    );
    source
}

#[test]
fn leb128_stream_decodes_mixed_width_records_and_preserves_prefix_on_fault() {
    use AddressSpace::Local;
    let good = [
        &[0x00][..],
        &[0xe5, 0x8e, 0x26],
        &[0xac, 0x02],
        &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01],
        &[0x80, 0x00],
    ]
    .concat();
    let expected = [(0u64, 1u64), (624485, 3), (300, 2), (u64::MAX, 10), (0, 2)];
    for (input, records, fault) in [
        (vec![], &expected[..0], None),
        (good, &expected[..], None),
        (
            [&[1][..], &[0xff; 10]].concat(),
            &[(1, 1)][..],
            Some(Cause::Varint),
        ),
        (vec![0x80], &expected[..0], Some(Cause::Trap)),
    ] {
        let mut memory = vec![0; 224];
        memory[..input.len()].copy_from_slice(&input);
        memory[128..].fill(0xa5);
        let run = differential::run(
            encoded(&varint_program(input.len())),
            vec![seed(Local(0), 0, memory)],
            vec![],
            400,
            |_, _, _| {},
        );
        match (run.stop.clone(), fault) {
            (ExecutionStop::Halted, None) => {}
            (ExecutionStop::Architectural(f), Some(cause)) => assert_eq!(f.cause, cause),
            other => panic!("{other:?}"),
        }
        let stored: Vec<_> = records
            .iter()
            .flat_map(|(v, n)| [v.to_le_bytes(), n.to_le_bytes()].concat())
            .collect();
        let final_ls = local(&run);
        assert_eq!(&final_ls[..input.len()], &input);
        assert_eq!(&final_ls[128..128 + stored.len()], stored);
        assert!(final_ls[128 + stored.len()..224].iter().all(|&b| b == 0xa5));
        assert_eq!(publications(&run.trace, Local(0)).len(), 2 * records.len());
    }
}

/// Normal polynomial representation of CRC32C. The ISA exposes the reflected
/// representation. Reverse bits at the input and output of this oracle.
fn crc32c_expected(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc ^= u32::from(byte.reverse_bits()) << 24;
        for _ in 0..8 {
            crc = (crc << 1) ^ (0x1edc_6f41 & 0u32.wrapping_sub(crc >> 31));
        }
    }
    !crc.reverse_bits()
}

#[test]
fn crc32c_stream_matches_polynomial_with_byte_tail() {
    use AddressSpace::Local;
    assert_eq!(crc32c_expected(b"123456789"), 0xe306_9283);
    let pattern: Vec<_> = (0..31).map(|i| (i * 73 + 11) as u8).collect();
    for input in [&[][..], b"123456789", &pattern[..16], &pattern[..]] {
        let mut code = format!(
            "{{{}; {}}}\n",
            constant(8, u64::MAX),
            constant(6, 0x82f6_3b78)
        );
        for i in 0..input.len() / 8 {
            writeln!(
                code,
                "{{ld.lsd 11,0,0 [0,{}]}}\n{{nop.n 0,0,2}}\n{{crc32c 8,8,11}}\n{{nop.n 0,0,1}}",
                8 * i
            )
            .unwrap();
        }
        // The CRC instruction consumes exactly eight bytes. Process each
        // leftover byte directly to exclude the padding from the checksum.
        for i in input.len() / 8 * 8..input.len() {
            writeln!(
                code,
                "{{ld.lsb.u 11,0,0 [0,{i}]}}\n{{nop.n 0,0,2}}\n{{xor 8,8,11}}"
            )
            .unwrap();
            code.push_str("{and 8,8,31}\n");
            for _ in 0..8 {
                code.push_str(
                    "{and 12,8,9; shri 8,8,1 [0]}\n{sub 12,0,12}\n{and 12,12,6}\n{xor 8,8,12}\n",
                );
            }
        }
        code.push_str("{xor 8,8,31}\n{st.lsw 8,0,0 [0,64]}\n{halt 0,0,0}");
        // r31 holds the explicit final complement mask.
        let code = format!(
            "{{{}; {}}}\n{code}",
            constant(31, u64::from(u32::MAX)),
            constant(9, 1)
        );
        let mut bytes = vec![0xa5; 72];
        bytes[..input.len()].copy_from_slice(input);
        let run = differential::run(
            encoded(&code),
            vec![seed(Local(0), 0, bytes)],
            vec![],
            310,
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        assert_eq!(
            &local(&run)[64..72],
            &[crc32c_expected(input).to_le_bytes(), [0xa5; 4]].concat()
        );
        assert_eq!(
            publications(&run.trace, Local(0))
                .iter()
                .map(|&(_, b, n)| (b, n))
                .collect::<Vec<_>>(),
            [(64, 4)]
        );
    }
}

fn hex(s: &str) -> Vec<u8> {
    let (pairs, remainder) = s.as_bytes().as_chunks::<2>();
    assert!(remainder.is_empty());
    pairs
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

const AES_KEYS: [&str; 11] = [
    "000102030405060708090a0b0c0d0e0f",
    "d6aa74fdd2af72fadaa678f1d6ab76fe",
    "b692cf0b643dbdf1be9bc5006830b3fe",
    "b6ff744ed2c2c9bf6c590cbf0469bf41",
    "47f7f7bc95353e03f96c32bcfd058dfd",
    "3caaa3e8a99f9deb50f3af57adf622aa",
    "5e390f7df7a69296a7553dc10aa31f6b",
    "14f9701ae35fe28c440adf4d4ea9c026",
    "47438735a41c65b9e016baf4aebf7ad2",
    "549932d1f08557681093ed9cbe2c974e",
    "13111d7fe3944a17f307a78b4d2b30c5",
];

fn aes_known_answer() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let input = hex("00112233445566778899aabbccddeeff00000000000000000000000000000000");
    let output = hex("69c4e0d86a7b0430d8cdb78070b4c55ac6a13b37878f5b826f4f8162a1c8d879");
    let keys = AES_KEYS
        .iter()
        .flat_map(|round| hex(round).repeat(2))
        .collect();
    (input, output, keys)
}

#[path = "support/compiled_workloads.rs"]
mod compiled_workloads;

#[test]
fn aes128_ten_rounds_match_two_known_blocks_and_preserve_single_block_tail() {
    use AddressSpace::Local;
    // AES-128 key expansion for the FIPS 197 example key. Each key and state
    // is packed in the standard column order in each 128-bit half.
    let (input, output, key_bytes) = aes_known_answer();
    for blocks in [1, 2] {
        let mut program =
            "{vld 1,0,0; vld 2,0,0 [0,256]}\n{nop.n 0,0,2}\n{vxor 1,1,2 [9]}\n".to_owned();
        for round in 1..=10 {
            let op = if round == 10 { "aesenclast" } else { "aesenc" };
            writeln!(
                program,
                "{{vld 2,0,0 [0,{}]}}\n{{nop.n 0,0,2}}\n{{{op} 1,1,2}}",
                256 + 32 * round
            )
            .unwrap();
        }
        program.push_str("{nop.n 0,0,2}\n");
        if blocks == 2 {
            program.push_str("{vst 1,0,0 [0,1024]}\n");
        } else {
            program.push_str("{vext 8,1,0 [0]; vext 9,1,0 [16]}\n{st.lsd 8,0,0 [0,1024]; st.lsd 9,0,0 [0,1032]}\n");
        }
        program.push_str("{halt 0,0,0}");
        let run = differential::run(
            encoded(&program),
            vec![
                seed(Local(0), 0, input.clone()),
                seed(Local(0), 256, key_bytes.clone()),
                seed(Local(0), 1024, vec![0xa5; 48]),
            ],
            vec![],
            80,
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let end = blocks * 16;
        assert_eq!(&local(&run)[1024..1024 + end], &output[..end]);
        assert!(local(&run)[1024 + end..1072].iter().all(|&b| b == 0xa5));
        assert_eq!(
            publications(&run.trace, Local(0))
                .iter()
                .map(|&(_, _, n)| n)
                .sum::<usize>(),
            end
        );
    }
}

#[test]
fn maximum_dma_copy_completes_all_524288_chunks_in_order() {
    use AddressSpace::Dram;
    use strata64::v1::{
        cycle::CycleSimulator,
        execution::{ExecutionBinding, Replay, Scenario},
        functional::Functional,
        install::Installer,
    };

    let cap = 16 * 1024 * 1024;
    let copy = request(true, 7, 1, 1);
    let program = format!(
        "{{{}; {}}}\n{{dma.copy 1,0,2 [7]}}\n{{dma.wait 7,0,0}}\n{{halt 0,0,0}}",
        constant(1, cap),
        constant(2, cap)
    );
    let approval = encoded(&program);
    let mut cycle = Installer::new(CycleSimulator::default()).unwrap();
    let mut func = Installer::new(Functional::default()).unwrap();
    let a = cycle.activate(approval.clone()).unwrap();
    let b = func.activate(approval).unwrap();
    let payload: Vec<_> = (0..cap)
        .map(|i| (i.wrapping_mul(19) ^ (i >> 13)) as u8)
        .collect();
    let first_chunk = 3;
    let chunks = cap / 32;
    let final_cycle = first_chunk + u128::from(chunks) - 1;
    let mut events = Vec::with_capacity(chunks as usize);
    for index in 1..chunks {
        events.push(ExternalEvent {
            cycle: first_chunk + u128::from(index) - 1,
            kind: EventKind::Progress {
                request: copy,
                confirmed: index * 32,
            },
        });
    }
    events.push(success(final_cycle, copy));
    let scenario = Scenario {
        binding: ExecutionBinding::installed(&a),
        initial_memory: vec![seed(Dram, 0, payload), seed(Dram, 2 * cap, vec![0xa5; 32])],
        events,
    };
    let input = &scenario.initial_memory[0].bytes;
    let mut first = Replay::new(&scenario, &a).unwrap();
    let mut second = Replay::new(&scenario, &b).unwrap();
    first.start(cycle.backend_mut()).unwrap();
    second.start(func.backend_mut()).unwrap();
    for boundary in 0..=final_cycle {
        let mut actual = cycle.backend_mut().replay_step(&a, &mut first).unwrap();
        let expected = func.backend_mut().replay_step(&b, &mut second).unwrap();
        assert_eq!(actual.stop, expected.stop, "cycle {boundary}");
        assert_eq!(actual.trace, expected.trace, "cycle {boundary}");
        let mut writes = actual
            .trace
            .drain(..)
            .filter_map(|record| match record.event {
                TraceKind::Publication(bytes) => Some((record.cycle, bytes)),
                _ => None,
            });
        if boundary >= first_chunk {
            let offset = (32 * (boundary - first_chunk)) as usize;
            let (cycle, write) = writes.next().unwrap();
            assert_eq!(
                (cycle, write.space, write.base),
                (boundary, Dram, cap + offset as u64)
            );
            assert_eq!(write.bytes, input[offset..offset + 32]);
        }
        assert!(writes.next().is_none());
        assert_eq!(
            actual.stop,
            (boundary == final_cycle).then_some(ExecutionStop::Halted)
        );
        // Full snapshots at allocation, first publication, halfway through,
        // and consumption. Every cycle still compares the complete trace.
        if [
            0,
            2,
            first_chunk,
            first_chunk + u128::from(chunks / 2),
            final_cycle,
        ]
        .contains(&boundary)
        {
            let mut state = cycle.backend().snapshot(&a).unwrap();
            differential::assert_snapshot(
                &mut state,
                &mut func.backend().snapshot(&b).unwrap(),
                "maximum DMA copy",
            );
            if boundary == final_cycle {
                assert!(state.contexts[0].bank.requests.is_empty());
                let copied = state
                    .memory
                    .iter()
                    .filter(|m| m.space == Dram && (cap..2 * cap).contains(&m.base));
                let mut offset = 0;
                for page in copied {
                    assert_eq!(page.base, cap + offset as u64);
                    assert_eq!(page.bytes, input[offset..offset + page.bytes.len()]);
                    offset += page.bytes.len();
                }
                assert_eq!(offset, cap as usize);
                let canary = state
                    .memory
                    .iter()
                    .find(|m| m.space == Dram && m.base == 2 * cap)
                    .unwrap();
                assert_eq!(canary.bytes[..32], [0xa5; 32]);
            }
        }
    }
    first.finish().unwrap();
    second.finish().unwrap();
}
