#[path = "support/v1_fetched.rs"]
mod fetched;

use std::{fmt::Write, fs, path::PathBuf};
use strata64::v1::{
    Bank,
    diagnostic::Cause,
    execution::{AddressSpace, TraceKind},
    profile::MachineProfile,
    rtl_scalar::FetchProfile,
};

use fetched::{build_bench, build_bench_in, compare, executable, local, local_bytes};

fn vector_lanes(words: [u64; 4]) -> [u32; 8] {
    std::array::from_fn(|i| (words[i / 2] >> (32 * (i % 2))) as u32)
}

fn local_words(outcome: &fetched::Outcome, offset: usize, count: usize) -> Vec<u64> {
    let local = outcome
        .snapshot
        .memory
        .iter()
        .find(|m| m.space == AddressSpace::Local(0))
        .unwrap();
    local.bytes[offset..offset + 8 * count]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|w| u64::from_le_bytes(*w))
        .collect()
}

// FIPS 180-4 round constants. The host supplies these already added to W.
const SHA_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

#[test]
fn fetched_x_sha256_matches_the_abc_digest_and_schedule() {
    let (work, bench) = build_bench(FetchProfile::CompleteX);
    let fetch = (&*work, &*bench, FetchProfile::CompleteX);
    let profile = MachineProfile::reference();
    let iv = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut schedule = [0u32; 64];
    schedule[0] = 0x61626380;
    schedule[15] = 24;
    let lower0 = |x: u32| x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
    let lower1 = |x: u32| x.rotate_right(17) ^ x.rotate_right(19) ^ (x >> 10);
    for i in 16..64 {
        schedule[i] = schedule[i - 16]
            .wrapping_add(lower0(schedule[i - 15]))
            .wrapping_add(schedule[i - 7])
            .wrapping_add(lower1(schedule[i - 2]));
    }
    let kw: Vec<_> = (0..32)
        .flat_map(|pair| {
            let first = 2 * pair;
            // Ignored lanes are distinct and nonzero.
            [
                SHA_K[first].wrapping_add(schedule[first]),
                SHA_K[first + 1].wrapping_add(schedule[first + 1]),
                99,
                34,
                21,
                55,
                89,
                144,
            ]
        })
        .collect();
    let mut code = String::from(
        "{vld 1,0,0; vld 2,0,0 [0,128]}\n\
         {vld 3,0,0 [0,32]; vld 4,0,0 [0,64]}\n\
         {nop.n 0,0,1}\n\
         {sha256r 1,2,0}\n\
         {aesenc 20,0,0}\n\
         {crc32c 8,0,0}\n\
         {sha256msg 5,3,4}\n\
         {vmatchlen 9,3,4}\n\
         {vld 2,0,0 [0,160]}\n\
         {nop.n 0,0,2}\n\
         {sha256r 1,2,0}\n\
         {sha256msg 6,4,5}\n\
         {nop.n 0,0,3}\n",
    );
    // The output of each eight-word window supplies the next window.
    for rd in 7..=10 {
        writeln!(
            code,
            "{{sha256msg {rd},{},{}}}\n{{nop.n 0,0,3}}",
            rd - 2,
            rd - 1
        )
        .unwrap();
    }
    for pair in 2..32 {
        writeln!(
            code,
            "{{vld 2,0,0 [0,{}]}}\n{{nop.n 0,0,2}}\n{{sha256r 1,2,0}}",
            128 + 32 * pair
        )
        .unwrap();
    }
    code.push_str("{nop.n 0,0,3}\n{halt 0,0,0}");
    let run = compare(
        fetch,
        "SHA-256 abc",
        &executable(&code, &profile),
        None,
        vec![local(0, &iv), local(32, &schedule[..16]), local(128, &kw)],
    );
    let register = &run.snapshot.contexts[0].bank.registers;
    let digest = std::array::from_fn(|i| vector_lanes(register.vector[1])[i].wrapping_add(iv[i]));
    assert_eq!(
        digest,
        [
            0xba7816bf, 0x8f01cfea, 0x414140de, 0x5dae2223, 0xb00361a3, 0x96177a9c, 0xb410ff61,
            0xf20015ad
        ]
    );
    for (rd, expected) in (5..=10).zip(schedule[16..].as_chunks::<8>().0) {
        assert_eq!(vector_lanes(register.vector[rd]), *expected);
    }
    assert_eq!(register.scalar[9], 0);
    let pending: Vec<_> = run
        .trace
        .iter()
        .filter_map(|r| match &r.event {
            TraceKind::Writeback(wb) if wb.ready_cycle == 8 || wb.ready_cycle == 11 => {
                Some((wb.ready_cycle, wb.destination.bank, wb.destination.index))
            }
            _ => None,
        })
        .collect();
    for item in [
        (8, Bank::Vector, 1),
        (8, Bank::Vector, 20),
        (8, Bank::Scalar, 8),
        (11, Bank::Vector, 5),
        (11, Bank::Scalar, 9),
    ] {
        assert!(pending.contains(&item), "missing shared writeback {item:?}");
    }
    println!("V1_X_SHA256 schedule_words=48 compression_rounds=64");
}

