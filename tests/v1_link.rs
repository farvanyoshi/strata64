#[path = "support/v1_image.rs"]
mod fixture;

use std::collections::BTreeSet;
use strata64::v1::{
    assembly::assemble_object,
    deployment::ProofInputs,
    image::InspectedImage,
    image_writer::{ImageSpec, SegmentContents},
    object::{
        LinkMember, ObjectFile, ObjectSection, Relocation, RelocationKind, Symbol, link_verified,
        relocate,
    },
    profile::MachineProfile,
};

#[test]
fn final_link_derives_control_and_data_and_verifies_exact_bytes() {
    let profile = MachineProfile::reference();
    let metadata = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let left = assemble_object(
        "{br.call @callee}\n{halt 0,0,0}",
        &BTreeSet::new(),
        false,
        &profile,
    )
    .unwrap();
    let right = assemble_object(
        "callee:\n{br.ret 0,0,0}",
        &BTreeSet::from(["callee".into()]),
        false,
        &profile,
    )
    .unwrap();
    let left = ObjectFile::parse(&left.encode(&profile).unwrap(), &profile).unwrap();
    let data = ObjectFile::new(
        vec![ObjectSection {
            contents: SegmentContents::Data {
                initialized: vec![0; 12],
                memory_size: 32,
                writable: false,
            },
            supervisor: false,
        }],
        vec![Symbol {
            name: "data".into(),
            section: 0,
            offset: 16,
            exported: false,
        }],
        vec![
            Relocation {
                section: 0,
                offset: 0,
                kind: RelocationKind::Abs64,
                symbol: "callee".into(),
                addend: 0,
            },
            Relocation {
                section: 0,
                offset: 8,
                kind: RelocationKind::Abs32,
                symbol: "data".into(),
                addend: -1,
            },
        ],
        &profile,
    )
    .unwrap();
    let spec = ImageSpec {
        entry: 0,
        core: None,
        segments: &[],
        handlers: &[],
        overlays: &[],
        deployment: metadata.deployment(),
        proofs: metadata.proof_inputs(),
    };
    let members = [
        LinkMember {
            object: &left,
            bases: &[0],
        },
        LinkMember {
            object: &right,
            bases: &[32],
        },
        LinkMember {
            object: &data,
            bases: &[128],
        },
    ];
    let (elf, verified) = link_verified(&members, &spec, &profile, &Default::default()).unwrap();
    assert_eq!(
        elf,
        link_verified(&members, &spec, &profile, &Default::default())
            .unwrap()
            .0
    );
    let parsed = InspectedImage::parse(&elf, &profile).unwrap();
    assert_eq!(verified.images()[0].image().digest(), parsed.digest());
    assert_eq!(parsed.structure().control().calls, BTreeSet::from([32]));
    assert_eq!(parsed.structure().control().returns, BTreeSet::from([1]));
    let data = &parsed.regions()[2];
    assert!(!data.writable);
    assert_eq!(data.bytes[..8], 32u64.to_le_bytes());
    assert_eq!(data.bytes[8..12], 143u32.to_le_bytes());
    assert_eq!(data.bytes[12..], [0; 20]);
}

#[test]
fn relative_link_checks_displacement_from_full_bundle_and_refuses_forged_sites() {
    let p = MachineProfile::reference();
    let mut object = assemble_object(
        "{movi 1,0,1; bprep 2,@target}\n{chk.s 1,@target}\n{br @target}\ntarget:\n{halt 0,0,0}",
        &BTreeSet::new(),
        false,
        &p,
    )
    .unwrap();
    let linked = relocate(
        &[LinkMember {
            object: &object,
            bases: &[44],
        }],
        &p,
    )
    .unwrap();
    let SegmentContents::Code(words) = &linked[0].contents else {
        panic!()
    };
    let bundles = strata64::v1::decode(words).unwrap();
    for b in &bundles[..3] {
        assert_eq!(
            b.instructions.last().unwrap().target(b.end).unwrap(),
            bundles[3].pc
        );
    }
    object.relocations[0].offset += 4; // Extension, not the owner.
    assert!(
        relocate(
            &[LinkMember {
                object: &object,
                bases: &[44]
            }],
            &p
        )
        .unwrap_err()
        .contains("at an instruction")
    );
    object.relocations[0].offset -= 4;
    object.relocations[0].kind = RelocationKind::Branch18;
    assert!(object.encode(&p).unwrap_err().contains("wrong opcode"));
}

