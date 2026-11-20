#[path = "support/v1_differential.rs"]
mod differential;

use std::fmt::Write;

use strata64::v1::{
    Bank,
    assembly::assemble,
    deployment::{Deployment, ProofInputs},
    execution::{AddressSpace, ExecutionStop, MemoryBytes, TraceKind},
    image::InspectedImage,
    image_writer::{ImageSegment, ImageSpec, SegmentContents},
    profile::MachineProfile,
    verify::{inputs::AnalysisInputs, verify_v1},
};

#[derive(Clone, Copy)]
struct Lane {
    code: u8,
    width: u8,
    fraction: u8,
    signed: bool,
}

const TYPES: [Lane; 10] = [
    Lane::float(0, 64, 52),
    Lane::float(1, 32, 23),
    Lane::float(2, 16, 7),
    Lane::int(3, 32, true),
    Lane::int(4, 16, true),
    Lane::int(5, 8, true),
    Lane::float(6, 16, 10),
    Lane::int(7, 32, false),
    Lane::int(8, 16, false),
    Lane::int(9, 8, false),
];

impl Lane {
    const fn float(code: u8, width: u8, fraction: u8) -> Self {
        Self {
            code,
            width,
            fraction,
            signed: true,
        }
    }
    const fn int(code: u8, width: u8, signed: bool) -> Self {
        Self {
            code,
            width,
            fraction: 0,
            signed,
        }
    }
    fn lanes(self) -> usize {
        256 / usize::from(self.width)
    }
    fn sign(self) -> u64 {
        1 << (self.width - 1)
    }
    fn mask(self) -> u64 {
        self.sign() | (self.sign() - 1)
    }
    fn infinity(self) -> u64 {
        self.sign() - (1 << self.fraction)
    }
    fn nan(self) -> u64 {
        self.infinity() | 1 << (self.fraction - 1)
    }
    fn bias(self) -> i32 {
        (1 << (self.width - 2 - self.fraction)) - 1
    }
    fn power(self, exponent: i32) -> u64 {
        if exponent + self.bias() <= 0 {
            return 1 << (exponent - 1 + self.bias() + i32::from(self.fraction));
        }
        ((exponent + self.bias()) as u64) << self.fraction
    }
    fn integer(self, bits: u64) -> i64 {
        if self.signed && bits & self.sign() != 0 {
            bits as i64 - (1i64 << self.width)
        } else {
            bits as i64
        }
    }
}

// Convert lanes to exact binary64 values. A lane made from narrower IEEE
// fields, or an integer of at most 32 bits, is exactly representable.
fn real(ty: Lane, raw: u64) -> f64 {
    if ty.fraction == 0 {
        return ty.integer(raw) as f64;
    }
    if ty.width == 64 {
        return f64::from_bits(raw);
    }
    let mag = raw & (ty.sign() - 1);
    let exponent = (mag >> ty.fraction) as i32;
    let fraction = mag & ((1 << ty.fraction) - 1);
    let value = if mag > ty.infinity() {
        f64::NAN
    } else if mag == ty.infinity() {
        f64::INFINITY
    } else if exponent == 0 {
        fraction as f64 * 2f64.powi(1 - ty.bias() - i32::from(ty.fraction))
    } else {
        ((1 << ty.fraction) + fraction) as f64
            * 2f64.powi(exponent - ty.bias() - i32::from(ty.fraction))
    };
    if raw & ty.sign() == 0 { value } else { -value }
}

