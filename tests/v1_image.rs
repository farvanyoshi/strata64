use std::collections::BTreeMap;
use strata64::v1::{
    Instruction, Opcode,
    image::InspectedImage,
    metadata::{Json, hex, parse_json, sha256},
    profile::MachineProfile,
};
#[path = "support/v1_image.rs"]
mod fixture_support;
use fixture_support::{a, fixture, fixture_data, n, o, put64, s};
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
        ("deployment_digest", s(&"0".repeat(64))),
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
    let summary = String::from_utf8_lossy(&out.stdout);
    assert!(summary.contains("integrity/structure inspected"));
    assert!(!summary.contains("approval_digest"));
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
