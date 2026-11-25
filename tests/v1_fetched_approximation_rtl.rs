#[path = "support/v1_fetched.rs"]
mod fetched;

use fetched::{build_bench, compare, executable, local};
use std::{cmp::Ordering, fmt::Write, fs, path::Path, process::Command};
use strata64::v1::{
    Bank,
    diagnostic::Cause,
    execution::TraceKind,
    image::InspectedImage,
    profile::MachineProfile,
    rtl_scalar::{FetchProfile, ScalarFetchImage},
    verify::{inputs::AnalysisInputs, verify_v1},
};

const INFINITY: u32 = 0x7f80_0000;
const NAN: u32 = 0x7fc0_0000;

fn quantize(raw: u32) -> u32 {
    if (1..255).contains(&((raw >> 23) & 255)) {
        let fraction = raw % 2048;
        let units = raw / 2048;
        let rounded =
            (units + u32::from(fraction > 1024 || fraction == 1024 && units % 2 == 1)) * 2048;
        if rounded & INFINITY != INFINITY {
            return rounded;
        }
    }
    raw
}

fn mantissa(bits: u32) -> (u128, i32) {
    let exponent = bits >> 23;
    // Use the hypothetical 2^128 when bracketing the overflow midpoint.
    if exponent == 0 {
        (u128::from(bits), -149)
    } else {
        (
            u128::from((bits & 0x7fffff) | (1 << 23)),
            exponent as i32 - 150,
        )
    }
}

fn reciprocal_raw(bits: u32, root: bool) -> u32 {
    let sign = bits & 0x8000_0000;
    let raw = bits & 0x7fff_ffff;
    if raw > INFINITY || root && sign != 0 && raw != 0 {
        return NAN;
    }
    if raw == 0 {
        return sign | INFINITY;
    }
    if raw == INFINITY {
        return sign;
    }
    let (x, exponent) = mantissa(raw);
    // Compare a candidate to the exact result by multiplying by x (or
    // comparing x*candidate^2 with 1). Search encoded outputs rather than
    // reconstructing the hardware's preselected result exponent.
    let compare_exact = |candidate: u128, power: i32| {
        if candidate == 0 {
            return Ordering::Less;
        }
        let product = if root {
            candidate * candidate * x
        } else {
            candidate * x
        };
        let power = exponent + power * (if root { 2 } else { 1 });
        let highest = 127 - product.leading_zeros() as i32;
        match (power + highest).cmp(&0) {
            Ordering::Equal if !product.is_power_of_two() => Ordering::Greater,
            order => order,
        }
    };
    let mut low = 0u32;
    let mut high = INFINITY;
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        let (v, power) = mantissa(middle);
        if compare_exact(v, power).is_gt() {
            high = middle;
        } else {
            low = middle;
        }
    }
    let (a, power_a) = mantissa(low);
    let (b, power_b) = mantissa(high);
    let scale = power_a.min(power_b);
    let midpoint = (a << (power_a - scale)) + (b << (power_b - scale));
    let order = compare_exact(midpoint, scale - 1);
    sign | if order.is_lt() || order.is_eq() && low % 2 == 1 {
        high
    } else {
        low
    }
}

fn exp2_witnesses() -> impl Iterator<Item = (u32, u32)> {
    include_str!("../audits/v1-rtl-exp2-mpfr.txt")
        .lines()
        .filter(|s| !s.starts_with('#'))
        .map(|s| {
            let (bits, expected) = s.split_once(' ').unwrap();
            (
                u32::from_str_radix(bits, 16).unwrap(),
                u32::from_str_radix(expected, 16).unwrap(),
            )
        })
}

