#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{build_bench, build_bench_in, compare, executable, local, local_bytes};
use std::fmt::Write;
use strata64::v1::{execution::AddressSpace, profile::MachineProfile, rtl_scalar::FetchProfile};

fn format(ty: u8) -> Option<(u32, u32)> {
    match ty {
        0 => Some((11, 52)),
        1 => Some((8, 23)),
        2 => Some((8, 7)),
        6 => Some((5, 10)),
        _ => None,
    }
}

fn bits(ty: u8) -> u32 {
    match ty {
        0 => 64,
        1 | 3 | 7 => 32,
        2 | 4 | 6 | 8 => 16,
        _ => 8,
    }
}

fn from_float(raw: u64, ty: u8) -> f64 {
    if ty == 0 {
        return f64::from_bits(raw);
    }
    let (e, f) = format(ty).unwrap();
    let exp = (raw >> f) & ((1 << e) - 1);
    let fraction = raw & ((1 << f) - 1);
    let magnitude = if exp == (1 << e) - 1 {
        if fraction == 0 {
            f64::INFINITY
        } else {
            f64::NAN
        }
    } else {
        let mantissa = (fraction + if exp == 0 { 0 } else { 1 << f }) as f64;
        mantissa * 2.0f64.powi(exp.max(1) as i32 - ((1 << (e - 1)) - 1) - f as i32)
    };
    if raw >> (f + e) != 0 {
        -magnitude
    } else {
        magnitude
    }
}

fn to_float(x: f64, ty: u8) -> u64 {
    let (e, f) = format(ty).unwrap();
    let infinity = ((1u64 << e) - 1) << f;
    if x.is_nan() {
        return infinity | (1u64 << (f - 1));
    }
    if ty == 0 {
        return x.to_bits();
    }
    if ty == 1 {
        return u64::from((x as f32).to_bits());
    }

    // Narrow from the exact binary64 significand. Integer/source-format
    // widening into binary64 is exact for all the formats tested here.
    let sign = u64::from(x.is_sign_negative()) << (e + f);
    if !x.is_finite() {
        return sign | infinity;
    }
    if x == 0.0 {
        return sign;
    }
    let raw = x.to_bits();
    let exp = (raw >> 52) & 2047;
    let significand = (raw & ((1u64 << 52) - 1)) + if exp == 0 { 0 } else { 1u64 << 52 };
    let quantum = exp.max(1) as i32 - 1075;
    let top = 63 - significand.leading_zeros() as i32;
    let bias = (1 << (e - 1)) - 1;
    let exponent = quantum + top;
    let subnormal = exponent < 1 - bias;
    let cut = if subnormal {
        1 - bias - f as i32 - quantum
    } else {
        top - f as i32
    };
    let mut rounded = if cut > 63 {
        0
    } else if cut <= 0 {
        significand << (-cut)
    } else {
        let discarded = significand % (1u64 << cut);
        let half = 1u64 << (cut - 1);
        let kept = significand >> cut;
        kept + u64::from(discarded > half || discarded == half && kept % 2 == 1)
    };
    if subnormal {
        return sign | rounded;
    }
    let mut biased = exponent + bias;
    if rounded >> (f + 1) != 0 {
        rounded >>= 1;
        biased += 1;
    }
    if biased >= (1 << e) - 1 {
        sign | infinity
    } else {
        sign | ((biased as u64) << f) | (rounded & ((1u64 << f) - 1))
    }
}

fn packed(values: impl IntoIterator<Item = u64>, ty: u8) -> Vec<u8> {
    values
        .into_iter()
        .flat_map(|raw| raw.to_le_bytes().into_iter().take(bits(ty) as usize / 8))
        .collect()
}

fn local_store(run: &fetched::Outcome) -> &[u8] {
    &run.snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap()
        .bytes
}

fn known_float_choose(lhs: u64, rhs: u64, ty: u8, minimum: bool) -> u64 {
    let x = from_float(lhs, ty);
    let y = from_float(rhs, ty);
    if x.is_nan() {
        to_float(y, ty)
    } else if y.is_nan() {
        lhs
    } else if x == 0.0 && y == 0.0 {
        if minimum { lhs | rhs } else { lhs & rhs }
    } else if if minimum { y < x } else { y > x } {
        rhs
    } else {
        lhs
    }
}

