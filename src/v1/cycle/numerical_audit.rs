use super::{Opcode, approximation, round_approximation};
use std::{
    fs::File,
    io::{BufRead, BufReader, BufWriter, Write},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

const RADIUS: f64 = 1.0 / (1u64 << 45) as f64;
const OPS: [Opcode; 3] = [Opcode::Vrcp, Opcode::Vrsq, Opcode::Vexp2];

fn reduced(bits: u32) -> u32 {
    let magnitude = bits & 0x7fff_ffff;
    if !(0x0080_0000..0x7f80_0000).contains(&magnitude) {
        return bits;
    }
    let (bucket, suffix) = (magnitude / 2048, magnitude % 2048);
    let rounded = (bucket + u32::from(suffix > 1024 || suffix == 1024 && bucket % 2 == 1)) * 2048;
    if rounded == 0x7f80_0000 {
        bits
    } else {
        (bits & 0x8000_0000) | rounded
    }
}

fn compare(op: Opcode, input: u32, expected: u32, functional: bool) {
    let reduced = u64::from(reduced(expected));
    if functional {
        let (rounded, approximation) = crate::v1::functional::audit_approximation(op, input.into());
        assert_eq!(
            rounded,
            expected.into(),
            "functional {op:?} first rounding at {input:#010x}"
        );
        assert_eq!(
            approximation, reduced,
            "functional {op:?} precision reduction at {input:#010x}"
        );
    } else {
        assert_eq!(
            round_approximation(op, input.into()),
            expected.into(),
            "{op:?} first rounding at {input:#010x}"
        );
        assert_eq!(
            approximation(op, input.into()),
            reduced,
            "{op:?} precision reduction at {input:#010x}"
        );
    }
}

fn functional_oracle() -> bool {
    match std::env::var("STRATA_V1_NUMERIC_ENGINE").as_deref() {
        Ok("functional") => true,
        Ok("cycle") | Err(_) => false,
        _ => panic!("unknown V1 numerical engine"),
    }
}

fn exp2_interval(x: f64, table: &[f64]) -> (f64, f64) {
    // x*256 is exact. Over the swept domain, subtracting q/256
    // retains all significant bits even just below zero.
    let q = (x * 256.0).floor() as i32;
    let r = (x - f64::from(q) / 256.0) * std::f64::consts::LN_2;
    let polynomial = 1.0 + r * (1.0 + r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r / 120.0))));
    let center = table[q.rem_euclid(256) as usize] * polynomial;
    // r < 1/256, so the degree-five Taylor tail is below 2^-55.
    // The MPFR table, coefficients, and each of the fewer than twenty
    // binary64 operations add absolute error below 2^-49 in total.
    // Scaling by 2^floor(x) is exact in binary64.
    let scale = f64::from_bits(((1023 + q.div_euclid(256)) as u64) << 52);
    ((center - RADIUS) * scale, (center + RADIUS) * scale)
}

fn reciprocal_interval(x: f64, root: bool) -> (f64, f64) {
    let center = 1.0 / if root { x.sqrt() } else { x };
    // At most two correctly rounded binary64 operations on finite normal
    // quantities. The relative radius also covers the bound arithmetic.
    (center * (1.0 - RADIUS), center * (1.0 + RADIUS))
}

#[test]
#[ignore = "run with scripts/v1_approximation_oracle.py --sweep"]
fn v1_cycle_approximation_sweep() {
    let functional = functional_oracle();
    let directory = std::env::var_os("STRATA_V1_NUMERIC_SWEEP").unwrap();
    let directory = Path::new(&directory);
    let table = std::fs::read(directory.join("table.bin")).unwrap();
    let table: Vec<f64> = table
        .as_chunks::<8>()
        .0
        .iter()
        .map(|w| f64::from_le_bytes(*w))
        .collect();
    assert_eq!(table.len(), 256);
    let manifest = BufReader::new(File::open(directory.join("ranges.txt")).unwrap());
    let workers: usize = std::env::var("STRATA_V1_NUMERIC_WORKERS")
        .unwrap()
        .parse()
        .unwrap();
    let workers = workers.clamp(1, 32);
    let mut unresolved = BufWriter::new(File::create(directory.join("unresolved.txt")).unwrap());

    for line in manifest.lines() {
        let words: Vec<u64> = line
            .unwrap()
            .split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect();
        let [mask, start, end] = words[..] else {
            panic!("bad range manifest")
        };
        assert!(start < end && end <= u64::from(u32::MAX) + 1 && (1..=7).contains(&mask));
        let cursor = AtomicU64::new(start);
        let delegated = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let first = cursor.fetch_add(65536, Ordering::Relaxed);
                        if first >= end {
                            break;
                        }
                        let mut ambiguous = Vec::new();
                        for raw in first..end.min(first + 65536) {
                            let input = raw as u32;
                            let x = f64::from(f32::from_bits(input));
                            for (index, op) in OPS.into_iter().enumerate() {
                                if mask & (1 << index) == 0 {
                                    continue;
                                }
                                let (lo, hi) = if op == Opcode::Vexp2 {
                                    exp2_interval(x, &table)
                                } else {
                                    reciprocal_interval(x, op == Opcode::Vrsq)
                                };
                                let (lo, hi) = ((lo as f32).to_bits(), (hi as f32).to_bits());
                                if lo == hi {
                                    compare(op, input, lo, functional);
                                } else {
                                    ambiguous.push((index, input));
                                }
                            }
                        }
                        delegated.lock().unwrap().extend(ambiguous);
                    }
                });
            }
        });
        let mut ambiguous = delegated.into_inner().unwrap();
        ambiguous.sort_unstable();
        for (index, input) in &ambiguous {
            writeln!(unresolved, "{index} {input}").unwrap();
        }
        println!(
            "V1_NUMERICAL_RANGE mask={mask} first={start} end={end} delegated={}",
            ambiguous.len()
        );
    }
}

#[test]
#[ignore = "run with scripts/v1_approximation_oracle.py --sweep"]
fn v1_cycle_approximation_midpoints() {
    let functional = functional_oracle();
    let directory = std::env::var_os("STRATA_V1_NUMERIC_SWEEP").unwrap();
    let records = BufReader::new(File::open(Path::new(&directory).join("mpfr.txt")).unwrap());
    let mut count = 0;
    for line in records.lines() {
        let words: Vec<u32> = line
            .unwrap()
            .split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect();
        let [index, input, expected] = words[..] else {
            panic!("incomplete MPFR witness")
        };
        compare(OPS[index as usize], input, expected, functional);
        count += 1;
    }
    println!("V1_NUMERICAL_MPFR_DELEGATIONS cases={count}");
}