#[test]
fn fetched_x_bits_and_byte_match_use_independent_oracles() {
    let (work, bench) = build_bench_in(FetchProfile::CompleteX, "-bits");
    let fetch = (&*work, &*bench, FetchProfile::CompleteX);
    let profile = MachineProfile::reference();
    let mut initial = vec![];
    let mut expected = vec![];
    let mut code = String::from("{movi 6,0,0 [64]}\n");
    let mut rng = 0xd07b_fb15_3c8c_acf1u64;
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    // Use every byte boundary and one completely equal pair. Alternate
    // dense and sparse masks so both halves of the rank tree are exercised.
    for n in 0..=32 {
        let a = if n == 0 { 0 } else { next() };
        let b = match n {
            0 => 0,
            1 => u64::MAX,
            2 => 1 << 63,
            _ if n % 2 == 0 => next(),
            _ => next() & next() & next(),
        };
        let mask: Vec<_> = (0..64).filter(|&i| (b >> i) & 1 != 0).collect();
        let extracted = mask
            .iter()
            .enumerate()
            .map(|(out, &bit)| ((a >> bit) & 1) << out)
            .sum();
        let deposited = mask
            .iter()
            .enumerate()
            .map(|(src, &bit)| ((a >> src) & 1) << bit)
            .sum();
        let mut product = 0u128;
        for i in 0..64 {
            for &j in &mask {
                product ^= u128::from((a >> i) & 1) << (i + j);
            }
        }
        let hash = u128::from(a ^ b) * 0x9e3779b97f4a7c15;
        expected.extend([
            (hash >> 64) as u64 ^ hash as u64,
            product as u64,
            (product >> 64) as u64,
            extracted,
            deposited,
            n as u64,
        ]);
        let mut left = [0u8; 32];
        for byte in &mut left {
            *byte = next() as u8;
        }
        let mut right = left;
        if n < 32 {
            right[n] ^= 0x80;
        }
        let base = initial.len();
        initial.extend(left);
        initial.extend(right);
        initial.extend(a.to_le_bytes());
        initial.extend(b.to_le_bytes());
        assert_eq!(base % 32, 0);
        let word = base + 64;
        writeln!(
            code,
            "{{vld 2,0,0 [0,{base}]; vld 3,0,0 [0,{}]}}",
            base + 32
        )
        .unwrap();
        writeln!(
            code,
            "{{movi 4,0,{} [{}]; movi 5,0,{} [{}]}}",
            word % 64,
            word / 64,
            (word + 8) % 64,
            (word + 8) / 64
        )
        .unwrap();
        code.push_str("{ld.lsd 2,4,0; ld.lsd 3,5,0}\n{vmatchlen 15,2,3}\n{nop.n 0,0,1}\n{hmix 10,2,3}\n{clmul 11,2,3}\n{clmulh 12,2,3}\n{pext 13,2,3}\n{pdep 14,2,3}\n");
        for rd in 10..=15 {
            writeln!(code, "{{st.lsd {rd},6,0; addi 6,6,8}}").unwrap();
        }
        initial.resize(base + 96, 0);
    }
    code.push_str("{halt 0,0,0}");
    let run = compare(
        fetch,
        "bits and first mismatching byte",
        &executable(&code, &profile),
        None,
        vec![local_bytes(0, initial)],
    );
    assert_eq!(local_words(&run, 4096, expected.len()), expected);
    println!("V1_X_BITS inputs=33 byte_prefixes=33");
}