#[test]
fn fetched_ieee_formats_preserve_fusion_and_format_specific_rounding() {
    let (work, bench) = build_bench(FetchProfile::IeeeFormats);
    let fetch = (&*work, &*bench, FetchProfile::IeeeFormats);
    let profile = MachineProfile::reference();
    let mut code = String::from("{movi 6,0,0 [64]}\n");
    let mut initial = vec![];
    let mut expected = vec![];
    for ty in [0, 2, 6] {
        let (e, f) = format(ty).unwrap();
        let high = ((1u64 << e) - 1) << f;
        let sign = 1u64 << (e + f);
        let half = 2.0f64.powi(-1 - (f as i32));
        let lanes = 256 / bits(ty) as usize;
        for example in 0..4 {
            let seed = [
                to_float(1.0 + 2.0 * half, ty),
                to_float(1.0, ty),
                1,
                high - 1,
                high | 1,
                high,
                sign | 1,
                sign,
            ];
            let a: Vec<_> = (0..lanes).map(|i| seed[(i + 2 * example) % 8]).collect();
            let b: Vec<_> = (0..lanes)
                .map(|i| match (i + example) % 8 {
                    0 => to_float(1.0 - 2.0 * half, ty),
                    1 => to_float(half, ty),
                    2 => to_float(0.5, ty),
                    3 => to_float(2.0, ty),
                    4 => 0,
                    5 => sign | high,
                    6 => to_float(2.0, ty),
                    _ => sign,
                })
                .collect();
            let c: Vec<_> = (0..lanes)
                .map(|i| match i % 4 {
                    0 => to_float(-1.0, ty),
                    1 => 1,
                    2 => sign,
                    _ => 0,
                })
                .collect();
            let base = initial.len();
            initial.extend(packed(a.clone(), ty));
            initial.extend(packed(b.clone(), ty));
            initial.extend(packed(c.clone(), ty));
            writeln!(
                code,
                "{{vld 1,0,0 [0,{base}]; vld 2,0,0 [0,{}]}}",
                base + 32
            )
            .unwrap();
            writeln!(code, "{{vld 3,0,0 [0,{}]}}\n{{nop.n 0,0,2}}", base + 64).unwrap();
            let explicit = (1 << 20) + (3 << 10) + u32::from(ty);
            writeln!(
                code,
                "{{vadd 4,1,2 [{ty}]; vsub 5,1,2 [{ty}]}}\n\
                 {{vmul 6,1,2 [{ty}]; vfma 7,1,2 [{explicit}]}}\n\
                 {{vmin 8,1,2 [{ty}]; vmax 9,1,2 [{ty}]}}\n\
                 {{vabs 10,1,0 [{ty}]; vred.add 20,1,0 [{ty}]}}\n\
                 {{vred.max 21,1,0 [{ty}]; vcmp 22,1,2 [{cmp}]}}\n\
                 {{vsel 11,1,2 [{select}]; vext 16,1,0 [{ty}]}}\n\
                 {{vext 17,2,0 [{ty}]; vext 18,3,0 [{ty}]}}\n\
                 {{fadd 23,16,17 [{ty}]; fsub 24,16,17 [{ty}]}}\n\
                 {{fmul 25,16,17 [{ty}]; fma 26,16,17 [{scalar_acc}]}}\n\
                 {{vbcast 12,16,0 [{ty}]}}\n{{nop.n 0,0,2}}",
                cmp = (2 << 16) + u32::from(ty),
                select = (22 << 10) + u32::from(ty),
                scalar_acc = (1 << 20) + (18 << 10) + u32::from(ty),
            )
            .unwrap();
            let arith = |op: usize, i: usize| {
                let (x, y, z) = (
                    from_float(a[i], ty),
                    from_float(b[i], ty),
                    from_float(c[i], ty),
                );
                to_float(
                    match op {
                        0 => x + y,
                        1 => x - y,
                        2 => x * y,
                        _ => x.mul_add(y, z),
                    },
                    ty,
                )
            };
            let lt = (0..lanes)
                .map(|i| u64::from(from_float(a[i], ty) < from_float(b[i], ty)) << i)
                .sum::<u64>();
            let reduce = |maximum: bool| {
                let mut row = a.clone();
                while row.len() > 1 {
                    row = row
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|&[x, y]| {
                            if maximum {
                                known_float_choose(x, y, ty, false)
                            } else {
                                to_float(from_float(x, ty) + from_float(y, ty), ty)
                            }
                        })
                        .collect();
                }
                row[0]
            };
            for rd in 4..=12 {
                writeln!(code, "{{vst {rd},6,1}}").unwrap();
                expected.extend(packed(
                    (0..lanes).map(|i| match rd {
                        4..=7 => arith(rd - 4, i),
                        8 | 9 => known_float_choose(a[i], b[i], ty, rd == 8),
                        10 => to_float(from_float(a[i], ty).abs(), ty),
                        11 => {
                            if lt >> i & 1 != 0 {
                                a[i]
                            } else {
                                b[i]
                            }
                        }
                        12 => a[0],
                        _ => unreachable!(),
                    }),
                    ty,
                ));
            }
            for (reg, value) in [
                (20, reduce(false)),
                (21, reduce(true)),
                (22, lt),
                (23, arith(0, 0)),
                (24, arith(1, 0)),
                (25, arith(2, 0)),
                (26, arith(3, 0)),
            ] {
                writeln!(code, "{{st.lsd {reg},6,0; addi 6,6,8}}").unwrap();
                expected.extend(value.to_le_bytes());
            }
            code.push_str("{addi 6,6,8}\n");
            expected.extend([0; 8]);
        }
    }
    code.push_str("{halt 0,0,0}");
    let run = compare(
        fetch,
        "binary64, bf16 and binary16 arithmetic",
        &executable(&code, &profile),
        None,
        vec![local_bytes(0, initial)],
    );
    assert_eq!(&local_store(&run)[4096..4096 + expected.len()], expected);
    println!("V1_IEEE_ARITHMETIC formats=3 scenarios=12");
}

