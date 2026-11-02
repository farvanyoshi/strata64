use strata64::{
    asm, elf,
    interpreter::{Interpreter, Options},
    isa,
    sim::{Config, Machine},
    verify,
};
fn check(src: &str) -> Machine {
    let code = asm::assemble(src).unwrap();
    assert_eq!(
        asm::assemble(&asm::disassemble(&code).unwrap()).unwrap(),
        code
    );
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.run(&code).unwrap();
    i.run(&code).unwrap();
    assert_eq!(m.r, i.r);
    assert_eq!(m.lc, i.lc);
    assert_eq!(m.cycle, i.cycle);
    assert_eq!(m.loop_snapshot(), i.loop_snapshot());
    assert_eq!(m.fetch, i.fetch);
    assert_eq!(elf::unpack(&elf::pack(&code)).unwrap(), code);
    m
}
#[test]
fn bottom_test_and_buffering() {
    for n in [0, 1, 2, 27] {
        let m = check(&format!(
            "{{ movi r1 = {n} }}\n{{ lc.set LC = r1 }}\nbody: {{ addi r8 = r8, 1 }}\n{{ br.cloop body }}\n{{ lc.get r9 = LC }}\n{{ halt }}"
        ));
        assert_eq!(m.r[8], n + 1);
        assert_eq!(m.r[9], 0);
        if n > 1 {
            assert!(m.fetch.loop_hits > 0);
        }
    }
}
#[test]
fn nested_save_restore() {
    let m = check(
        "{ movi r1 = 2 }\n{ lc.set LC = r1 }\nouter: { lc.get r5 = LC }\n{ lc.set LC = r1 }\ninner: { addi r8 = r8, 1 }\n{ br.cloop inner }\n{ lc.set LC = r5 }\n{ br.cloop outer }\n{ halt }",
    );
    assert_eq!(m.r[8], 9);
}
#[test]
fn counter_codec_and_hazards() {
    for source in [
        "{ lc.get r1 = XX }",
        "{ lc.set XX = r1 }",
        "{ (p2) lc.set LC = r0 }",
        "{ (p2) br.cloop -1 }",
    ] {
        assert!(asm::assemble(source).is_err());
    }
    for (name, bits) in [
        ("lc.get", 1),
        ("lc.get", 64),
        ("lc.set", 1),
        ("lc.set", 4096),
    ] {
        let mut w = isa::Inst::new(name).unwrap().encode().unwrap();
        w[0] |= bits | 1 << 31;
        assert!(isa::decode(&w).is_err());
    }
    let c = asm::assemble("{ lc.set LC = r0 }\n{ br.cloop 0 }\n{ halt }").unwrap();
    assert!(verify::verify(&c).is_err());
}
#[test]
fn poisoned_counter_cancels_bundle() {
    let c=asm::assemble("{ movi r1 = -8 }\n{ ld.s r2 = [r1] }\n{ nop.n 2 }\n{ movi r8 = 9 ; lc.set LC = r2 }\n{ halt }").unwrap();
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    assert!(m.run(&c).is_err());
    assert!(i.run(&c).is_err());
    assert_eq!(m.fault, i.fault);
    assert_eq!(m.r[8], 0);
    assert_eq!(m.lc, 0);
    assert_eq!(m.loop_snapshot(), Default::default());
    m.service_fault(|m| m.repair_counter(u64::MAX).unwrap())
        .unwrap();
    assert_eq!(m.lc, u64::MAX);
}

#[test]
fn counted_branch_relocations_and_native_metadata() {
    let p = strata64::profile::Profile::ScalarCoreTest;
    let o=asm::assemble_object(".global kernel\nkernel: { movi r1 = 3 }\n{ lc.set LC = r1 }\nbody: { addi r8 = r8, 1 }\n{ br.cloop body }\n{ halt }",p).unwrap();
    let o = strata64::object::Object::unpack(&o.pack().unwrap()).unwrap();
    let linked = strata64::linker::link(&[o], Some("kernel")).unwrap();
    let mut m = Machine::new(Config::default());
    m.run(&linked.words).unwrap();
    assert_eq!(m.r[8], 4);
    let bytes = elf::pack_for(&linked.words, p);
    assert!(bytes.windows(8).any(|w| w == b"STRATA03"));
    assert_eq!(elf::unpack(&bytes).unwrap(), linked.words);
}