// Find the nearest representable endpoints in numerical order and compare
// against their exact dyadic midpoint. This does not use the engine's
// significand/guard/sticky rounding implementation.
fn round_narrow(x: f64, ty: Lane) -> u64 {
    if x.is_nan() {
        return ty.nan();
    }
    if ty.width == 64 {
        return x.to_bits();
    }
    let sign = if x.is_sign_negative() { ty.sign() } else { 0 };
    let mut lo = 0;
    let mut hi = ty.infinity();
    while hi - lo > 1 {
        let mid = (hi + lo) / 2;
        if real(ty, mid) <= x.abs() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let lower = real(ty, lo);
    let upper = if hi == ty.infinity() {
        2f64.powi(ty.bias() + 1)
    } else {
        real(ty, hi)
    };
    let midpoint = (lower + upper) / 2.0;
    sign | if x.abs() > midpoint || x.abs() == midpoint && lo & 1 == 1 {
        hi
    } else {
        lo
    }
}

fn conversion(src: Lane, dst: Lane, bits: u64) -> u64 {
    if dst.fraction != 0 {
        round_narrow(real(src, bits), dst)
    } else if src.fraction == 0 {
        src.integer(bits) as u64 & dst.mask()
    } else if dst.signed {
        let max = (dst.sign() - 1) as i64;
        let result = (real(src, bits) as i64).clamp(-max - 1, max);
        result as u64 & dst.mask()
    } else {
        (real(src, bits) as u64).min(dst.mask())
    }
}

fn pack(ty: Lane, lanes: impl IntoIterator<Item = u64>) -> [u8; 32] {
    let mut result = [0; 32];
    let width = usize::from(ty.width) / 8;
    for (chunk, lane) in result.chunks_exact_mut(width).zip(lanes) {
        chunk.copy_from_slice(&lane.to_le_bytes()[..width]);
    }
    result
}

#[derive(Clone, Copy)]
enum ResultKind {
    Scalar,
    Vector,
    Reduction,
}

impl ResultKind {
    fn destination(self) -> (Bank, u8) {
        match self {
            Self::Vector => (Bank::Vector, 4),
            Self::Scalar | Self::Reduction => (Bank::Scalar, 11),
        }
    }
}
use ResultKind::{Reduction as RED, Scalar as R, Vector as V};

struct ExpectedWrite {
    operation: String,
    destination: (Bank, u8),
    cycle: u128,
    value: [u64; 4],
}

struct NumericCases {
    code: String,
    data: Vec<u8>,
    expected: Vec<ExpectedWrite>,
    issue: u128,
}

impl NumericCases {
    fn new() -> Self {
        Self {
            code: String::new(),
            data: Vec::new(),
            expected: Vec::new(),
            issue: 1,
        }
    }
    fn add(
        &mut self,
        operation: String,
        inputs: [[u8; 32]; 3],
        kind: ResultKind,
        delay: u8,
        bytes: [u8; 32],
    ) {
        // Encode the full signed byte offset with both immediate extensions.
        let address = self.data.len();
        writeln!(
            self.code,
            "{{movi 1,0,{} [{},0]}}",
            address & 63,
            address >> 6
        )
        .unwrap();
        if matches!(kind, R) {
            self.code.push_str(
                "{ld.lsd 8,1,0; ld.lsd 9,1,0 [0,32]}
{ld.lsd 10,1,0 [0,64]}
{nop.n 0,0,2}
",
            );
        } else {
            self.code.push_str(
                "{vld 1,1,0; vld 2,1,0 [0,32]}
{vld 3,1,0 [0,64]}
{nop.n 0,0,2}
",
            );
        }
        let issue = self.issue + 5;
        writeln!(self.code, "{{{operation}}}").unwrap();
        if delay > 1 {
            writeln!(self.code, "{{nop.n 0,0,{}}}", delay - 1).unwrap();
        }
        self.expected.push(ExpectedWrite {
            operation,
            destination: kind.destination(),
            cycle: issue + u128::from(delay),
            value: std::array::from_fn(|i| {
                u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap())
            }),
        });
        self.data.extend(inputs.into_iter().flatten());
        self.issue = issue + u128::from(delay);
    }
    fn check(mut self) {
        self.code.push_str("{halt 0,0,0}");
        let profile = MachineProfile::reference();
        let deployment = Deployment::parse(
            br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":65536,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":65536,"core":0,"kind":"arena","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[8,8,8,8]}"#,
            &profile,
        ).unwrap();
        let image = ImageSpec {
            entry: 0,
            core: None,
            segments: &[ImageSegment {
                id: 0,
                base: 0,
                supervisor: false,
                contents: SegmentContents::Code(
                    assemble(&self.code, profile.bundle_limits()).unwrap(),
                ),
            }],
            handlers: &[],
            overlays: &[],
            deployment: &deployment,
            proofs: &ProofInputs::parse(b"[]", &profile).unwrap(),
        }
        .emit(&profile)
        .unwrap();
        let image = InspectedImage::parse(&image, &profile).unwrap();
        let approved = verify_v1(
            &AnalysisInputs::new(&image, &profile).unwrap(),
            &Default::default(),
        )
        .unwrap();
        let run = differential::run(
            approved,
            vec![MemoryBytes {
                space: AddressSpace::Local(0),
                base: 0,
                bytes: self.data,
            }],
            vec![],
            self.issue as u64 + 2,
            |_, _, _| {},
        );
        assert_eq!(run.stop, ExecutionStop::Halted);
        let writes: Vec<_> = run
            .trace
            .iter()
            .filter_map(|record| match &record.event {
                TraceKind::Writeback(w)
                    if (w.destination.bank, w.destination.index) == R.destination()
                        || (w.destination.bank, w.destination.index) == V.destination() =>
                {
                    Some((
                        record.cycle,
                        (w.destination.bank, w.destination.index),
                        w.value,
                    ))
                }
                _ => None,
            })
            .collect();
        assert_eq!(writes.len(), self.expected.len());
        assert!(run.snapshot.contexts[0].bank.pending.is_empty());
        for (write, actual) in self.expected.into_iter().zip(writes) {
            assert_eq!(
                actual,
                (write.cycle, write.destination, write.value),
                "{}",
                write.operation
            );
        }
    }
}

