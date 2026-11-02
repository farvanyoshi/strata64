use std::collections::BTreeMap;
use strata64::v1::{
    Instruction, Opcode,
    image::InspectedImage,
    metadata::{Json, hex, parse_json, sha256},
    profile::MachineProfile,
};
fn s(x: &str) -> Json {
    Json::String(x.into())
}
fn n(x: u64) -> Json {
    Json::Number(x)
}
fn a(x: Vec<Json>) -> Json {
    Json::Array(x)
}
fn o(x: Vec<(&str, Json)>) -> Json {
    Json::Object(
        x.into_iter()
            .map(|(k, v)| (k.into(), v))
            .collect::<BTreeMap<_, _>>(),
    )
}
fn put16(b: &mut [u8], at: usize, n: u16) {
    b[at..at + 2].copy_from_slice(&n.to_le_bytes());
}
fn put32(b: &mut [u8], at: usize, n: u32) {
    b[at..at + 4].copy_from_slice(&n.to_le_bytes());
}
fn put64(b: &mut [u8], at: usize, n: u64) {
    b[at..at + 8].copy_from_slice(&n.to_le_bytes());
}
fn fixture(code: &[u32], edit: impl FnOnce(&mut BTreeMap<String, Json>)) -> Vec<u8> {
    fixture_data(code, None, edit)
}
fn fixture_data(
    code: &[u32],
    data: Option<&[u8]>,
    edit: impl FnOnce(&mut BTreeMap<String, Json>),
) -> Vec<u8> {
    let profile = MachineProfile::reference();
    let payload: Vec<_> = code.iter().flat_map(|n| n.to_le_bytes()).collect();
    let proofs = b"[]";
    let deployment=parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap().canonical();
    let region = o(vec![
        ("id", n(0)),
        ("kind", s("code")),
        ("base", n(0)),
        ("bytes", n(payload.len() as u64)),
        ("sha256", s(&hex(&sha256(&payload)))),
        ("privilege", n(0)),
    ]);
    let mut regions = vec![region];
    if let Some(data) = data {
        let mut full = vec![0; 64];
        full[..data.len()].copy_from_slice(data);
        regions.push(o(vec![
            ("id", n(1)),
            ("kind", s("data")),
            ("base", n(128)),
            ("bytes", n(64)),
            ("sha256", s(&hex(&sha256(&full)))),
            ("privilege", n(0)),
        ]));
    }
    let mut m = if let Json::Object(m) = o(vec![
        ("architecture", s("strata64-v1")),
        ("abi", s("strata64-baremetal-v1")),
        ("profile_digest", s(&hex(&profile.hash()))),
        ("entry", n(0)),
        ("regions", a(regions)),
        ("calls", a(vec![])),
        ("returns", a(vec![])),
        ("preparations", a(vec![])),
        ("indirect_targets", a(vec![])),
        ("handlers", a(vec![])),
        ("proofs_digest", s(&hex(&sha256(proofs)))),
        ("deployment_digest", s(&hex(&sha256(&deployment)))),
        ("return_bitmap_digest", s(&hex(&sha256(&vec![0; 4096])))),
        ("overlays", a(vec![])),
    ]) {
        m
    } else {
        unreachable!()
    };
    edit(&mut m);
    let entry = m["entry"].number().unwrap();
    let manifest = Json::Object(m).canonical();
    let desc_len = 112 + manifest.len();
    let note_size = 24 + desc_len.next_multiple_of(4);
    let phnum = if data.is_some() { 3 } else { 2 };
    let note_at = 64 + 56 * phnum;
    let code_at = (note_at + note_size).next_multiple_of(4096);
    let data_at = (code_at + payload.len()).next_multiple_of(4096);
    let proofs_at = if let Some(data) = data {
        data_at + data.len()
    } else {
        code_at + payload.len()
    };
    let deployment_at = proofs_at + proofs.len();
    let strings_at = deployment_at + deployment.len();
    let mut strings = vec![0];
    let mut names = vec![];
    for name in [".strata.proofs", ".strata.deployment", ".shstrtab"] {
        names.push(strings.len() as u32);
        strings.extend(name.bytes());
        strings.push(0);
    }
    let shoff = (strings_at + strings.len()).next_multiple_of(8);
    let mut file = vec![0; shoff + 256];
    file[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    put16(&mut file, 16, 2);
    put16(&mut file, 18, 0xff64);
    put32(&mut file, 20, 1);
    put64(&mut file, 24, 0x8000000000000000 + entry * 4);
    put64(&mut file, 32, 64);
    put64(&mut file, 40, shoff as u64);
    put16(&mut file, 52, 64);
    put16(&mut file, 54, 56);
    put16(&mut file, 56, phnum as u16);
    put16(&mut file, 58, 64);
    put16(&mut file, 60, 4);
    put16(&mut file, 62, 3);
    for (ph, kind, flags, offset, addr, size, align) in [
        (64, 4, 4, note_at, 0, note_size, 4),
        (120, 1, 5, code_at, 0x8000000000000000, payload.len(), 4096),
    ] {
        put32(&mut file, ph, kind);
        put32(&mut file, ph + 4, flags);
        put64(&mut file, ph + 8, offset as u64);
        put64(&mut file, ph + 16, addr);
        put64(&mut file, ph + 24, addr);
        put64(&mut file, ph + 32, size as u64);
        put64(&mut file, ph + 40, size as u64);
        put64(&mut file, ph + 48, align);
    }
    if let Some(data) = data {
        let ph = 176;
        put32(&mut file, ph, 1);
        put32(&mut file, ph + 4, 6);
        put64(&mut file, ph + 8, data_at as u64);
        put64(&mut file, ph + 16, 128);
        put64(&mut file, ph + 24, 128);
        put64(&mut file, ph + 32, data.len() as u64);
        put64(&mut file, ph + 40, 64);
        put64(&mut file, ph + 48, 4096);
        file[data_at..data_at + data.len()].copy_from_slice(data);
    }
    put32(&mut file, note_at, 9);
    put32(&mut file, note_at + 4, desc_len as u32);
    put32(&mut file, note_at + 8, 1);
    file[note_at + 12..note_at + 21].copy_from_slice(b"STRATA64\0");
    let d = note_at + 24;
    file[d..d + 8].copy_from_slice(b"STRATA04");
    put32(&mut file, d + 8, 1);
    file[d + 16..d + 48].copy_from_slice(&strata64::v1::catalog::CATALOG_SHA256);
    file[d + 48..d + 80].copy_from_slice(&profile.hash());
    file[d + 80..d + 112].copy_from_slice(&sha256(&manifest));
    file[d + 112..d + 112 + manifest.len()].copy_from_slice(&manifest);
    file[code_at..code_at + payload.len()].copy_from_slice(&payload);
    file[proofs_at..proofs_at + proofs.len()].copy_from_slice(proofs);
    file[deployment_at..deployment_at + deployment.len()].copy_from_slice(&deployment);
    file[strings_at..strings_at + strings.len()].copy_from_slice(&strings);
    for (index, (offset, size, ty)) in [
        (proofs_at, proofs.len(), 1),
        (deployment_at, deployment.len(), 1),
        (strings_at, strings.len(), 3),
    ]
    .into_iter()
    .enumerate()
    {
        let h = shoff + (index + 1) * 64;
        put32(&mut file, h, names[index]);
        put32(&mut file, h + 4, ty);
        put64(&mut file, h + 24, offset as u64);
        put64(&mut file, h + 32, size as u64);
        put64(&mut file, h + 48, 1);
    }
    file
}
fn inst(op: Opcode, rd: u8, ra: u8, rb: u8) -> Vec<u32> {
    Instruction::new(op, 0, rd, ra, rb, vec![])
        .unwrap()
        .encode(true)
        .unwrap()
}
#[test]
fn inspect_v1_image_preserves_separate_unverified_type_and_legacy_identity() {
    let p = MachineProfile::reference();
    let code = inst(Opcode::Halt, 0, 0, 0);
    let bytes = fixture(&code, |_| {});
    let image = InspectedImage::parse(&bytes, &p).unwrap();
    assert_eq!(image.entry(), 0);
    assert_eq!(image.regions().len(), 1);
    assert!(image.regions()[0].executable);
    assert!(image.handlers().is_empty());
    assert!(image.overlays().is_empty());
    assert_eq!(image.deployment().entries().len(), 1);
    assert!(image.proof_inputs().inputs().is_empty());
    assert_eq!(image.structure().bundles().len(), 1);
    assert_eq!(image.digest(), sha256(&bytes));
    assert_eq!(image.profile_digest(), p.hash());
    assert!(strata64::elf::inspect(&bytes).is_err());
    assert!(InspectedImage::parse(&strata64::elf::pack(&code), &p).is_err());
}
#[test]
fn calls_and_bitmap_are_derived_independently() {
    let p = MachineProfile::reference();
    let code = [
        inst(Opcode::BrCall, 0, 0, 1),
        inst(Opcode::Halt, 0, 0, 0),
        inst(Opcode::BrRet, 0, 0, 0),
    ]
    .concat();
    let native = |m: &mut BTreeMap<String, Json>| {
        m.insert("calls".into(), a(vec![n(2)]));
        m.insert("returns".into(), a(vec![n(1)]));
        let mut bits = vec![0; 4096];
        bits[0] = 2;
        m.insert("return_bitmap_digest".into(), s(&hex(&sha256(&bits))));
    };
    let image = InspectedImage::parse(&fixture(&code, native), &p).unwrap();
    assert!(image.structure().control().returns.contains(&1));
    assert!(InspectedImage::parse(&fixture(&code, |_| {}), &p).is_err());
    assert!(
        InspectedImage::parse(
            &fixture(&code, |m| {
                native(m);
                m.insert("returns".into(), a(vec![n(1), n(2)]));
            }),
            &p
        )
        .is_err()
    );
    assert!(
        InspectedImage::parse(
            &fixture(&code, |m| {
                native(m);
                m.insert("return_bitmap_digest".into(), s(&"0".repeat(64)));
            }),
            &p
        )
        .is_err()
    );
}
#[test]
fn hashes_flags_tables_and_padding_are_checked() {
    let p = MachineProfile::reference();
    let bytes = fixture(&inst(Opcode::Halt, 0, 0, 0), |_| {});
    for offset in [
        7,
        48,
        64,
        68,
        151,
        176 + 12,
        200 + 16,
        200 + 48,
        200 + 80,
        4096,
        3000,
    ] {
        let mut bad = bytes.clone();
        bad[offset] ^= 1;
        assert!(
            InspectedImage::parse(&bad, &p).is_err(),
            "accepted mutation at{offset}"
        );
    }
    let mut bad = bytes.clone();
    put64(&mut bad, 32, u64::MAX);
    assert!(InspectedImage::parse(&bad, &p).is_err());
    let mut bad = bytes;
    put64(&mut bad, 128, 64);
    assert!(InspectedImage::parse(&bad, &p).is_err());
}
#[test]
fn manifest_claims_cannot_add_targets_or_change_identity() {
    let p = MachineProfile::reference();
    let code = inst(Opcode::Halt, 0, 0, 0);
    for (key, val) in [
        ("architecture", s("legacy")),
        ("abi", s("unknown")),
        ("extra", Json::Bool(true)),
        ("calls", a(vec![n(0)])),
        ("preparations", a(vec![n(0)])),
        ("entry", n(1)),
        ("proofs_digest", s(&"0".repeat(64))),
        ("profile_digest", s(&"0".repeat(64))),
    ] {
        let bytes = fixture(&code, |m| {
            m.insert(key.into(), val);
        });
        assert!(InspectedImage::parse(&bytes, &p).is_err(), "{key}");
    }
}
#[test]
fn truncated_and_mutated_images_never_panic() {
    let p = MachineProfile::reference();
    let file = fixture(&inst(Opcode::Halt, 0, 0, 0), |_| {});
    for length in 0..file.len() {
        assert!(InspectedImage::parse(&file[..length], &p).is_err());
    }
    let mut x = 0x9933ddcceeff2211u64;
    for _ in 0..4000 {
        let mut bytes = file.clone();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let at = x as usize % bytes.len();
        bytes[at] ^= (x >> 32) as u8 | 1;
        let _ = InspectedImage::parse(&bytes, &p);
    }
}

#[test]
fn data_bss_handlers_and_overlays_have_explicit_boundaries() {
    let p = MachineProfile::reference();
    let code = inst(Opcode::Halt, 0, 0, 0);
    for data in [vec![], vec![5, 6, 7]] {
        let image = InspectedImage::parse(&fixture_data(&code, Some(&data), |_| {}), &p).unwrap();
        let r = &image.regions()[1];
        assert!(!r.executable);
        assert!(r.writable);
        assert_eq!(r.base, 128);
        assert_eq!(r.bytes.len(), 64);
        assert_eq!(&r.bytes[..data.len()], data);
        assert!(r.bytes[data.len()..].iter().all(|n| *n == 0));
    }
    let code = [code.clone(), code.clone()].concat();
    let handler = |m: &mut BTreeMap<String, Json>| {
        m.insert(
            "handlers".into(),
            a(vec![o(vec![
                ("pc", n(1)),
                ("resume_contract_digest", s(&"0".repeat(64))),
            ])]),
        );
    };
    assert!(InspectedImage::parse(&fixture(&code, handler), &p).is_err());
    let image = InspectedImage::parse(
        &fixture(&code, |m| {
            handler(m);
            if let Json::Array(rs) = m.get_mut("regions").unwrap()
                && let Json::Object(r) = &mut rs[0]
            {
                r.insert("privilege".into(), n(1));
            }
        }),
        &p,
    )
    .unwrap();
    assert_eq!(image.handlers().len(), 1);
    let overlay = |m: &mut BTreeMap<String, Json>| {
        m.insert(
            "overlays".into(),
            a(vec![o(vec![
                ("region_id", n(0)),
                ("global_source", n(1 << 60)),
                ("byte_count", n(8)),
                ("sha256", s(&"0".repeat(64))),
                ("entry_targets", a(vec![n(0)])),
            ])]),
        );
    };
    let image = InspectedImage::parse(&fixture(&code, overlay), &p).unwrap();
    assert_eq!(image.overlays()[0].entry_targets.len(), 1);
    assert_eq!(image.structure().control().returns.len(), 0); // overlays grant no returns
}

#[test]
fn inspection_cli_never_reports_full_verification() {
    use std::{fs, process::Command};
    let path = std::env::temp_dir().join(format!("strata-v1-image-cli-{}.elf", std::process::id()));
    fs::write(&path, fixture(&inst(Opcode::Halt, 0, 0, 0), |_| {})).unwrap();
    let cmd = env!("CARGO_BIN_EXE_strata");
    let out = Command::new(cmd)
        .arg("inspect-v1")
        .arg(&path)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("full deployment approval pending"));
    assert!(
        !Command::new(cmd)
            .arg("verify")
            .arg(&path)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        !Command::new(cmd)
            .arg("run")
            .arg(&path)
            .output()
            .unwrap()
            .status
            .success()
    );
    fs::remove_file(&path).unwrap();
}

#[test]
fn cumulative_bss_and_full_permission_maps_cannot_exhaust_host_memory() {
    let base = MachineProfile::reference();
    let mut profile_json = parse_json(base.bytes()).unwrap();
    if let Json::Object(ref mut p) = profile_json {
        p.insert("local_store_bytes".into(), n(64 * 1024 * 1024));
        p.insert("instruction_store_bytes".into(), n(8 * 1024 * 1024 * 1024));
    }
    let p = MachineProfile::parse(&profile_json.canonical()).unwrap();
    let mut bad = fixture_data(&inst(Opcode::Halt, 0, 0, 0), Some(&[]), |_| {});
    // Two bounded individual segments still exceed the total materialization limit.
    put64(&mut bad, 120 + 40, 16 * 1024 * 1024);
    put64(&mut bad, 176 + 40, 16 * 1024 * 1024);
    assert!(
        InspectedImage::parse(&bad, &p)
            .unwrap_err()
            .contains("materialization")
    );
    assert!(
        strata64::v1::structure::ControlFlowMetadata::default()
            .return_bitmap((p.code_bytes() / 4) as usize)
            .is_err()
    );
}