fn cast(raw: u64, source: u8, destination: u8) -> u64 {
    if format(source).is_some() {
        let num = from_float(raw, source);
        match destination {
            3 => (num as i32) as u32 as u64,
            4 => (num as i16) as u16 as u64,
            5 => (num as i8) as u8 as u64,
            7 => u64::from(num as u32),
            8 => u64::from(num as u16),
            9 => u64::from(num as u8),
            _ => to_float(num, destination),
        }
    } else {
        let integer = match source {
            3 => i64::from(raw as i32),
            4 => i64::from(raw as i16),
            5 => i64::from(raw as i8),
            _ => raw as i64,
        };
        if format(destination).is_some() {
            to_float(integer as f64, destination)
        } else {
            integer as u64 & ((1u64 << bits(destination)) - 1)
        }
    }
}

#[test]
fn fetched_ieee_conversion_matches_one_hundred_lane_type_pairs() {
    let (work, bench) = build_bench_in(FetchProfile::IeeeFormats, "-convert");
    let fetch = (&*work, &*bench, FetchProfile::IeeeFormats);
    let profile = MachineProfile::reference();
    let mut code = String::from("{movi 6,0,0 [64]}\n");
    let mut initial = vec![];
    let mut expected = vec![];
    for source in 0..10 {
        let values: Vec<_> = (0..256 / bits(source))
            .map(|n| {
                if let Some((e, f)) = format(source) {
                    let high = ((1u64 << e) - 1) << f;
                    let sign = 1u64 << (e + f);
                    let samples = [
                        high | 1,
                        high,
                        sign | high,
                        sign | to_float(32768.5, source),
                        to_float(65535.5, source),
                        to_float(255.5, source),
                        to_float(-128.75, source),
                        sign,
                        high - 1,
                        1,
                        sign | 1,
                        to_float(0.499999999999, source),
                        to_float(0.5, source),
                        to_float(-0.5, source),
                        to_float(1.00048828125, source),
                        to_float(4294967295.0, source),
                    ];
                    samples[n as usize]
                } else {
                    let half = 1u64 << (bits(source) - 1);
                    [0, 1, half, half - 1, 2 * half - 1, half + 1, 17, 33][n as usize % 8]
                }
            })
            .collect();
        writeln!(code, "{{vld 1,0,0 [0,{}]}}\n{{nop.n 0,0,2}}", initial.len()).unwrap();
        initial.extend(packed(values.clone(), source));
        for destination in 0..10 {
            let descriptor = (destination << 4) + source;
            writeln!(
                code,
                "{{vcvt 2,1,0 [{descriptor}]}}\n{{nop.n 0,0,1}}\n{{vst 2,6,1}}"
            )
            .unwrap();
            expected.extend(packed(
                (0..256 / bits(destination) as usize)
                    .map(|i| values.get(i).map_or(0, |&v| cast(v, source, destination))),
                destination,
            ));
        }
    }
    code.push_str("{halt 0,0,0}");
    let run = compare(
        fetch,
        "all typed vector conversions",
        &executable(&code, &profile),
        None,
        vec![local_bytes(0, initial)],
    );
    let actual = &local_store(&run)[4096..4096 + expected.len()];
    for (index, (actual, expected)) in actual
        .as_chunks::<32>()
        .0
        .iter()
        .zip(expected.as_chunks::<32>().0)
        .enumerate()
    {
        assert_eq!(
            actual,
            expected,
            "source {}, destination {}",
            index / 10,
            index % 10
        );
    }
    println!("V1_IEEE_CONVERT type_pairs=100");
}