fn scalar(raw: u64) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[..8].copy_from_slice(&raw.to_le_bytes());
    bytes
}

#[test]
fn scalar_and_vector_ieee_special_values_and_rounding_boundaries() {
    let mut cases = NumericCases::new();
    for ty in TYPES.into_iter().filter(|t| t.fraction != 0) {
        let one = ty.power(0);
        let half_ulp = ty.power(-i32::from(ty.fraction) - 1);
        let neg = ty.sign();
        let inf = ty.infinity();
        let nan = ty.nan();
        let least_normal = 1 << ty.fraction;
        let binary = [
            ("add", inf | 1, one, nan),   // signaling NaN
            ("sub", nan | 1, one, nan),   // quiet NaN payload
            ("add", inf, neg | inf, nan), // opposite infinities
            ("mul", inf, 0, nan),         // invalid
            ("add", inf, inf, inf),
            ("add", inf - 1, inf - 1, inf), // finite overflow
            ("mul", (inf - 1) | neg, ty.power(1), inf | neg),
            ("sub", one, one, 0),   // exact cancellation
            ("add", neg, neg, neg), // two negative zeros
            ("add", neg, 0, 0),
            ("sub", neg, 0, neg),
            ("mul", neg, one, neg),
            ("mul", 1 | neg, ty.power(-1), neg), // signed underflow tie
            ("mul", 3, ty.power(-1), 2),         // odd tie
            ("mul", least_normal, ty.power(-1), least_normal >> 1),
            ("add", least_normal - 1, 1, least_normal), // subnormal carry
            ("add", one, half_ulp, one),                // even tie
            ("add", one + 1, half_ulp, one + 2),        // odd tie
        ];
        for (op, a, b, expected) in binary {
            cases.add(
                format!("f{op} 11,8,9 [{}]", ty.code),
                [scalar(a), scalar(b), [0; 32]],
                R,
                4,
                scalar(expected),
            );
        }
        for op in ["add", "sub", "mul"] {
            let inputs: Vec<_> = binary.iter().filter(|case| case.0 == op).collect();
            for lane_start in (0..inputs.len()).step_by(ty.lanes()) {
                let lanes = inputs.iter().skip(lane_start).take(ty.lanes());
                let a = pack(ty, lanes.clone().map(|c| c.1));
                let b = pack(ty, lanes.clone().map(|c| c.2));
                let want = pack(ty, lanes.map(|c| c.3));
                cases.add(
                    format!("v{op} 4,1,2 [{}]", ty.code),
                    [a, b, [0; 32]],
                    V,
                    4,
                    want,
                );
            }
        }
        for (op, a, b, out) in [
            ("vmin", 0, neg, neg),
            ("vmax", neg, 0, 0),
            ("vmin", inf | 1, neg | one, neg | one),
            ("vmax", one, nan, one),
            ("vmin", inf | 1, nan, nan),
            ("vabs", neg | nan | 1, 0, nan),
            ("vabs", neg | 1, 0, 1),
        ] {
            let repeat = |n| pack(ty, [n; 32]);
            let rb = if op == "vabs" { 0 } else { 2 };
            cases.add(
                format!("{op} 4,1,{rb} [{}]", ty.code),
                [repeat(a), repeat(b), [0; 32]],
                V,
                4,
                repeat(out),
            );
        }
    }
    cases.check();
}

