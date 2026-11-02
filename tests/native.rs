use strata64::{
    asm, elf,
    interpreter::{Interpreter, Options},
    isa, linker,
    object::{Object, RelocationKind},
    profile::Profile,
    program::{ControlFlowMetadata, VerifiedProgram},
    sim::{Config, Machine},
    verify,
};
fn words(src: &str) -> Vec<u32> {
    asm::assemble(src).unwrap()
}
const SIMPLE: &str =
    "{ br.call b0 = leaf }\n{ halt }\nleaf: { bget r1 = b0 }\n{ movi r8 = 42 }\n{ br.ret b0 }";
#[test]
fn native_codec_register_limits_and_reserved_bits() {
    let code =
        words("{ bget r63 = b7 ; bset b6 = r62 }\n{ br.call b0 = f }\n{ halt }\nf: { br.ret b0 }");
    assert_eq!(words(&asm::disassemble(&code).unwrap()), code);
    for source in [
        "{ bget r1 = b8 }",
        "{ bset b8 = r1 }",
        "{ br.call b1 = f }\nf: { halt }",
        "{ br.ret b1 }",
        "{ (p2) br.ret b0 }",
        "{ (p3) br.call b0 = f }\nf: { halt }",
    ] {
        assert!(asm::assemble(source).is_err(), "{source}");
    }
    for (name, bits) in [
        ("bget", 1),
        ("bget", 8 << 6),
        ("bset", 8 << 12),
        ("bset", 1),
        ("br.ret", 1),
        ("br.ret", 1 << 24),
    ] {
        let mut bad = isa::Inst::new(name).unwrap().encode().unwrap();
        bad[0] |= bits | 1 << 31;
        assert!(isa::decode(&bad).is_err(), "{name} {bits:x}");
    }
    assert!(verify::verify(&words("{ bset b1 = r0 ; bset b1 = r2 }\n{ halt }")).is_err());
}
#[test]
fn native_models_and_verified_program() {
    let code = words(SIMPLE);
    let p = VerifiedProgram::new(&code, Profile::ScalarCoreTest).unwrap();
    assert_eq!(
        p.control().call_targets.iter().copied().collect::<Vec<_>>(),
        vec![2]
    );
    assert_eq!(
        p.control()
            .continuations
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![1]
    );
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.run_program(&p).unwrap();
    i.run_program(&p).unwrap();
    assert_eq!(m.r, i.r);
    assert_eq!(m.b, i.b);
    assert_eq!(m.cycle, i.cycle);
    assert_eq!(m.r[8], 42);
    assert_eq!(m.b[0], 1);
    assert_eq!(m.cycle, 9);
    assert!(m.trace.iter().any(|t| t.writes.contains(&(64, 1, false))));
    let snapshot =
        words("{ movi r1 = 9 }\n{ bset b7 = r1 }\n{ bget r8 = b7 ; bset b7 = r0 }\n{ halt }");
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.run(&snapshot).unwrap();
    i.run(&snapshot).unwrap();
    assert_eq!(m.r[8], 9);
    assert_eq!(m.b[7], 0);
    assert_eq!(m.r, i.r);
    assert_eq!(m.b, i.b);
    let clear =
        words("{ movi r1 = -8 }\n{ ld.s r8 = [r1] }\n{ nop.n 2 }\n{ bget r8 = b7 }\n{ halt }");
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.run(&clear).unwrap();
    i.run(&clear).unwrap();
    assert!(!m.poison[8]);
    assert_eq!(m.poison, i.poison);
}
#[test]
fn quiet_points_cover_writes_resources_and_ordinary_incoming_edges() {
    for prefix in [
        "{ ld.lsd r2 = [r0] }",
        "{ mulhs r2 = r0, r0 }\n{ nop.n 2 }",
        "{ ldg.async t0 = [r0] }",
        "{ st.s [r0] = r0 }",
    ] {
        let code = words(&(prefix.to_owned() + "\n" + SIMPLE));
        assert!(verify::verify(&code).unwrap_err().contains("quiet"));
    }
    let code = words(
        "{ br entry }\n{ br.call b0 = leaf }\nresume: { halt }\nentry: { ld.lsd r2 = [r0] }\n{ br resume }\nleaf: { br.ret b0 }",
    );
    assert!(verify::verify(&code).unwrap_err().contains("quiet"));
    assert!(
        verify::verify(&words(
            "{ br.call b0 = f ; movi r8 = 1 }\n{ halt }\nf: { br.ret b0 }"
        ))
        .is_err()
    );
    assert!(verify::verify(&words("{ br.ret b0 }")).is_err());
    assert!(verify::verify(&words("{ br.call b0 = 0 }")).is_err());
    let prefix = "{ mulhu r1 = r0, r0 ; mulhs r2 = r0, r0 }\n{ ld.lsd r3 = [r0] ; ld.lsd r4 = [r0] ; mul r5 = r0, r0 ; mul r6 = r0, r0 }\n{ hmix r7 = r0, r0 }\n";
    let allowed = words(&(prefix.to_owned() + "{ bset b1 = r0 }\n{ nop.n 4 }\n{ halt }"));
    verify::verify(&allowed).unwrap();
    let conflict =
        words(&(prefix.to_owned() + "{ bset b1 = r0 ; bset b2 = r0 }\n{ nop.n 4 }\n{ halt }"));
    assert!(verify::verify(&conflict).unwrap_err().contains("writeback"));
}
#[test]
fn native_container_and_call_relocation_tampering() {
    let obj = asm::assemble_object(SIMPLE, Profile::ScalarCoreTest).unwrap();
    assert_eq!(obj.relocations[0].kind, RelocationKind::Call18);
    let obj = Object::unpack(&obj.pack().unwrap()).unwrap();
    let linked = linker::link(&[obj], None).unwrap();
    let file = elf::pack_for(&linked.words, linked.profile);
    assert_eq!(&file[120..128], b"STRATA02");
    let p = elf::load(&file).unwrap();
    assert_eq!(p.words(), linked.words);
    for at in [120, 152, 160, 168, 176, 180, 184, 4095] {
        let mut bad = file.clone();
        bad[at] ^= 1;
        assert!(elf::load(&bad).is_err(), "{at}");
    }
    let mut missing = file.clone();
    missing[120..128].copy_from_slice(b"STRATA01");
    missing[152..4096].fill(0);
    assert!(elf::load(&missing).is_err());
    let meta = ControlFlowMetadata::derive(&isa::decode(&linked.words).unwrap()).unwrap();
    let bitmap = meta.bitmap(1024);
    assert_eq!(bitmap.len(), 32);
    assert_eq!(bitmap[0], 2);
    assert!(bitmap[1..].iter().all(|b| *b == 0));
    let caller = asm::assemble_object(
        ".global start\n.extern leaf\nstart: { br.call b0 = leaf }\n{ halt }",
        Profile::ScalarCoreTest,
    )
    .unwrap();
    let callee = asm::assemble_object(
        ".global leaf\nleaf: { movi r8 = 42 }\n{ br.ret b0 }",
        Profile::ScalarCoreTest,
    )
    .unwrap();
    let shifted = linker::link(&[callee, caller], Some("start")).unwrap();
    let loaded = elf::load(&elf::pack_for(&shifted.words, shifted.profile)).unwrap();
    let mut m = Machine::new(Config::default());
    m.run_program(&loaded).unwrap();
    assert_eq!(m.r[8], 42);
    assert_eq!(
        loaded
            .control()
            .continuations
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        vec![5]
    );
    let plain = elf::pack(&words("{ halt }"));
    assert_eq!(&plain[120..128], b"STRATA01");
}
#[test]
fn invalid_return_preserves_context_and_host_can_repair_branch_register() {
    let code = words(
        "{ br.call b0 = leaf }\n{ halt }\nleaf: { movi r1 = 91 }\n{ bset b7 = r1 ; bset b0 = r0 }\n{ movi r8 = 42 }\n{ br.ret b0 }",
    );
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    assert!(m.run(&code).is_err());
    assert!(i.run(&code).is_err());
    assert_eq!(m.fault, i.fault);
    assert_eq!(m.b, i.b);
    assert_eq!(
        m.fault.as_ref().unwrap().cause,
        strata64::fault::Cause::Fetch
    );
    assert_eq!(m.b[7], 91);
    m.service_fault(|m| m.repair_branch_register(0, 1).unwrap())
        .unwrap();
    i.service_fault(|i| i.repair_branch_register(0, 1).unwrap())
        .unwrap();
    m.resume(&code).unwrap();
    i.resume(&code).unwrap();
    assert_eq!(m.r, i.r);
    assert_eq!(m.b, i.b);
    assert_eq!(m.cycle, i.cycle);
    assert_eq!(m.r[8], 42);
}
#[test]
fn poisoned_branch_source_faults_atomically() {
    let code = words(
        "{ movi r2 = -8 }\n{ ld.s r1 = [r2] }\n{ nop.n 2 }\n{ movi r8 = 17 ; bset b0 = r1 }\n{ halt }",
    );
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    assert!(m.run(&code).is_err());
    assert!(i.run(&code).is_err());
    assert_eq!(m.fault, i.fault);
    assert_eq!(m.r[8], 0);
    assert_eq!(m.b, [0; 8]);
}
#[test]
fn all_legal_continuations_are_allowed_without_nesting_claim() {
    let code = words(
        "{ br.call b0 = f }\n{ halt }\n{ br.call b0 = f }\nother: { movi r8 = 77 }\n{ halt }\nf: { movi r1 = 3 }\n{ bset b0 = r1 }\n{ br.ret b0 }",
    );
    let mut m = Machine::new(Config::default());
    m.run(&code).unwrap();
    assert_eq!(m.r[8], 77);
}
#[test]
fn native_metadata_grows_beyond_the_old_header_page() {
    let mut src = "{ halt }\n".to_string();
    for _ in 0..1200 {
        src += "{ br.call b0 = leaf }\n{ nop.n 1 }\n";
    }
    src += "{ halt }\nleaf: { br.ret b0 }";
    let code = words(&src);
    let file = elf::pack(&code);
    let offset = u64::from_le_bytes(file[72..80].try_into().unwrap());
    assert!(offset > 4096);
    assert_eq!(elf::unpack(&file).unwrap(), code);
}
