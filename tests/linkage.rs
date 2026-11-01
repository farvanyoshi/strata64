use strata64::{
    asm, elf,
    interpreter::{Interpreter, Options},
    linker,
    object::{Object, RelocationKind},
    profile::Profile,
    sim::{Config, Machine},
};
fn obj(s: &str) -> Object {
    asm::assemble_object(s, Profile::ScalarCoreTest).unwrap()
}
#[test]
fn relocatable_roundtrip_and_cross_object_execution() {
    let first =
        obj(".global start\n.extern work\nstart: { movi r8 = 7 ; movi r9 = 6 }\n{ br work }");
    let second = obj(".global work\nwork: { mul r8 = r8, r9 }\n{ nop.n 2 }\n{ halt }");
    let bytes = first.pack().unwrap();
    assert_eq!(&bytes[16..20], &[1, 0, 0x64, 0xff]);
    assert_eq!(Object::unpack(&bytes).unwrap(), first);
    assert_eq!(first.relocations[0].kind, RelocationKind::Branch18);
    let linked = linker::link(&[first, second], None).unwrap();
    let file = elf::pack_for(&linked.words, linked.profile);
    assert_eq!(elf::inspect(&file).unwrap().0, linked.words);
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.run(&linked.words).unwrap();
    i.run(&linked.words).unwrap();
    assert_eq!(m.r[8], 42);
    assert_eq!(m.r, i.r);
    assert_eq!(m.cycle, i.cycle);
    assert!(
        linked
            .map(&["start.o".into(), "work.o".into()])
            .contains("global\t1\twork")
    );
}
#[test]
fn bundle_end_is_relocation_base_including_extensions() {
    let a = obj(".extern next\n{ movi r9 = 123456 ; br next }\n{ halt }");
    assert_eq!(a.relocations[0].at, 2);
    let b = obj(".global next\nnext: { movi r8 = 19 }\n{ halt }");
    let linked = linker::link(&[a, b], None).unwrap();
    let bundles = strata64::isa::decode(&linked.words).unwrap();
    assert_eq!(bundles[0].end, 3);
    assert_eq!(bundles[0].insts[1].imm, 1);
    let mut m = Machine::new(Config::default());
    m.run(&linked.words).unwrap();
    assert_eq!((m.r[8], m.r[9]), (19, 123456));
}
#[test]
fn local_names_are_scoped_and_entry_has_explicit_stub() {
    let a = obj(".global start\n.extern finish\nstart: { br same }\nsame: { br finish }");
    let b = obj(".global finish\nfinish: { br same }\nsame: { movi r8 = 23 }\n{ halt }");
    let linked = linker::link(&[b, a], Some("start")).unwrap();
    assert_eq!(linked.bases[0], 1);
    let mut m = Machine::new(Config::default());
    m.run(&linked.words).unwrap();
    assert_eq!(m.r[8], 23);
    assert!(
        linker::link(&[obj("local: { halt }")], Some("local"))
            .unwrap_err()
            .contains("global")
    );
}
#[test]
fn final_verification_checks_cross_object_hazards_and_resources() {
    let load = obj("{ ld.lsd r8 = [r0] }");
    let consumer = obj("{ add r9 = r8, r0 }\n{ halt }");
    assert!(
        linker::link(&[load.clone(), consumer], None)
            .unwrap_err()
            .contains("read before ready")
    );
    let padded = obj("{ nop.n 2 }\n{ add r9 = r8, r0 }\n{ halt }");
    linker::link(&[load, padded], None).unwrap();
    let pending = asm::assemble_object("{ ldg.async t0 = [r0] }", Profile::Reference).unwrap();
    let halt = asm::assemble_object("{ halt }", Profile::Reference).unwrap();
    assert!(
        linker::link(&[pending, halt], None)
            .unwrap_err()
            .contains("closed resources")
    );
}
#[test]
fn imports_duplicates_profiles_and_capacity_are_strict() {
    let import = obj(".extern missing\n{ br missing }");
    assert!(
        linker::link(&[import], None)
            .unwrap_err()
            .contains("unresolved")
    );
    let a = obj(".global x\nx: { halt }");
    assert!(
        linker::link(&[a.clone(), a.clone()], None)
            .unwrap_err()
            .contains("duplicate global")
    );
    let mut other = a.clone();
    other.profile = Profile::ScalarCore;
    assert!(
        linker::link(&[a, other], None)
            .unwrap_err()
            .contains("profile")
    );
    let full = obj(&("{ nop.n 1 }\n".repeat(1023) + "{ halt }"));
    assert!(
        linker::link(&[full, obj("{ halt }")], None)
            .unwrap_err()
            .contains("capacity")
    );
    for s in [
        ".global absent\n{ halt }",
        ".extern x\nx: { halt }",
        "{ br absent }",
        ".data x\n{ halt }",
        ".global illegal-name\n{ halt }",
    ] {
        assert!(
            asm::assemble_object(s, Profile::ScalarCoreTest).is_err(),
            "{s}"
        );
    }
}
#[test]
fn addends_and_numeric_labels_preserve_target_rules() {
    let a = obj(".extern next\n{ br next+1 }");
    let b = obj(".global next\nnext: { halt }\n{ movi r8 = 47 }\n{ halt }");
    let linked = linker::link(&[a, b], None).unwrap();
    let mut m = Machine::new(Config::default());
    m.run(&linked.words).unwrap();
    assert_eq!(m.r[8], 47);
    let a = obj(".extern next\n{ br next+1 }");
    let b = obj(".global next\nnext: { movi r8 = 123456 }\n{ halt }");
    assert!(
        linker::link(&[a, b], None)
            .unwrap_err()
            .contains("bundle target")
    );
    assert!(
        asm::assemble_object(
            "{ br 1 }\n{ movi r8 = 123456 }\n{ halt }",
            Profile::ScalarCoreTest
        )
        .is_err()
    );
    assert!(asm::assemble_object("{ halt }\nend:", Profile::ScalarCoreTest).is_err());
    let numeric = obj("{ br 17 }\n17: { halt }");
    assert_eq!(numeric.relocations[0].symbol, "17");
    linker::link(&[numeric], None).unwrap();
    // The optional linker's entry branch is itself an executable bundle. An
    // explicit symbol/addend may target it; it need not belong to input text.
    let loop_to_stub = obj(".global start\nstart: { br start-1 }");
    let linked = linker::link(&[loop_to_stub], Some("start")).unwrap();
    assert_eq!(
        strata64::isa::decode(&linked.words).unwrap()[1].insts[0].imm,
        -2
    );
}
#[test]
fn check_relocation_signed_boundaries_are_checked() {
    for (gap, passes) in [(2047, true), (2048, false)] {
        let a = asm::assemble_object(".extern far\n{ chk.s r8, far }", Profile::Reference).unwrap();
        let b = asm::assemble_object(
            &("{ nop.n 1 }\n".repeat(gap) + ".global far\nfar: { halt }"),
            Profile::Reference,
        )
        .unwrap();
        assert_eq!(a.relocations[0].kind, RelocationKind::Check12);
        assert_eq!(linker::link(&[a, b], None).is_ok(), passes);
    }
    for (gap, passes) in [(2046, true), (2047, false)] {
        let s = ".global far\nfar: { halt }\n".to_owned()
            + &"{ nop.n 1 }\n".repeat(gap)
            + "{ chk.a r8, far }\n{ halt }";
        let a = asm::assemble_object(&s, Profile::Reference).unwrap();
        assert_eq!(linker::link(&[a], None).is_ok(), passes);
    }
}
#[test]
fn invalid_relocation_sites_and_unsupported_features_are_rejected() {
    let mut a = obj("here: { movi r9 = 123456 ; br here }");
    a.relocations[0].at = 1;
    assert!(a.validate().unwrap_err().contains("instruction"));
    a.relocations[0].at = 0;
    assert!(a.validate().unwrap_err().contains("opcode"));
    assert!(
        asm::assemble_object("{ halt }\n{ clmul r8 = r0, r0 }", Profile::ScalarCoreTest)
            .unwrap_err()
            .contains("unsupported")
    );
    assert!(
        asm::assemble_object("{ movi r8 = 1 ; movi r8 = 2 }", Profile::ScalarCoreTest)
            .unwrap_err()
            .contains("overlapping")
    );
}
#[test]
fn object_reader_rejects_corrupt_headers_tables_and_metadata() {
    let a = obj(".global start\n.extern work\nstart: { movi r8 = 123456 ; br work }");
    let original = a.pack().unwrap();
    let shoff = u64::from_le_bytes(original[40..48].try_into().unwrap()) as usize;
    let offset = |n: usize| {
        u64::from_le_bytes(
            original[shoff + n * 64 + 24..shoff + n * 64 + 32]
                .try_into()
                .unwrap(),
        ) as usize
    };
    for at in [
        7,
        16,
        18,
        20,
        24,
        32,
        40,
        52,
        58,
        60,
        62,
        shoff,
        shoff + 64 + 4,
        shoff + 64 + 8,
        offset(2),
        offset(2) + 24 + 5,
        offset(2) + 24 + 8,
        offset(4),
        offset(4) + 8,
        offset(4) + 16,
        offset(5),
        offset(5) + 8,
        offset(5) + 16,
        offset(5) + 24,
        offset(5) + 32,
    ] {
        let mut bad = original.clone();
        bad[at] ^= 1;
        assert!(Object::unpack(&bad).is_err(), "offset {at}");
    }
    for n in 0..original.len() {
        assert!(Object::unpack(&original[..n]).is_err(), "length {n}");
    }
    let mut bad = original.clone();
    bad.extend([0]);
    assert!(Object::unpack(&bad).is_err());
}
#[test]
fn arbitrary_object_inputs_never_panic() {
    let original = obj(".extern next\n{ br next }").pack().unwrap();
    let mut seed = 0x8675_309au64;
    for _ in 0..2000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let mut bytes = original.clone();
        let at = seed as usize % bytes.len();
        bytes[at] ^= ((seed >> 32) as u8) | 1;
        let _ = Object::unpack(&bytes);
    }
}