#[test]
fn integer_lanes_wrap_and_reduce_at_each_type_width() {
    let mut cases = NumericCases::new();
    for (opcode, latency, a, b, answer) in [
        ("add", 1, u64::MAX, 1, 0),
        ("sub", 1, 0, 1, u64::MAX),
        ("mul", 3, 1 << 63, 2, 0),
        ("mulhu", 4, u64::MAX, u64::MAX, u64::MAX - 1),
        ("mulhs", 4, u64::MAX, u64::MAX, 0),
        ("mulhs", 4, 1 << 63, 2, u64::MAX),
        ("sra", 1, 1 << 63, 127, u64::MAX),
        ("shr", 1, 1 << 63, 127, 1),
        ("shl", 1, 1, 64, 1),
    ] {
        cases.add(
            format!("{opcode} 11,8,9"),
            [scalar(a), scalar(b), [0; 32]],
            R,
            latency,
            scalar(answer),
        );
    }
    for ty in TYPES.into_iter().filter(|t| t.fraction == 0) {
        let mask = ty.mask();
        let a = [ty.sign(), mask, 0, 1, ty.sign() - 1, 17];
        let b = [mask, 1, mask, 0, ty.sign() + 1, ty.sign() + 2];
        let pairs = || {
            a.into_iter()
                .cycle()
                .zip(b.into_iter().cycle())
                .take(ty.lanes())
        };
        let first = pack(ty, a.into_iter().cycle());
        let second = pack(ty, b.into_iter().cycle());
        for (op, delay, calculate) in [
            ("vadd", 1, u64::wrapping_add as fn(u64, u64) -> u64),
            ("vsub", 1, u64::wrapping_sub),
            ("vmul", 3, u64::wrapping_mul),
        ] {
            let out = pairs().map(|(a, b)| calculate(a, b) & mask);
            cases.add(
                format!("{op} 4,1,2 [{}]", ty.code),
                [first, second, [0; 32]],
                V,
                delay,
                pack(ty, out),
            );
        }
        let acc = pack(ty, [mask; 32]);
        let fused = pairs().map(|(a, b)| a.wrapping_mul(b).wrapping_add(mask) & mask);
        let descriptor = u32::from(ty.code) | (3 << 10) | (1 << 20);
        cases.add(
            format!("vfma 4,1,2 [{descriptor}]"),
            [first, second, acc],
            V,
            3,
            pack(ty, fused),
        );
        let test = || a.into_iter().cycle().take(ty.lanes());
        let sum = test().sum::<u64>() & mask;
        let max = test().max_by_key(|n| ty.integer(*n)).unwrap();
        for (op, out) in [("vred.add", sum), ("vred.max", max)] {
            cases.add(
                format!("{op} 11,1,0 [{}]", ty.code),
                [pack(ty, test()), [0; 32], [0; 32]],
                RED,
                4,
                scalar(out),
            );
        }
    }
    cases.check();
}

