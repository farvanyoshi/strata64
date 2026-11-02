use strata64::v1::{
    Opcode,
    assembly::{assemble, disassemble},
    decode::{DecodeLimits, decode},
};
#[test]
fn symbols_use_whole_bundle_end_and_reserve_preparation_extension() {
    let source =
        "start:\n{ bprep 1,@target }\n{ add 5,3,4 ; br @target }\ntarget:\n{ halt 0,0,0 }\n";
    let w = assemble(source, DecodeLimits::default()).unwrap();
    let b = decode(&w).unwrap();
    assert_eq!(w.len(), 5);
    assert_eq!(b[0].instructions[0].opcode, Opcode::Bprep);
    assert_eq!(b[0].instructions[0].extensions.len(), 1);
    assert_eq!(b[0].instructions[0].target(b[0].end).unwrap(), 4);
    assert_eq!(b[1].instructions[1].target(b[1].end).unwrap(), 4);
    assert_eq!(
        assemble(
            &disassemble(&w, DecodeLimits::default()).unwrap(),
            DecodeLimits::default()
        )
        .unwrap(),
        w
    );
}
#[test]
fn check_call_loop_offsets_and_long_payloads_roundtrip() {
    let text = "top:\n{ movi 1,0,63 [0xfffffff,0xfffffff] }\n{ chk.s 1,@recover }\n{ br.call @recover }\n{ br.cloop @top }\nrecover:\n{ halt 0,0,0 }";
    let w = assemble(text, DecodeLimits::default()).unwrap();
    let b = decode(&w).unwrap();
    assert_eq!(b[0].instructions[0].immediate(), Some(-1));
    assert_eq!(b[1].instructions[0].target(b[1].end).unwrap(), 6);
    assert_eq!(b[2].instructions[0].target(b[2].end).unwrap(), 6);
    assert_eq!(b[3].instructions[0].target(b[3].end).unwrap(), 0);
    assert_eq!(
        assemble(
            &disassemble(&w, DecodeLimits::default()).unwrap(),
            DecodeLimits::default()
        )
        .unwrap(),
        w
    );
}
#[test]
fn malformed_symbolic_and_field_assembly_is_rejected() {
    for text in [
        "{}",
        "{ invented 0,0,0 }",
        "{ add 64,0,0 }",
        "{ add 1,2 }",
        "{ vfma 1,2,3 [] }",
        "{ add 1,2,3 [0] }",
        "{ br @absent }",
        "a:\na:\n{ halt 0,0,0 }",
        "{ br @end }\nend:",
        "{ bprep 1,@a [0] }\na:\n{ halt 0,0,0 }",
        "{ (p2) br.call @a }\na:\n{ halt 0,0,0 }",
        "{ br.cloop @later }\nlater:\n{ halt 0,0,0 }",
        "{ (x0) add 1,2,3 }",
        "{ (p16) add 1,2,3 }",
        "{ vadd 1,2,3 }",
        "{ br.reg @label }",
    ] {
        assert!(assemble(text, DecodeLimits::default()).is_err(), "{text}");
    }
}
#[test]
fn published_words_are_readable_and_exact() {
    let w = assemble("{ add 5,3,4 }", DecodeLimits::default()).unwrap();
    assert_eq!(w, [0x900050c4]);
    let w = assemble("{ (p3) vfma 8,1,2 ; br 0,0,0 }", DecodeLimits::default()).unwrap();
    assert_eq!(w[0], 0x23408042);
}

#[test]
fn fixture_cli_roundtrip_is_explicitly_unverified_and_preserves_failed_outputs() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("strata-v1-field-cli-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let source = dir.join("input.s");
    let fixture = dir.join("fixture.bin");
    let text = dir.join("roundtrip.s");
    let fixture2 = dir.join("roundtrip.bin");
    fs::write(&source, "{ add 5,3,4 }\n{ halt 0,0,0 }\n").unwrap();
    let cmd = env!("CARGO_BIN_EXE_strata");
    let out = Command::new(cmd)
        .arg("asm-v1")
        .arg(&source)
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("unverified"));
    let out = Command::new(cmd)
        .arg("dis-v1")
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(out.status.success());
    fs::write(&text, &out.stdout).unwrap();
    let out = Command::new(cmd)
        .arg("asm-v1")
        .arg(&text)
        .arg(&fixture2)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(fs::read(&fixture).unwrap(), fs::read(&fixture2).unwrap());
    assert!(
        !Command::new(cmd)
            .arg("run")
            .arg(&fixture)
            .output()
            .unwrap()
            .status
            .success()
    );
    fs::write(&source, "{ (p16) add 1,2,3 }").unwrap();
    let old = fs::read(&fixture).unwrap();
    assert!(
        !Command::new(cmd)
            .arg("asm-v1")
            .arg(&source)
            .arg(&fixture)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(fs::read(&fixture).unwrap(), old);
    let out = Command::new(cmd).arg("machine-v1").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("strata64-v1"));
    fs::remove_dir_all(&dir).unwrap();
}