fn leb128(mut value: u64) -> Vec<u8> {
    let mut bytes = vec![];
    loop {
        let group = (value & 0x7f) as u8;
        value >>= 7;
        bytes.push(group | if value == 0 { 0 } else { 0x80 });
        if value == 0 {
            return bytes;
        }
    }
}

fn set_word(code: &mut String, register: u8, value: u64) {
    // Materialize arbitrary 64-bit bit patterns without relying on the
    // sign extension of the ISA's 62-bit literal form. r22 contains 3.
    let upper = value >> 3;
    writeln!(
        code,
        "{{movi {register},0,{} [{},{}]}}",
        upper & 63,
        (upper >> 6) & 0xfff_ffff,
        upper >> 34
    )
    .unwrap();
    writeln!(code, "{{shl {register},{register},22}}").unwrap();
    writeln!(code, "{{addi {register},{register},{}}}", value & 7).unwrap();
}

#[test]
fn fetched_x_varint_handles_boundaries_and_fault_priority() {
    let (work, bench) = build_bench_in(FetchProfile::CompleteX, "-varint");
    let fetch = (&*work, &*bench, FetchProfile::CompleteX);
    let profile = MachineProfile::reference();
    let mut code = String::from("{movi 6,0,0 [48]; movi 22,0,3}\n");
    let values = [
        0,
        1,
        127,
        128,
        624485,
        1 << 21,
        (1 << 35) - 1,
        1 << 42,
        (1 << 56) - 1,
        1 << 56,
        (1 << 63) - 1,
        u64::MAX,
    ];
    let mut expected = vec![];
    for (i, n) in values.into_iter().enumerate() {
        let mut bytes = leb128(n);
        // This decoder accepts redundant zero groups and only examines
        // ten bytes. A terminator outside that region is ignored.
        if i == 1 {
            bytes = vec![0x81, 0x80, 0x00];
        }
        let decoded_length = bytes.len();
        bytes.resize(16, 0xff);
        let chunks = bytes.as_chunks::<8>().0;
        set_word(&mut code, 2, u64::from_le_bytes(chunks[0]));
        set_word(&mut code, 3, u64::from_le_bytes(chunks[1]));
        set_word(&mut code, 10, n);
        code.push_str("{varint.len 13,2,3; varint.d 12,2,3}\n");
        expected.extend([n, decoded_length as u64]);
        if n < (1 << 56) {
            code.push_str("{varint.elen 15,10,0; varint.e 14,10,0}\n");
            let mut encoded = leb128(n);
            let len = encoded.len();
            encoded.resize(8, 0);
            expected.extend([u64::from_le_bytes(encoded.try_into().unwrap()), len as u64]);
        } else {
            code.push_str("{varint.elen 15,10,0}\n");
            expected.push(0);
        }
        for reg in if n < (1 << 56) {
            &[12, 13, 14, 15][..]
        } else {
            &[12, 13, 15]
        } {
            writeln!(code, "{{st.lsd {reg},6,0; addi 6,6,8}}").unwrap();
        }
    }
    code.push_str("{movi 1,0,63 [0xfffffff,0xfffffff]}\n{varint.len 23,1,1; (p1) varint.d 24,1,1}\n{nop.n 0,0,1}\n{halt 0,0,0}");
    let run = compare(
        fetch,
        "valid and guarded LEB128",
        &executable(&code, &profile),
        None,
        vec![],
    );
    assert_eq!(local_words(&run, 3072, expected.len()), expected);
    let r = &run.snapshot.contexts[0].bank.registers.scalar;
    assert_eq!(&r[23..25], &[0, 0]);

    for (name, tail, cause) in [
        (
            "no terminator through byte nine",
            "{st.lsd 5,0,0; movi 8,0,3; varint.d 0,1,1}",
            Cause::Varint,
        ),
        (
            "tenth byte larger than one",
            "{st.lsd 5,0,0; movi 8,0,3; varint.d 0,1,5}",
            Cause::Varint,
        ),
        (
            "encode overflow",
            "{st.lsd 5,0,0; movi 8,0,3; varint.e 0,1,0}",
            Cause::Varint,
        ),
        (
            "memory wins over varint",
            "{vld 4,7,0; movi 8,0,3; varint.d 0,1,1}",
            Cause::Data,
        ),
    ] {
        let code = format!(
            "{{movi 1,0,63 [0xfffffff,0xfffffff]; movi 5,0,0 [10]}}\n\
             {{movi 7,0,1; sha256r 1,0,0}}\n\
             {tail}\n{{nop.n 0,0,4}}\n{{halt 0,0,0}}"
        );
        let run = compare(
            fetch,
            name,
            &executable(&code, &profile),
            Some(cause),
            vec![],
        );
        let saved = run.snapshot.contexts[0].suspended.as_ref().unwrap();
        assert_eq!(saved.bank.registers.scalar[8], 0);
        assert_eq!(local_words(&run, 0, 1), [0]);
        assert_eq!(saved.fault.detected_cycle, 3);
        assert_eq!(saved.fault.ready_cycle, 6);
    }
    println!("V1_X_VARINT valid_inputs={} fault_cases=4", values.len());
}