#[test]
fn fused_results_and_balanced_reductions_match_exact_lanes() {
    let mut cases = NumericCases::new();
    for ty in TYPES.into_iter().filter(|t| t.fraction != 0) {
        let one = ty.power(0);
        let neg = ty.sign();
        let a = one + 1;
        let b = one - 2;
        // (1 + u) * (1 - u) - 1 = -u^2, even though the product alone rounds to 1.
        let c = one | neg;
        let exact = ty.power(-2 * i32::from(ty.fraction)) | neg;
        let repeat = |n| pack(ty, [n; 32]);
        cases.add(
            format!("fma 11,8,9 [{}]", ty.code as u32 | (10 << 10) | (1 << 20)),
            [scalar(a), scalar(b), scalar(c)],
            R,
            4,
            scalar(exact),
        );
        cases.add(
            format!("vfma 4,1,2 [{}]", ty.code as u32 | (3 << 10) | (1 << 20)),
            [repeat(a), repeat(b), repeat(c)],
            V,
            4,
            repeat(exact),
        );
        let eighth = ty.power(-i32::from(ty.fraction) - 2);
        let sum = pack(ty, [one, eighth, c, eighth].into_iter().cycle());
        cases.add(
            format!("vred.add 11,1,0 [{}]", ty.code),
            [sum, [0; 32], [0; 32]],
            RED,
            4,
            scalar(0),
        );
        for (values, want) in [
            ([ty.nan(), neg, 0, ty.infinity() | 1], 0),
            (
                [ty.nan() | 1, ty.nan(), ty.infinity() | 1, ty.nan() | neg],
                ty.nan(),
            ),
        ] {
            let max = pack(ty, values.into_iter().cycle());
            cases.add(
                format!("vred.max 11,1,0 [{}]", ty.code),
                [max, [0; 32], [0; 32]],
                RED,
                4,
                scalar(want),
            );
        }
    }
    let bf = TYPES[2];
    let f32 = TYPES[1];
    let a = pack(
        bf,
        [
            0x4100, 0xc100, 0x3f80, 0x3f80, 0x3f80, 0x3f80, 0x7f80, 0, 0x8000, 0x8000, 0x7f80,
            0xff80, 0x4700, 0x4040, 1, 0,
        ],
    );
    let b = pack(
        bf,
        [
            0x3f80, 0x3f80, 0x3380, 0x3380, 0xb300, 0xb300, 0, 0x3f80, 0x3f80, 0x3f80, 0x3f80,
            0x3f80, 0x4700, 0x4080, 0x3f80, 0,
        ],
    );
    let acc = pack(
        f32,
        [
            0x80000000, 0x3f800000, 0x3f800000, 0, 0x80000000, 0, 0xce800000, 1,
        ],
    );
    let want = pack(
        f32,
        [
            0, 0x3f800001, 0x3f7fffff, 0x7fc00000, 0x80000000, 0x7fc00000, 0x41400000, 0x00010001,
        ],
    );
    cases.add("vdotb.f32 4,1,2 [1051649]".into(), [a, b, acc], V, 4, want);
    let i8 = TYPES[5];
    let i32 = TYPES[3];
    let a = pack(i8, [255, 128, 3, 4].into_iter().cycle());
    let b = pack(i8, [127, 128, 7, 248].into_iter().cycle());
    let acc = pack(i32, (0..8).map(|i| 0xffff_fffc + (i % 4)));
    for (mode, product_sum) in [
        (0, 128 * 128 + 21 - 127 - 32),
        (1, 255 * 127 - 128 * 128 + 21 - 32),
    ] {
        let descriptor = 3 | (3 << 10) | (mode << 16) | (1 << 20);
        let want = pack(
            i32,
            (0..8).map(|i| (0xffff_fffc + (i % 4) + product_sum) & 0xffff_ffff),
        );
        cases.add(
            format!("vdot8.i32 4,1,2 [{descriptor}]"),
            [a, b, acc],
            V,
            4,
            want,
        );
    }
    cases.check();
}