#[test]
fn fetched_bf16_dot_preserves_terms_below_the_cancelling_products() {
    let (work, bench) = build_bench_in(FetchProfile::IeeeFormats, "-dot");
    let fetch = (&*work, &*bench, FetchProfile::IeeeFormats);
    let profile = MachineProfile::reference();
    let a = [
        0x7f7f, 0x7f7f, 0x7f80, 0xff80, 0x7f80, 0x3f80, 0x8000, 0x8000, 0x3f80, 0x3f80, 1, 1,
        0xbf80, 0xbf80, 0x7f81, 0x3f80,
    ];
    let b = [
        0x7f7f, 0xff7f, 0x3f80, 0x3f80, 0, 0x3f80, 0x3f80, 0x3f80, 0x3f80, 0x3f80, 1, 1, 0x3f80,
        0x3f80, 0x3f80, 0x3f80,
    ];
    let acc = [1, 0, 0, 0x80000000, 0x3f000000, 1, 0x40000000, 0];
    let known = [
        1, 0x7fc00000, 0x7fc00000, 0x80000000, 0x40200000, 1, 0, 0x7fc00000,
    ];
    let code = "{vld 1,0,0; vld 2,0,0 [0,32]}\n\
              {vld 3,0,0 [0,64]}\n{nop.n 0,0,2}\n\
              {vdotb.f32 4,1,2 [1051649]; vdotb.f32 3,1,2 [1]}\n\
              {nop.n 0,0,3}\n{vst 3,0,0 [0,128]; vst 4,0,0 [0,160]}\n{halt 0,0,0}";
    let run = compare(
        fetch,
        "exact bfloat16 dot",
        &executable(code, &profile),
        None,
        vec![
            local_bytes(0, packed(a, 2)),
            local_bytes(32, packed(b, 2)),
            local(64, &acc),
        ],
    );
    let local = local_store(&run);
    assert_eq!(&local[128..160], packed(known, 1));
    assert_eq!(&local[160..192], packed(known, 1));
    println!("V1_IEEE_BF16_DOT known_lanes=8");
}

#[test]
fn standalone_ieee64_pipeline_matches_host_arithmetic() {
    use std::{fs, path::Path, process::Command};
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("build/rtl-ieee64-oracle");
    fs::create_dir_all(&work).unwrap();
    let model = work.join("model.vvp");
    let compile = Command::new("iverilog")
        .current_dir(root)
        .args(["-g2012", "-Irtl", "-s", "tb_strata_ieee64", "-o"])
        .arg(&model)
        .args(["rtl/strata_ieee_pipeline.sv", "rtl/tb_strata_ieee64.sv"])
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    let mut data = String::new();
    let mut rng = 0xb9423977b897aa82u64;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut count = 0;
    let mut append = |op, a, b, c| {
        let x = f64::from_bits(a);
        let y = f64::from_bits(b);
        let z = f64::from_bits(c);
        let value = match op {
            0 => x + y,
            1 => x - y,
            2 => x * y,
            _ => x.mul_add(y, z),
        };
        writeln!(
            data,
            "{op:x} {a:016x} {b:016x} {c:016x} {:016x}",
            to_float(value, 0)
        )
        .unwrap();
        count += 1;
    };
    let edges = [
        0u64,
        1,
        1 << 63,
        (1 << 52) - 1,
        1 << 52,
        0x3fe0_0000_0000_0000,
        0x3ff0_0000_0000_0000,
        0x3ff0_0000_0000_0001,
        0xbff0_0000_0000_0000,
        0x7fef_ffff_ffff_ffff,
        0x7ff0_0000_0000_0000,
        0xfff0_0000_0000_0001,
    ];
    for a in edges {
        for b in edges {
            for op in 0..4 {
                append(op, a, b, edges[((a ^ b) >> 48) as usize % edges.len()]);
            }
        }
    }
    for i in 0..4096 {
        let a = next();
        let b = next();
        let c = if i % 2 == 0 {
            next()
        } else {
            (-(f64::from_bits(a) * f64::from_bits(b))).to_bits()
        };
        for op in 0..4 {
            append(op, a, b, c);
        }
    }
    fs::write(work.join("vectors.hex"), data).unwrap();
    let run = Command::new("vvp")
        .current_dir(&work)
        .arg(model)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{log}");
    assert!(log.contains(&format!("CHECKED {count}")), "{log}");
    println!("V1_IEEE_F64 direct_comparisons={count}");
}
