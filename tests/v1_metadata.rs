use strata64::v1::metadata::{Json, digest, hex, parse_canonical, parse_json, sha256};
#[test]
fn canonical_unicode_numbers_and_key_order() {
    let j = parse_json(
        br#" { "z": [null,true,false,18446744073709551615], "a":"\uD83D\uDE00\/\n\u0001" } "#,
    )
    .unwrap();
    let expected = "{\"a\":\"😀/\\n\\u0001\",\"z\":[null,true,false,18446744073709551615]}";
    assert_eq!(j.canonical(), expected.as_bytes());
    assert_eq!(parse_canonical(expected.as_bytes()).unwrap(), j);
    assert!(parse_canonical(b"{\"z\":0,\"a\":1}").is_err());
    assert!(parse_canonical(br#""\u0061""#).is_err());
    assert_eq!(
        parse_canonical(br#""a""#).unwrap(),
        Json::String("a".into())
    );
}
#[test]
fn malformed_and_ambiguous_metadata_rejected() {
    for b in [
        b"{\"x\":1,\"x\":2}".as_slice(),
        b"[1,]",
        b"{,}",
        b"01",
        b"-1",
        b"1.0",
        b"1e0",
        b"18446744073709551616",
        b"NaN",
        b"true false",
        b"\xef\xbb\xbf{}",
        b"\"\xff\"",
        br#""\uDC00""#,
        br#""\uD800x""#,
        br#""\uD800\u0001""#,
        br#""\q""#,
        b"\"\x01\"",
    ] {
        assert!(parse_json(b).is_err(), "{b:?}");
    }
    assert!(parse_json(&vec![b' '; 1048577]).is_err());
    let deep = format!("{}0{}", "[".repeat(34), "]".repeat(34));
    assert!(parse_json(deep.as_bytes()).is_err());
    let nodes = format!(
        "[{}]",
        std::iter::repeat_n("0", 65536)
            .collect::<Vec<_>>()
            .join(",")
    );
    assert!(parse_json(nodes.as_bytes()).is_err());
}
#[test]
fn sha256_known_answers_and_bound_catalog() {
    for (data, expected) in [
        (
            b"".as_slice(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
    ] {
        assert_eq!(hex(&sha256(data)), expected);
        assert_eq!(digest(expected).unwrap(), sha256(data));
    }
    assert_eq!(
        hex(&sha256(&vec![b'a'; 1_000_000])),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
    assert_eq!(
        sha256(include_bytes!("../isa/v1/isa.json")),
        strata64::v1::catalog::CATALOG_SHA256
    );
    assert_eq!(
        sha256(include_bytes!("../isa/v1/reference-profile.json")),
        strata64::v1::catalog::PROFILE_SHA256
    );
    assert!(digest(&"A".repeat(64)).is_err());
    assert!(digest(&"0".repeat(63)).is_err());
}
#[test]
fn arbitrary_metadata_never_panics() {
    let mut n = 0xaae8_bb71_cc84_4d39u64;
    for length in 0..16000 {
        let mut bytes = vec![];
        for _ in 0..length % 80 {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            bytes.push(n as u8);
        }
        let _ = parse_json(&bytes);
    }
    let json = include_bytes!("../isa/v1/reference-profile.json");
    for end in 0..json.len() {
        assert!(
            parse_json(&json[..end]).is_err() || json[end..].iter().all(u8::is_ascii_whitespace)
        );
    }
}

#[test]
fn full_profile_uses_strict_structured_fields_and_identity() {
    use strata64::v1::{Feature, profile::MachineProfile};
    let p = MachineProfile::reference();
    assert_eq!(p.hash(), strata64::v1::catalog::PROFILE_SHA256);
    assert_eq!(
        (
            p.cores(),
            p.contexts(),
            p.local_bytes(),
            p.code_bytes(),
            p.shared_bytes(),
            p.dram_bytes()
        ),
        (2, 4, 524288, 131072, 33554432, 1073741824)
    );
    assert_eq!(
        (
            p.writeback().scalar,
            p.writeback().vector,
            p.writeback().branch
        ),
        (9, 5, 3)
    );
    assert_eq!(p.local_ports().dma_bytes, 32);
    assert!(p.supports(Feature::Rotation));
    assert_eq!(p.name(), "full-reference-v1");
    assert_eq!(
        p.bytes(),
        include_bytes!("../isa/v1/reference-profile.json")
    );
    for (key, value) in [
        (
            "architecture",
            Json::String("strata64-experimental-0.1".into()),
        ),
        ("endianness", Json::String("big".into())),
        ("latency_unit", Json::String("bundles".into())),
        ("default_wait_cycles", Json::Number(0)),
        ("contexts", Json::Number(1)),
        ("cores", Json::Number(0)),
        ("trap_stack_bytes_per_context", Json::Number(u64::MAX)),
        ("instruction_store_bytes", Json::Number(1)),
        ("dram_bytes", Json::Number(1 << 60)),
        ("max_operations", Json::Number(9)),
        ("ssb_commit_cycles", Json::Number(6)),
        (
            "features",
            Json::Array(vec![Json::String("invented".into())]),
        ),
    ] {
        let mut j = parse_json(p.bytes()).unwrap();
        if let Json::Object(ref mut m) = j {
            m.insert(key.into(), value);
        }
        assert!(
            MachineProfile::parse(&j.canonical()).is_err(),
            "accepted {key}"
        );
    }
    let mut j = parse_json(p.bytes()).unwrap();
    if let Json::Object(ref mut m) = j {
        m.insert("unknown".into(), Json::Null);
    }
    assert!(MachineProfile::parse(&j.canonical()).is_err());
}
#[test]
fn profile_slot_limits_are_applied_to_decoding() {
    use strata64::v1::{
        Instruction, Opcode,
        decode::{DecodeLimits, decode_with_limits},
    };
    let mut words = vec![];
    for n in 0..3 {
        words.extend(
            Instruction::new(Opcode::Add, 0, 1, 2, 3, vec![])
                .unwrap()
                .encode(n == 2)
                .unwrap(),
        );
    }
    assert!(strata64::v1::decode(&words).is_err());
    let l = DecodeLimits {
        slots: [1, 3, 2, 1, 1],
        ..Default::default()
    };
    assert_eq!(
        decode_with_limits(&words, l).unwrap()[0].instructions.len(),
        3
    );
    assert!(decode_with_limits(&words, DecodeLimits { operations: 2, ..l }).is_err());
    assert!(decode_with_limits(&words, DecodeLimits { operations: 9, ..l }).is_err());
}

#[test]
fn multi_branch_slots_cannot_be_enabled_by_a_profile() {
    use strata64::v1::{
        decode::{DecodeLimits, decode_with_limits},
        profile::MachineProfile,
    };
    let mut j = parse_json(MachineProfile::reference().bytes()).unwrap();
    if let Json::Object(ref mut m) = j {
        m.insert(
            "slots".into(),
            Json::Array([2, 2, 1, 1, 2].into_iter().map(Json::Number).collect()),
        );
    }
    assert!(MachineProfile::parse(&j.canonical()).is_err());
    assert!(
        decode_with_limits(
            &[],
            DecodeLimits {
                slots: [2, 2, 1, 1, 2],
                ..Default::default()
            }
        )
        .is_err()
    );
}