#[test]
fn all_conversion_type_pairs_cover_endpoints_and_lane_counts() {
    for src in TYPES {
        let sign = src.sign();
        let values = if src.fraction == 0 {
            vec![
                0,
                1,
                sign - 1,
                sign,
                sign + 1,
                src.mask(),
                src.mask() - 1,
                127,
                129,
            ]
        } else {
            let one = src.power(0);
            let inf = src.infinity();
            let normal = 1 << src.fraction;
            vec![
                0,
                sign,
                (one + (normal >> 1)) | sign,
                src.power(1) + (normal >> 2),
                inf,
                inf | sign,
                inf | 1,
                src.nan() | sign | 3,
                inf - 1,
                (inf - 1) | sign,
                1,
                sign | 1,
                normal - 1,
                normal,
            ]
        };
        let mut cases = NumericCases::new();
        for dst in TYPES {
            let mut values = values.clone();
            if src.fraction != 0 {
                let exp = if dst.fraction == 0 {
                    i32::from(dst.width) - i32::from(dst.signed)
                } else {
                    (1 - dst.bias()).max(1 - src.bias())
                };
                if exp <= src.bias() {
                    let boundary = src.power(exp);
                    values.extend([
                        boundary - 1,
                        boundary,
                        boundary + 1,
                        sign | boundary,
                        sign | (boundary + 1),
                    ]);
                }
                if dst.fraction != 0 && src.fraction > dst.fraction {
                    let step = 1 << (src.fraction - dst.fraction);
                    let tie = src.power(0) + step / 2;
                    values.extend([
                        tie - 1,
                        tie,
                        tie + 1,
                        tie + step,
                        sign | tie,
                        sign | (tie + step),
                    ]);
                }
            }
            // Put endpoint values in low corresponding lanes too when the
            // conversion drops high source lanes. The distinct later lanes
            // exercise padding/truncation rather than broadcast.
            for n in (0..values.len()).step_by(src.lanes().min(dst.lanes())) {
                let lanes = values.iter().copied().cycle().skip(n).take(src.lanes());
                let expect = lanes
                    .clone()
                    .take(dst.lanes())
                    .map(|bits| conversion(src, dst, bits));
                let d = src.code | (dst.code << 4);
                cases.add(
                    format!("vcvt 4,1,0 [{d}]"),
                    [pack(src, lanes), [0; 32], [0; 32]],
                    V,
                    2,
                    pack(dst, expect),
                );
            }
        }
        cases.check();
    }
}

#[test]
fn approximation_special_intervals_publish_literal_bits_at_fixed_latency() {
    let ty = TYPES[1];
    let inputs = pack(
        ty,
        [
            0,
            0x8000_0000,
            0xffc0_0042,
            0x7f80_0001,
            0xff80_0000,
            0x7f80_0000,
            0x3280_0000,
            0xb280_0000,
        ],
    );
    let mut cases = NumericCases::new();
    for (op, result) in [
        (
            "vrcp",
            [
                0x7f80_0000,
                0xff80_0000,
                0x7fc0_0000,
                0x7fc0_0000,
                0x8000_0000,
                0,
                0x4c80_0000,
                0xcc80_0000,
            ],
        ),
        (
            "vrsq",
            [
                0x7f80_0000,
                0xff80_0000,
                0x7fc0_0000,
                0x7fc0_0000,
                0x7fc0_0000,
                0,
                0x4600_0000,
                0x7fc0_0000,
            ],
        ),
        (
            "vexp2",
            [
                0x3f80_0000,
                0x3f80_0000,
                0x7fc0_0000,
                0x7fc0_0000,
                0,
                0x7f80_0000,
                0x3f80_0000,
                0x3f80_0000,
            ],
        ),
    ] {
        cases.add(
            format!("{op} 4,1,0 [1]"),
            [inputs, [0; 32], [0; 32]],
            V,
            6,
            pack(ty, result),
        );
    }
    let inputs = pack(
        ty,
        [
            0x4300_0000,
            0xc316_0000,
            0x42fe_0000,
            0xc315_0000,
            0xbf80_0000,
            0xc000_0000,
            0x3f80_0000,
            0x4000_0000,
        ],
    );
    let expected = pack(
        ty,
        [
            0x7f80_0000,
            0,
            0x7f00_0000,
            1,
            0x3f00_0000,
            0x3e80_0000,
            0x4000_0000,
            0x4080_0000,
        ],
    );
    cases.add(
        "vexp2 4,1,0 [1]".into(),
        [inputs, [0; 32], [0; 32]],
        V,
        6,
        expected,
    );
    let inputs = pack(
        ty,
        [
            0x4040_0000,
            0xc040_0000,
            1,
            0x8000_0001,
            0x7f7f_ffff,
            0xff7f_ffff,
            0x4080_0000,
            0xc080_0000,
        ],
    );
    let expected = pack(
        ty,
        [
            0x3eaa_a800,
            0xbeaa_a800,
            0x7f80_0000,
            0xff80_0000,
            0x0020_0000,
            0x8020_0000,
            0x3e80_0000,
            0xbe80_0000,
        ],
    );
    cases.add(
        "vrcp 4,1,0 [1]".into(),
        [inputs, [0; 32], [0; 32]],
        V,
        6,
        expected,
    );
    cases.check();
}
