#![allow(dead_code)]
use std::collections::BTreeMap;
use strata64::v1::{
    image::InspectedImage,
    metadata::{Json, hex, parse_json, sha256},
    profile::MachineProfile,
};
pub fn s(x: &str) -> Json {
    Json::String(x.into())
}
pub fn n(x: u64) -> Json {
    Json::Number(x)
}
pub fn a(x: Vec<Json>) -> Json {
    Json::Array(x)
}
pub fn o(x: Vec<(&str, Json)>) -> Json {
    Json::Object(
        x.into_iter()
            .map(|(k, v)| (k.into(), v))
            .collect::<BTreeMap<_, _>>(),
    )
}
pub fn put16(b: &mut [u8], at: usize, n: u16) {
    b[at..at + 2].copy_from_slice(&n.to_le_bytes());
}
pub fn put32(b: &mut [u8], at: usize, n: u32) {
    b[at..at + 4].copy_from_slice(&n.to_le_bytes());
}
pub fn put64(b: &mut [u8], at: usize, n: u64) {
    b[at..at + 8].copy_from_slice(&n.to_le_bytes());
}
pub fn fixture(code: &[u32], edit: impl FnOnce(&mut BTreeMap<String, Json>)) -> Vec<u8> {
    fixture_data(code, None, edit)
}
pub fn fixture_data(
    code: &[u32],
    data: Option<&[u8]>,
    edit: impl FnOnce(&mut BTreeMap<String, Json>),
) -> Vec<u8> {
    let deployment=parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap().canonical();
    build(code, data, b"[]", Some(&deployment), edit)
}
pub fn build(
    code: &[u32],
    data: Option<&[u8]>,
    proofs: &[u8],
    deployment: Option<&[u8]>,
    edit: impl FnOnce(&mut BTreeMap<String, Json>),
) -> Vec<u8> {
    build_profile(
        code,
        data,
        proofs,
        deployment,
        &MachineProfile::reference(),
        edit,
    )
}
pub fn build_profile(
    code: &[u32],
    data: Option<&[u8]>,
    proofs: &[u8],
    deployment: Option<&[u8]>,
    profile: &MachineProfile,
    edit: impl FnOnce(&mut BTreeMap<String, Json>),
) -> Vec<u8> {
    let payload: Vec<_> = code.iter().flat_map(|n| n.to_le_bytes()).collect();
    let default_deployment=parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[600,600,600,600]}"#).unwrap().canonical();
    let deployment = deployment.unwrap_or(&default_deployment);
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
        ("deployment_digest", s(&hex(&sha256(deployment)))),
        (
            "return_bitmap_digest",
            s(&hex(&sha256(&vec![
                0;
                (profile.code_bytes() as usize / 4)
                    .div_ceil(32)
                    * 4
            ]))),
        ),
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
    file[deployment_at..deployment_at + deployment.len()].copy_from_slice(deployment);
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

pub fn analysis_image(
    code: &[u32],
    proofs: &[u8],
    deployment: Option<&[u8]>,
    profile: &MachineProfile,
) -> Vec<u8> {
    let d = deployment
        .map(|d| crate_deployment_roots(d, profile))
        .unwrap_or_else(|| vec![0]);
    let program =
        strata64::v1::structure::ProgramStructure::analyze(&[(0, code.to_vec())], &d, profile)
            .unwrap();
    let control = program.control();
    build_profile(code, None, proofs, deployment, profile, |m| {
        for (name, set) in [
            ("calls", &control.calls),
            ("returns", &control.returns),
            ("preparations", &control.preparations),
            ("indirect_targets", &control.indirect),
        ] {
            m.insert(name.into(), a(set.iter().map(|pc| n(*pc as u64)).collect()));
        }
        let bytes: Vec<_> = control
            .return_bitmap(profile.code_bytes() as usize / 4)
            .unwrap()
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        m.insert("return_bitmap_digest".into(), s(&hex(&sha256(&bytes))));
    })
}
fn crate_deployment_roots(bytes: &[u8], p: &MachineProfile) -> Vec<usize> {
    strata64::v1::deployment::Deployment::parse(bytes, p)
        .unwrap()
        .entries()
        .iter()
        .map(|e| e.pc)
        .collect()
}

pub fn state_model_image(source: &str, mode: u64, handler: bool, budget: u64) -> InspectedImage {
    state_model_image_with_owned(source, mode, handler, budget, false)
}
pub fn state_model_image_with_owned(
    source: &str,
    mode: u64,
    handler: bool,
    budget: u64,
    owned: bool,
) -> InspectedImage {
    let p = MachineProfile::reference();
    let mut words = strata64::v1::assembly::assemble(source, Default::default()).unwrap();
    let hp = if handler {
        let marker = source.split("handler:\n").next().unwrap();
        let offset = strata64::v1::assembly::assemble(marker, Default::default())
            .unwrap()
            .len();
        let i = strata64::v1::Instruction::new(
            strata64::v1::Opcode::Movi,
            0,
            1,
            0,
            (offset & 63) as u8,
            vec![
                ((offset >> 6) & 0xfffffff) as u32,
                ((offset >> 34) & 0xfffffff) as u32,
            ],
        )
        .unwrap();
        words[..3].copy_from_slice(&i.encode(true).unwrap());
        Some(offset)
    } else {
        None
    };
    let mut d=parse_json(br#"{"contexts":[{"core":0,"entry":0,"thread":0}],"mode":0,"ranges":[{"base":32768,"bytes":32768,"core":0,"kind":"stack","thread":0},{"base":0,"bytes":4096,"core":0,"kind":"arena","thread":0},{"base":520192,"bytes":4096,"core":0,"kind":"trap","thread":0}],"wait_budgets":[5,5,5,5]}"#).unwrap();
    if let Json::Object(m) = &mut d {
        m.insert("mode".into(), Json::Number(mode));
        if owned && let Json::Array(ranges) = m.get_mut("ranges").unwrap() {
            ranges.remove(1);
            ranges.push(o(vec![
                ("base", n(0)),
                ("bytes", n(16)),
                ("core", n(0)),
                ("kind", s("owned")),
                ("thread", n(0)),
            ]));
        }
        m.insert(
            "wait_budgets".into(),
            Json::Array(vec![Json::Number(budget); 4]),
        );
    }
    let roots: Vec<_> = std::iter::once(0).chain(hp).collect();
    let structure =
        strata64::v1::structure::ProgramStructure::analyze(&[(0, words.clone())], &roots, &p)
            .unwrap();
    let control = structure.control();
    let file = build_profile(&words, None, b"[]", Some(&d.canonical()), &p, |m| {
        for (name, set) in [
            ("calls", &control.calls),
            ("returns", &control.returns),
            ("preparations", &control.preparations),
            ("indirect_targets", &control.indirect),
        ] {
            m.insert(name.into(), a(set.iter().map(|pc| n(*pc as u64)).collect()));
        }
        let bitmap: Vec<_> = control
            .return_bitmap(p.code_bytes() as usize / 4)
            .unwrap()
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        m.insert("return_bitmap_digest".into(), s(&hex(&sha256(&bitmap))));
        if let Some(hp) = hp {
            m.insert(
                "handlers".into(),
                a(vec![o(vec![
                    ("pc", n(hp as u64)),
                    ("resume_contract_digest", s(&"00".repeat(32))),
                ])]),
            );
            if let Json::Array(regions) = m.get_mut("regions").unwrap()
                && let Json::Object(code) = &mut regions[0]
            {
                code.insert("privilege".into(), Json::Number(1));
            }
        }
    });
    InspectedImage::parse(&file, &p).unwrap()
}
