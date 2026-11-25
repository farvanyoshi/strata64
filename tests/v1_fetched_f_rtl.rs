#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{build_bench, build_bench_in, compare, executable, local, local_bytes};
use std::{fmt::Write, fs, path::PathBuf};
use strata64::v1::{
    Bank,
    diagnostic::Cause,
    execution::{AddressSpace, TraceKind},
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{FetchProfile, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

fn local_store(run: &fetched::Outcome) -> &[u8] {
    &run.snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap()
        .bytes
}

fn extract<const N: usize>(words: [u64; 4]) -> [u8; N] {
    let bytes: Vec<_> = words.into_iter().flat_map(u64::to_le_bytes).collect();
    bytes[..N].try_into().unwrap()
}

fn integer_lanes(input: &[u8], lane_bytes: usize) -> Vec<u32> {
    input
        .chunks(lane_bytes)
        .map(|bytes| {
            let mut raw = [0; 4];
            raw[..lane_bytes].copy_from_slice(bytes);
            u32::from_le_bytes(raw)
        })
        .collect()
}

fn integer_lane_bytes(lanes: impl IntoIterator<Item = u32>, lane_bytes: usize) -> Vec<u8> {
    lanes
        .into_iter()
        .flat_map(|v| v.to_le_bytes().into_iter().take(lane_bytes))
        .collect()
}

#[test]
fn fetched_two_f_slots_execute_the_integer_lane_inventory() {
    let (work, bench) = build_bench(FetchProfile::TypedVectors);
    let fetch = (&*work, &*bench, FetchProfile::TypedVectors);
    let profile = MachineProfile::reference();
    let mut a: Vec<_> = (0..32)
        .map(|i| (i as u8).wrapping_mul(83).wrapping_add(128))
        .collect();
    a[..7].copy_from_slice(&[0, 0, 0, 0x80, 0, 0x80, 0x80]);
    let b: Vec<_> = (0..32).map(|i| (i * 23 + 3) as u8).collect();
    let c: Vec<_> = (0..32).map(|i| (255 - 5 * i) as u8).collect();
    let mut code = String::from(
        "{vld 1,0,0; vld 2,0,0 [0,32]; movi 6,0,0 [64]; movi 14,0,17; vadd 5,0,0 [1]; vfma 6,0,0; crc32c 8,0,0; nop.n 0,0,1}\n\
         {vld 3,0,0 [0,64]; vld 4,0,0 [0,96]; aesenc 7,0,0}\n\
         {nop.n 0,0,3}\n",
    );
    let mut expected = vec![];
    for (ty, width, signed) in [
        (3, 4, true),
        (4, 2, true),
        (5, 1, true),
        (7, 4, false),
        (8, 2, false),
        (9, 1, false),
    ] {
        let bits = width * 8;
        let mask = u32::MAX >> (32 - bits);
        let extend = |value| {
            if signed {
                ((value << (32 - bits)) as i32 >> (32 - bits)) as u32
            } else {
                value
            }
        };
        let order = |value| {
            if signed {
                i64::from(extend(value) as i32)
            } else {
                i64::from(value)
            }
        };
        let aa = integer_lanes(&a, width);
        let bb = integer_lanes(&b, width);
        let cc = integer_lanes(&c, width);
        let lanes = aa.len();
        let signed_cmp: u64 = (0..lanes)
            .map(|i| u64::from(order(aa[i]) < order(bb[i])) << i)
            .sum();
        let unsigned_cmp: u64 = (0..lanes).map(|i| u64::from(aa[i] < bb[i]) << i).sum();
        let explicit = (1 << 20) + (3 << 10) + ty;
        write!(
            code,
            "{{vadd 10,1,2 [{ty}]; vsub 11,1,2 [{ty}]}}\n\
             {{vmul 12,1,2 [{ty}]; vfma 13,1,2 [{explicit}]}}\n\
             {{vmin 14,1,2 [{ty}]; vmax 15,1,2 [{ty}]}}\n\
             {{vabs 16,1,0 [{ty}]; vshl 17,1,2 [{ty}]}}\n\
             {{vshr 18,1,2 [{ty}]; vsra 19,1,2 [{ty}]}}\n\
             {{vand 20,1,2 [{ty}]; vor 21,1,2 [{ty}]}}\n\
             {{vxor 22,1,2 [{ty}]; vbcast 23,14,0 [{ty}]}}\n\
             {{vcmp 24,1,2 [{}]; vcmp 25,1,2 [{}]}}\n\
             {{vsel 24,1,2 [{}]; vext 26,1,0 [{}]}}\n\
             {{vred.add 27,1,0 [{ty}]; vred.max 28,1,0 [{ty}]}}\n\
             {{nop.n 0,0,3}}\n",
            (2 << 16) + ty,
            (6 << 16) + ty,
            (24 << 10) + ty,
            16 * (lanes - 1) + ty
        )
        .unwrap();
        for rd in 10..=24 {
            writeln!(code, "{{vst {rd},6,1}}").unwrap();
        }
        for mode in 0..15 {
            expected.extend(integer_lane_bytes(
                (0..lanes).map(|i| {
                    let (x, y, z) = (aa[i], bb[i], cc[i]);
                    let shift = y & (bits as u32 - 1);
                    let min = if order(x) < order(y) { x } else { y };
                    let max = if order(x) < order(y) { y } else { x };
                    let value = match mode {
                        0 => x.wrapping_add(y),
                        1 => x.wrapping_sub(y),
                        2 => x.wrapping_mul(y),
                        3 => x.wrapping_mul(y).wrapping_add(z),
                        4 => min,
                        5 => max,
                        6 => {
                            if signed {
                                order(x).unsigned_abs() as u32
                            } else {
                                x
                            }
                        }
                        7 => x << shift,
                        8 => x >> shift,
                        9 => {
                            if signed {
                                ((extend(x) as i32) >> shift) as u32
                            } else {
                                x >> shift
                            }
                        }
                        10 => x & y,
                        11 => x | y,
                        12 => x ^ y,
                        13 => 17,
                        14 => {
                            if signed_cmp >> i & 1 == 1 {
                                x
                            } else {
                                y
                            }
                        }
                        _ => unreachable!(),
                    };
                    value & mask
                }),
                width,
            ));
        }
        let sum = aa.iter().fold(0u32, |x, &y| x.wrapping_add(y)) & mask;
        let max = *aa.iter().max_by_key(|&&v| order(v)).unwrap();
        for (rd, value) in [
            (24, signed_cmp),
            (25, unsigned_cmp),
            (26, u64::from(aa[lanes - 1])),
            (27, u64::from(sum)),
            (28, u64::from(max)),
        ] {
            writeln!(code, "{{st.lsd {rd},6,0; addi 6,6,8}}").unwrap();
            expected.extend(value.to_le_bytes());
        }
        // The five scalar words used 40 bytes. Re-align the next vector.
        code.push_str("{addi 6,6,24}\n");
        expected.extend([0; 24]);
    }
    code.push_str(
        "{vcvt 10,1,0 [0x35]; vcvt 11,1,0 [0x93]}\n\
         {vdot8.i32 12,1,2 [1051651]; vdot8.i32 13,1,2 [1117187]}\n\
         {vperm 14,1,2; vcmpeqb 10,1,2}\n\
         {vfindb 11,1,14}\n\
         {nop.n 0,0,2}\n",
    );
    for rd in 10..=14 {
        writeln!(code, "{{vst {rd},6,1}}").unwrap();
    }
    code.push_str("{halt 0,0,0}");
    expected.extend(integer_lane_bytes(
        a.iter().take(8).map(|&v| v as i8 as i32 as u32),
        4,
    ));
    expected.extend(integer_lane_bytes(integer_lanes(&a, 4), 1));
    expected.extend([0; 24]);
    for mixed in [false, true] {
        expected.extend(integer_lane_bytes(
            (0..8).map(|lane| {
                let acc = u32::from_le_bytes(c[lane * 4..lane * 4 + 4].try_into().unwrap());
                (0..4).fold(acc, |sum, j| {
                    let i = lane * 4 + j;
                    let x = if mixed {
                        i32::from(a[i])
                    } else {
                        i32::from(a[i] as i8)
                    };
                    sum.wrapping_add((x * i32::from(b[i] as i8)) as u32)
                })
            }),
            4,
        ));
    }
    expected.extend(
        b.iter()
            .map(|&index| a.get(index as usize).copied().unwrap_or(0)),
    );
    let bytes = executable(&code, &profile);
    let run = compare(
        fetch,
        "typed vector integer widths",
        &bytes,
        None,
        vec![
            local_bytes(0, a.clone()),
            local_bytes(32, b.clone()),
            local_bytes(64, c),
        ],
    );
    let local = local_store(&run);
    assert_eq!(&local[4096..4096 + expected.len()], expected);
    let regs = &run.snapshot.contexts[0].bank.registers;
    let eq: u64 = a
        .iter()
        .zip(&b)
        .enumerate()
        .map(|(i, (x, y))| u64::from(x == y) << i)
        .sum();
    assert_eq!(regs.scalar[10], eq);
    assert_eq!(
        regs.scalar[11],
        a.iter().position(|&x| x == 17).unwrap_or(32) as u64
    );
    assert_eq!(extract::<32>(regs.vector[7]), [0x63; 32]);
    let destinations: Vec<_> = run
        .trace
        .iter()
        .filter_map(|record| match &record.event {
            TraceKind::Writeback(wb)
                if wb.ready_cycle == 5 && wb.destination.bank == Bank::Vector =>
            {
                Some(wb.destination.index)
            }
            _ => None,
        })
        .collect();
    assert_eq!(destinations.len(), 5);
    assert!([3, 4, 5, 6, 7].iter().all(|rd| destinations.contains(rd)));

    let narrow = executable("{vadd 1,0,0 [7]}\n{halt 0,0,0}", &profile);
    let image = InspectedImage::parse(&narrow, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert!(
        matches!(ScalarFetchImage::from_verified_for(&approval,FetchProfile::CompleteX),
        Err(e) if e.contains("cannot issue vadd"))
    );
    let oversubscribed = executable(
        "{vadd 11,0,0 [1]; vadd 12,0,0 [1]}\n\
         {vld 1,0,0; vld 2,0,0 [0,32]; vmul 3,0,0 [7]; vmul 4,0,0 [7]; aesenc 5,0,0}\n\
         {nop.n 0,0,3}\n{halt 0,0,0}",
        &profile,
    );
    let image = InspectedImage::parse(&oversubscribed, &profile).unwrap();
    let error = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .err()
    .expect("more than five vector writebacks must be rejected");
    assert!(error.to_string().contains("writeback"), "{error}");
    println!("V1_F_INTEGER widths=6 vector_writebacks=5 issue_operations=8");
}

fn binary32_bits(n: f32) -> u32 {
    if n.is_nan() { 0x7fc0_0000 } else { n.to_bits() }
}

fn minmax(a: u32, b: u32, minimum: bool) -> u32 {
    let lhs = f32::from_bits(a);
    let rhs = f32::from_bits(b);
    if lhs.is_nan() {
        return binary32_bits(rhs);
    }
    if rhs.is_nan() {
        return a;
    }
    if lhs == 0.0 && rhs == 0.0 {
        return if minimum { a | b } else { a & b };
    }
    if if minimum { rhs < lhs } else { lhs < rhs } {
        b
    } else {
        a
    }
}

fn pairwise(values: [u32; 8], op: impl Fn(u32, u32) -> u32) -> u32 {
    let [a, b, c, d, e, f, g, h] = values;
    op(op(op(a, b), op(c, d)), op(op(e, f), op(g, h)))
}

#[test]
fn fetched_f32_order_and_reduction_match_independent_rounding() {
    let (work, bench) = build_bench_in(FetchProfile::TypedVectors, "-float");
    let fetch = (&*work, &*bench, FetchProfile::TypedVectors);
    let profile = MachineProfile::reference();
    let pairs: [([u32; 8], [u32; 8]); 4] = [
        (
            [
                0x4b800000, 0x3f800000, 0xcb800000, 0x3f800000, 1, 0x00800000, 0x807fffff,
                0x80000000,
            ],
            [
                0, 0x80000000, 0x3f800000, 0x7f800000, 0x7f800001, 0xffc00001, 0x807fffff, 1,
            ],
        ),
        ([0x80000000; 8], [0; 8]),
        (
            [
                0x7f800000, 0xff800000, 0x7f7fffff, 0x7f7fffff, 0xff800001, 0, 0x80000000,
                0x7f800000,
            ],
            [
                0x7f800000, 0xff800000, 0xff7fffff, 0xff7fffff, 0x7f800001, 0x80000000, 0,
                0x7f7fffff,
            ],
        ),
        ([0x7f800001; 8], [0xff800001; 8]),
    ];
    let mut code = String::from("{movi 6,0,0 [64]}\n");
    let mut initial = vec![];
    let mut expected = vec![];
    for (a, b) in pairs {
        let base = initial.len();
        initial.extend(integer_lane_bytes(a, 4));
        initial.extend(integer_lane_bytes(b, 4));
        writeln!(
            code,
            "{{vld 1,0,0 [0,{base}]; vld 2,0,0 [0,{}]}}",
            base + 32
        )
        .unwrap();
        code.push_str(
            "{nop.n 0,0,2}\n\
             {vmin 3,1,2 [1]; vmax 4,1,2 [1]}\n\
             {vabs 5,1,0 [1]; vred.add 10,1,0 [1]}\n\
             {vred.max 11,1,0 [1]; vcmp 12,1,2 [65537]}\n\
             {vcmp 13,1,2 [131073]; vsel 6,1,2 [12289]}\n\
             {nop.n 0,0,2}\n",
        );
        for rd in 3..=6 {
            writeln!(code, "{{vst {rd},6,1}}").unwrap();
        }
        let ne: u64 = (0..8)
            .map(|i| u64::from(f32::from_bits(a[i]) != f32::from_bits(b[i])) << i)
            .sum();
        let lt: u64 = (0..8)
            .map(|i| u64::from(f32::from_bits(a[i]) < f32::from_bits(b[i])) << i)
            .sum();
        expected.extend(integer_lane_bytes(
            (0..8).map(|i| minmax(a[i], b[i], true)),
            4,
        ));
        expected.extend(integer_lane_bytes(
            (0..8).map(|i| minmax(a[i], b[i], false)),
            4,
        ));
        expected.extend(integer_lane_bytes(
            a.map(|x| binary32_bits(f32::from_bits(x).abs())),
            4,
        ));
        expected.extend(integer_lane_bytes(
            (0..8).map(|i| if ne >> i & 1 != 0 { a[i] } else { b[i] }),
            4,
        ));
        let sum = pairwise(a, |x, y| {
            binary32_bits(f32::from_bits(x) + f32::from_bits(y))
        });
        let max = pairwise(a, |x, y| minmax(x, y, false));
        for (reg, value) in [
            (10, u64::from(sum)),
            (11, u64::from(max)),
            (12, ne),
            (13, lt),
        ] {
            writeln!(code, "{{st.lsd {reg},6,0; addi 6,6,8}}").unwrap();
            expected.extend(value.to_le_bytes());
        }
    }
    code.push_str("{halt 0,0,0}");
    let run = compare(
        fetch,
        "binary32 order and balanced reductions",
        &executable(&code, &profile),
        None,
        vec![local_bytes(0, initial)],
    );
    assert_eq!(&local_store(&run)[4096..4096 + expected.len()], expected);

    let cancel = executable(
        "{movi 4,0,1}\n{vabs 1,0,0 [1]; vred.add 9,0,0 [1]}\n\
         {vld 2,4,0; vabs 3,0,0 [1]; vbcast 4,4,0 [7]}\n\
         {nop.n 0,0,4}\n{halt 0,0,0}",
        &profile,
    );
    let run = compare(
        fetch,
        "both F slots cancel and earlier writes drain",
        &cancel,
        Some(Cause::Data),
        vec![],
    );
    let saved = run.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(saved.fault.detected_cycle, 3);
    assert_eq!(saved.fault.ready_cycle, 6);
    assert_eq!(saved.bank.registers.vector[4], [0; 4]);
    println!("V1_F_BINARY32 reduction_cases=8 faults=1");
}

#[test]
#[ignore = "scripts/test_v1_workload_compiler.py supplies verified workload images"]
fn fetched_typed_vectors_run_compiled_dot_and_matrix() {
    let fixtures = PathBuf::from(std::env::var_os("STRATA_V1_WORKLOAD_DIR").unwrap());
    let (work, bench) = build_bench_in(FetchProfile::TypedVectors, "-compiled");
    let fetch = (&*work, &*bench, FetchProfile::TypedVectors);
    let a: [f32; 32] = std::array::from_fn(|i| ((i * 3 % 11) as i32 - 5) as f32);
    let b: [f32; 32] = std::array::from_fn(|i| ((i * 7 % 13) as i32 - 6) as f32);
    for lang in ["c", "rs"] {
        let name = format!("dot-{lang}");
        let bytes = fs::read(fixtures.join(format!("{name}.elf"))).unwrap();
        for n in [0, 8, 31] {
            let run = compare(
                fetch,
                &name,
                &bytes,
                None,
                vec![
                    local(0x4000, &[n as u32, 0]),
                    local(0x4100, &a.map(f32::to_bits)),
                    local(0x4200, &b.map(f32::to_bits)),
                    local_bytes(0x4400, vec![0xa5; 8]),
                ],
            );
            let answer = (0..n).fold(0.0f32, |sum, i| sum + a[i] * b[i]).to_bits();
            assert_eq!(
                run.snapshot.contexts[0].bank.registers.scalar[8],
                u64::from(answer)
            );
            assert_eq!(
                &local_store(&run)[0x4400..0x4408],
                &[answer.to_le_bytes(), [0xa5; 4]].concat()
            );
            println!(
                "V1_F_WORKLOAD {name} terms-{n} cycles={}",
                run.snapshot.cores[0].cycle
            );
        }
        let name = format!("matmul-{lang}");
        let bytes = fs::read(fixtures.join(format!("{name}.elf"))).unwrap();
        let a: [i32; 12] = std::array::from_fn(|i| (i % 9) as i32 - 4);
        let b: [i32; 48] = std::array::from_fn(|i| (i * 7 % 17) as i32 - 8);
        for (rows, depth) in [(0, 3), (1, 0), (2, 3)] {
            let run = compare(
                fetch,
                &name,
                &bytes,
                None,
                vec![
                    local(0x5000, &[rows as u32, 0, depth as u32, 0]),
                    local(0x5100, &a.map(|n| n as u32)),
                    local(0x5200, &b.map(|n| n as u32)),
                    local_bytes(0x5500, vec![0xa5; 192]),
                ],
            );
            let mut expected = vec![0xa5; 192];
            for row in 0..rows {
                for col in 0..10 {
                    let value = (0..depth)
                        .map(|k| a[4 * row + k] * b[16 * k + col])
                        .sum::<i32>()
                        .to_le_bytes();
                    let start = row * 64 + col * 4;
                    expected[start..start + 4].copy_from_slice(&value);
                }
            }
            assert_eq!(
                run.snapshot.contexts[0].bank.registers.scalar[8],
                rows as u64
            );
            assert_eq!(&local_store(&run)[0x5500..0x55c0], expected);
            println!(
                "V1_F_WORKLOAD {name} rows-{rows}-depth-{depth} cycles={}",
                run.snapshot.cores[0].cycle
            );
        }
    }
}