#[test]
#[ignore = "scripts/test_v1_workload_compiler.py supplies verified workload images"]
fn fetched_x_runs_compiled_c_and_rust_varint() {
    let fixtures = PathBuf::from(std::env::var_os("STRATA_V1_WORKLOAD_DIR").unwrap());
    let (work, bench) = build_bench_in(FetchProfile::CompleteX, "-compiled");
    let fetch = (&*work, &*bench, FetchProfile::CompleteX);
    let records = [(0u64, 1u64), (624485, 3), (300, 2), (u64::MAX, 10), (0, 2)];
    let good: Vec<_> = [
        &[0][..],
        &[0xe5, 0x8e, 0x26],
        &[0xac, 0x02],
        &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01],
        &[0x80, 0],
    ]
    .concat();
    for lang in ["c", "rs"] {
        let name = format!("varint-{lang}");
        let bytes = fs::read(fixtures.join(format!("{name}.elf"))).unwrap();
        for (label, mut input, result, fault) in [
            ("empty", vec![], 0, None),
            ("mixed", good.clone(), 5, None),
            ("truncated", vec![0x80], u64::MAX, None),
            ("overflow", vec![0xff; 10], 0, Some(Cause::Varint)),
        ] {
            let length = input.len() as u32;
            input.resize(128, 0);
            let run = compare(
                fetch,
                label,
                &bytes,
                fault,
                vec![
                    local(0x6000, &[length, 0]),
                    local_bytes(0x6100, input),
                    local_bytes(0x6200, vec![0xa5; 128]),
                ],
            );
            if fault.is_none() {
                assert_eq!(run.snapshot.contexts[0].bank.registers.scalar[8], result);
            }
            let mut expected: Vec<u64> = if label == "mixed" {
                records
                    .into_iter()
                    .flat_map(|(value, len)| [value, len])
                    .collect()
            } else {
                vec![]
            };
            expected.resize(16, 0xa5a5_a5a5_a5a5_a5a5);
            assert_eq!(local_words(&run, 0x6200, 16), expected);
            println!(
                "V1_X_WORKLOAD {name} {label} cycles={}",
                run.snapshot.cores[0].cycle
            );
        }
    }
}