#[test]
fn linker_rejects_an_unsafe_final_schedule() {
    let profile = MachineProfile::reference();
    let meta = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    let object = assemble_object(
        "{mul 8,0,0}\n{mov 9,8,0}\n{halt 0,0,0}",
        &BTreeSet::new(),
        false,
        &profile,
    )
    .unwrap();
    let proofs = ProofInputs::parse(b"[]", &profile).unwrap();
    let spec = ImageSpec {
        entry: 0,
        core: None,
        segments: &[],
        handlers: &[],
        overlays: &[],
        deployment: meta.deployment(),
        proofs: &proofs,
    };
    let result = link_verified(
        &[LinkMember {
            object: &object,
            bases: &[0],
        }],
        &spec,
        &profile,
        &Default::default(),
    );
    assert!(result.unwrap_err().contains("readiness"));
}

#[test]
fn object_and_link_cli_emit_a_verifiable_strata04_image() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("strata-v1-link-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let meta = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    fs::write(dir.join("deployment.json"), meta.deployment().bytes()).unwrap();
    fs::write(dir.join("entry.s"), "{br @stop}").unwrap();
    fs::write(dir.join("stop.s"), "stop:\n{halt 0,0,0}").unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_strata"))
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    run(&["object-v1", "entry.s", "entry.obj"]);
    run(&["object-v1", "stop.s", "stop.obj", "stop"]);
    run(&[
        "link-v1",
        "program.elf",
        "deployment.json",
        "0",
        "entry.obj",
        "0",
        "stop.obj",
        "16",
    ]);
    let result = run(&["interpret-v1", "program.elf", "--max-cycles", "5"]);
    let result = String::from_utf8(result).unwrap();
    assert!(result.contains("halted at PC 16 after 2 issues"));
    assert!(result.contains("5 core cycles including startup"));
    let summary = run(&["verify-v1", "program.elf"]);
    assert!(
        strata64::v1::metadata::parse_json(&summary)
            .unwrap()
            .get("verified")
            .unwrap()
            .boolean()
            .unwrap()
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn simulate_v1_cli_requires_approval_and_reports_halt_fault_and_budget() {
    use std::{fs, process::Command};
    use strata64::v1::{assembly::assemble, image_writer::ImageSegment};
    let dir = std::env::temp_dir().join(format!("strata-v1-cycle-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let profile = MachineProfile::reference();
    let meta = fixture::state_model_image("{halt 0,0,0}", 0, false, 5);
    for (name, source) in [
        ("normal", "{movi 8,0,23}\n{halt 0,0,0}"),
        ("fault", "{trap 0,0,0}"),
        ("early", "{ld.lsd 8,0,0}\n{mov 9,8,0}\n{halt 0,0,0}"),
    ] {
        let image = ImageSpec {
            entry: 0,
            core: None,
            segments: &[ImageSegment {
                id: 0,
                base: 0,
                supervisor: false,
                contents: SegmentContents::Code(assemble(source, profile.bundle_limits()).unwrap()),
            }],
            handlers: &[],
            overlays: &[],
            deployment: meta.deployment(),
            proofs: meta.proof_inputs(),
        }
        .emit(&profile)
        .unwrap();
        fs::write(dir.join(format!("{name}.elf")), image).unwrap();
    }
    fs::write(dir.join("malformed.elf"), b"\x7fELF").unwrap();
    let run = |file, options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_strata"))
            .args(["simulate-v1", file])
            .args(options)
            .current_dir(&dir)
            .output()
            .unwrap()
    };
    let halt = run("normal.elf", &[]);
    assert!(halt.status.success(), "{halt:?}");
    let stdout = String::from_utf8(halt.stdout).unwrap();
    assert!(stdout.contains("halted at PC 1 after 2 issues, r8=23"));
    assert!(stdout.contains("3 core cycles including startup"));
    for (file, flags, diagnostic) in [
        (
            "normal.elf",
            ["--max-cycles", "2"].as_slice(),
            "V1 cycle host stop: CycleBudget",
        ),
        (
            "normal.elf",
            ["--max-cycles", "bad"].as_slice(),
            "invalid V1 cycle budget",
        ),
        (
            "fault.elf",
            [].as_slice(),
            "V1 cycle architectural fault Trap at core 0 context 0 PC 0 cycle 1",
        ),
        ("malformed.elf", [].as_slice(), "ELF"),
        ("early.elf", [].as_slice(), "readiness"),
    ] {
        let output = run(file, flags);
        assert!(
            !output.status.success() && output.stdout.is_empty(),
            "{output:?}"
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn relocations_preserve_field_endpoints_and_reject_first_overflow() {
    let p = MachineProfile::reference();
    let dst = assemble_object(
        "first:\n{halt 0,0,0}\nsecond:\n{halt 0,0,0}",
        &BTreeSet::from(["first".into(), "second".into()]),
        false,
        &p,
    )
    .unwrap();
    for (text, bits, end) in [
        ("{addi 8,0,1; br @first}", 18, 2u64),
        ("{br.call @first}", 18, 1),
        ("{chk.a 9,@first}", 12, 1),
        ("{addi 8,0,1; bprep 3,@first}", 40, 3),
    ] {
        let src = assemble_object(text, &BTreeSet::new(), false, &p).unwrap();
        // Exercise the relocation fields in isolation from instruction-store
        // placement. A verified link additionally checks the profile's bounds.
        let base = 1u64 << 40;
        let limit = 1i64 << (bits - 1);
        for (disp, valid) in [
            (-limit - 1, false),
            (-limit, true),
            (limit - 1, true),
            (limit, false),
        ] {
            let result = relocate(
                &[
                    LinkMember {
                        object: &src,
                        bases: &[base],
                    },
                    LinkMember {
                        object: &dst,
                        bases: &[(base + end).checked_add_signed(disp).unwrap()],
                    },
                ],
                &p,
            );
            if valid {
                let linked = result.unwrap();
                let SegmentContents::Code(words) = &linked[0].contents else {
                    panic!()
                };
                let bundles = strata64::v1::decode(words).unwrap();
                let instruction = bundles[0].instructions.last().unwrap();
                assert_eq!(instruction.immediate(), Some(disp));
                if bits == 40 {
                    assert_eq!(instruction.rd, 3);
                }
                if bits == 12 {
                    assert_eq!(instruction.rd, 9);
                }
            } else {
                assert!(result.unwrap_err().contains(&format!("signed{bits}")));
            }
        }
    }

    for (kind, width, end) in [
        (RelocationKind::Abs32, 4, u64::from(u32::MAX)),
        (RelocationKind::Abs64, 8, u64::MAX),
    ] {
        let src = ObjectFile::new(
            vec![ObjectSection {
                contents: SegmentContents::Data {
                    initialized: vec![0; width],
                    memory_size: width,
                    writable: false,
                },
                supervisor: false,
            }],
            vec![],
            vec![Relocation {
                section: 0,
                offset: 0,
                kind,
                symbol: "first".into(),
                addend: 0,
            }],
            &p,
        )
        .unwrap();
        let linked = relocate(
            &[
                LinkMember {
                    object: &src,
                    bases: &[0],
                },
                LinkMember {
                    object: &dst,
                    bases: &[end],
                },
            ],
            &p,
        )
        .unwrap();
        let SegmentContents::Data { initialized, .. } = &linked[0].contents else {
            panic!()
        };
        assert_eq!(initialized, &end.to_le_bytes()[..width]);
        let mut next = src;
        next.relocations[0].symbol = "second".into();
        let error = relocate(
            &[
                LinkMember {
                    object: &next,
                    bases: &[0],
                },
                LinkMember {
                    object: &dst,
                    bases: &[end],
                },
            ],
            &p,
        )
        .unwrap_err();
        assert!(error.contains("overflow"), "{error}");
    }
}