#[test]
fn approximation_pipelines_match_integer_midpoints_and_mpfr() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("build/rtl-approximation-oracle");
    fs::create_dir_all(&work).unwrap();
    let model = work.join("core.vvp");
    let compile = Command::new("iverilog")
        .current_dir(root)
        .args(["-g2012", "-Irtl", "-s", "tb_strata_approximation", "-o"])
        .arg(&model)
        .args([
            "rtl/strata_f32_reciprocal.sv",
            "rtl/strata_f32_exp2.sv",
            "rtl/tb_strata_approximation.sv",
        ])
        .output()
        .unwrap();
    assert!(
        compile.status.success(),
        "{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let mut data = String::new();
    let witness_count = exp2_witnesses().count();
    let exp2: Vec<_> = exp2_witnesses().collect();
    let mut rng = 0x47c6_412bu32;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng
    };
    let mut vectors = vec![
        0, 1, 0x807fffff, 0x80000000, 0x7f7fffff, INFINITY, 0xff800000, 0x7f80beef, 0xffc00000,
        0x40400000,
    ];
    for sign in [0, 0x8000_0000] {
        for exponent in 0..=255 {
            for tail in [0, 1, 0x3fffff, 0x7fffff] {
                vectors.push(sign | (exponent << 23) | tail);
            }
        }
    }
    vectors.extend((0..8192).map(|_| next()));
    for (index, bits) in vectors.iter().copied().enumerate() {
        writeln!(
            data,
            "0 {bits:08x} {:08x}",
            quantize(reciprocal_raw(bits, false))
        )
        .unwrap();
        if let Some(&(input, raw)) = exp2.get(index) {
            writeln!(data, "2 {input:08x} {:08x}", quantize(raw)).unwrap();
        }
        writeln!(
            data,
            "1 {bits:08x} {:08x}",
            quantize(reciprocal_raw(bits, true))
        )
        .unwrap();
    }
    assert!(vectors.len() >= witness_count);
    fs::write(work.join("vectors.hex"), data).unwrap();
    let run = Command::new("vvp")
        .current_dir(&work)
        .arg(model)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "{log}");
    assert!(
        log.contains(&format!("CHECKED {}", vectors.len() * 2 + witness_count)),
        "{log}"
    );
    println!(
        "V1_F_APPROX reciprocal_inputs={} exp2_mpfr_inputs={witness_count}",
        vectors.len()
    );
}

#[test]
fn fetched_f_approximations_obey_six_cycle_results_and_fault_drain() {
    let (work, bench) = build_bench(FetchProfile::CompleteF);
    let fetch = (&*work, &*bench, FetchProfile::CompleteF);
    let profile = MachineProfile::reference();
    let inputs = [
        0, 0x80000000, 1, 0x7f7fffff, 0xbf800000, 0x3f800000, 0x40000000, 0x7f800001,
    ];
    let program = executable(
        "{vld 1,0,0}\n{nop.n 0,0,2}\n\
         {vrcp 2,1,0 [1]; vrsq 3,1,0 [1]}\n\
         {vexp2 4,1,0 [1]; vrsq 5,1,0 [1]}\n\
         {nop.n 0,0,5}\n{halt 0,0,0}",
        &profile,
    );
    let run = compare(
        fetch,
        "both approximation pipelines",
        &program,
        None,
        vec![local(0, &inputs)],
    );
    let register = &run.snapshot.contexts[0].bank.registers;
    let lanes = |n: usize| -> [u32; 8] {
        std::array::from_fn(|i| (register.vector[n][i / 2] >> (32 * (i % 2))) as u32)
    };
    assert_eq!(lanes(2), inputs.map(|x| quantize(reciprocal_raw(x, false))));
    assert_eq!(lanes(3), inputs.map(|x| quantize(reciprocal_raw(x, true))));
    assert_eq!(
        lanes(4),
        [
            0x3f800000, 0x3f800000, 0x3f800000, INFINITY, 0x3f000000, 0x40000000, 0x40800000, NAN
        ]
    );
    for (rd, cycle) in [(2, 10), (3, 10), (4, 11), (5, 11)] {
        assert!(run.trace.iter().any(|record| matches!(&record.event,TraceKind::Writeback(w)
            if w.destination.bank==Bank::Vector && w.destination.index==rd && w.ready_cycle==cycle)));
    }

    let cancel = executable(
        "{movi 4,0,1}\n{vrcp 1,0,0 [1]; vexp2 2,0,0 [1]}\n\
         {vld 5,4,0; vrsq 3,0,0 [1]; vexp2 4,0,0 [1]}\n\
         {nop.n 0,0,6}\n{halt 0,0,0}",
        &profile,
    );
    let run = compare(
        fetch,
        "approximation fault and drain",
        &cancel,
        Some(Cause::Data),
        vec![],
    );
    let saved = run.snapshot.contexts[0].suspended.as_ref().unwrap();
    assert_eq!(saved.fault.detected_cycle, 3);
    assert_eq!(saved.fault.ready_cycle, 8);
    assert_eq!(saved.bank.registers.vector[1], [0x7f8000007f800000; 4]);
    assert_eq!(saved.bank.registers.vector[2], [0x3f8000003f800000; 4]);
    assert_eq!(saved.bank.registers.vector[3], [0; 4]);
    assert_eq!(saved.bank.registers.vector[4], [0; 4]);
    let image = InspectedImage::parse(&program, &profile).unwrap();
    let approval = verify_v1(
        &AnalysisInputs::new(&image, &profile).unwrap(),
        &Default::default(),
    )
    .unwrap();
    assert!(
        matches!(ScalarFetchImage::from_verified_for(&approval,FetchProfile::IeeeFormats),Err(e) if e.contains("cannot issue vrcp"))
    );
    println!("V1_F_APPROX_FOCUS f_slots=2 latency=6 faults=1");
}
