use strata64::{
    asm, elf,
    interpreter::{Interpreter, Options},
    isa, linker,
    object::{Object, RelocationKind},
    profile::Profile,
    sim::{Config, Machine},
};
fn check(source: &str) -> (Machine, Interpreter) {
    let code = asm::assemble(source).unwrap();
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.run(&code).unwrap();
    i.run(&code).unwrap();
    assert_eq!(m.r, i.r);
    assert_eq!(m.b, i.b);
    assert_eq!(m.cycle, i.cycle);
    assert_eq!(m.fetch, i.fetch);
    assert_eq!(m.prepared_snapshot(), i.prepared_snapshot());
    assert_eq!(
        m.trace
            .iter()
            .filter(|t| t.writes.is_empty())
            .map(|t| (t.cycle, t.pc))
            .collect::<Vec<_>>(),
        i.issues
    );
    (m, i)
}
#[test]
fn cycle_three_four_five_and_nop_aging() {
    for (age, cost) in [(1, 3), (3, 3), (4, 1), (5, 1)] {
        let wait = if age > 1 {
            format!("{{ nop.n {} }}\n", age - 1)
        } else {
            String::new()
        };
        let source = format!(
            "{{ bprep b7 = target }}\n{wait}{{ br.reg b7 }}\n{{ halt }}\ntarget: {{ movi r8 = 42 }}\n{{ halt }}"
        );
        let (m, _) = check(&source);
        assert_eq!(m.cycle, age + cost + 2);
        assert_eq!(m.r[8], 42);
        assert_eq!(m.fetch.preparation, 1);
        assert_eq!(
            m.fetch.primary,
            1 + if cost == 1 {
                if age > 1 { 3 } else { 2 }
            } else if age > 1 {
                4
            } else {
                3
            }
        );
    }
}
#[test]
fn calls_returns_duplicate_entries_and_source_slot_invalidation() {
    let (m, _) = check(
        "{ bprep b1 = leaf }\n{ bprep b2 = resume }\n{ nop.n 3 }\n{ br.call b0 = leaf }\nresume: { halt }\nleaf: { br.ret b0 }",
    );
    assert_eq!(m.cycle, 8);
    let (m, _) = check(
        "{ bprep b0 = leaf }\n{ nop.n 3 }\n{ br.call b0 = leaf }\n{ halt }\nleaf: { br.ret b0 }",
    );
    assert_eq!(m.cycle, 9);
    assert_eq!(m.prepared_snapshot()[0].target, None);
    let (m, _) = check(
        "{ bprep b1 = leaf }\n{ bprep b2 = leaf }\n{ nop.n 3 }\n{ br.call b0 = leaf }\n{ halt }\nleaf: { br.ret b0 }",
    );
    assert_eq!(m.cycle, 10);
    check(
        "{ bprep b3 = unused }\n{ bprep b3 = used }\n{ nop.n 3 }\n{ br.reg b3 }\nunused: { movi r8 = 99 }\n{ halt }\nused: { movi r8 = 7 }\n{ halt }",
    );
}
#[test]
fn provenance_joins_guards_and_fastest_hazard_analysis() {
    for text in [
        "{ br.reg b1 }",
        "{ bprep b1 = done }\n{ bset b1 = r0 }\n{ br.reg b1 }\ndone: { halt }",
        "{ (p2) br right }\n{ bprep b1 = done }\nright: { br.reg b1 }\ndone: { halt }",
    ] {
        assert!(
            strata64::verify::verify(&asm::assemble(text).unwrap())
                .unwrap_err()
                .contains("provenance")
        );
    }
    check(
        "{ bprep b1 = done }\n{ cmp.eq p2, p3 = r0, r0 }\n{ (p3) br.reg b1 }\n{ movi r8 = 7 }\n{ halt }\ndone: { halt }",
    );
    let unsafe_code = asm::assemble(
        "{ bprep b1 = done }\n{ ld.lsd r8 = [r0] }\n{ br.reg b1 }\ndone: { nop.n 2 }\n{ halt }",
    )
    .unwrap();
    assert!(
        strata64::verify::verify(&unsafe_code)
            .unwrap_err()
            .contains("quiet")
    );
}
#[test]
fn extended_relocations_and_metadata_cannot_grant_targets() {
    let source = ".global start\nstart: { bprep b6 = target }\n{ nop.n 3 }\n{ br.reg b6 }\n"
        .to_string()
        + &"{ nop.n 1 }\n".repeat(3000)
        + "target: { halt }";
    let object = asm::assemble_object(&source, Profile::Reference).unwrap();
    assert_eq!(object.relocations[0].kind, RelocationKind::Prep40);
    let object = Object::unpack(&object.pack().unwrap()).unwrap();
    let linked = linker::link(&[object], Some("start")).unwrap();
    let file = elf::pack(&linked.words);
    assert_eq!(&file[120..128], b"STRATA03");
    assert_eq!(elf::unpack(&file).unwrap(), linked.words);
    for offset in [152, 160, 168, 176, 184, 192, 196, 4095] {
        let mut bad = file.clone();
        bad[offset] ^= 1;
        assert!(elf::unpack(&bad).is_err());
    }
    let code = asm::assemble("{ bprep b1 = f }\n{ nop.n 3 }\n{ br.reg b1 }\nf: { halt }").unwrap();
    assert_eq!(
        asm::assemble(&asm::disassemble(&code).unwrap()).unwrap(),
        code
    );
    for name in ["bprep", "br.reg"] {
        let mut inst = isa::Inst::new(name).unwrap();
        inst.rd = 8;
        assert!(inst.encode().is_err());
    }
    let mut inst = isa::Inst::new("bprep").unwrap();
    inst.extended = true;
    for immediate in [-2049, -2048, 2047, 2048, -(1 << 39), (1 << 39) - 1] {
        inst.imm = immediate;
        let mut code = inst.encode().unwrap();
        *code.last_mut().unwrap() |= 1 << 31;
        assert_eq!(isa::decode(&code).unwrap()[0].insts[0].imm, immediate);
    }
}
#[test]
fn canceled_prepare_and_drain_preserve_age_and_exact_context() {
    let code=asm::assemble("{ bprep b1 = done }\n{ movi r2 = -8 }\n{ ld.lsd r3 = [r2] ; bprep b2 = done }\n{ nop.n 2 }\n{ br.reg b1 }\ndone: { halt }").unwrap();
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    assert!(m.run(&code).is_err());
    assert!(i.run(&code).is_err());
    assert!(m.fault.is_some());
    assert_eq!(m.fault, i.fault);
    assert_eq!(m.prepared_snapshot(), i.prepared_snapshot());
    assert_eq!(m.prepared_snapshot()[2].target, None);
    assert_eq!(m.prepared_snapshot()[1].remaining, 2);
    m.service_fault(|m| m.repair_register(2, 0).unwrap())
        .unwrap();
    i.service_fault(|i| i.repair_register(2, 0).unwrap())
        .unwrap();
    assert_eq!(m.prepared_snapshot()[1].remaining, 2);
    m.resume(&code).unwrap();
    i.resume(&code).unwrap();
    assert_eq!(m.cycle, i.cycle);
    assert_eq!(m.prepared_snapshot(), i.prepared_snapshot());
}

#[test]
fn extended_metadata_spans_pages_without_fixed_padding() {
    let mut source = String::new();
    for n in 0..1200 {
        source.push_str(&format!("{{ bprep b{} = target{n} }}\n", n % 8));
    }
    source.push_str("{ halt }\n");
    for n in 0..1200 {
        source.push_str(&format!("target{n}: {{ halt }}\n"));
    }
    let words = asm::assemble(&source).unwrap();
    let bytes = elf::pack(&words);
    let offset = u64::from_le_bytes(bytes[72..80].try_into().unwrap());
    assert!(offset > 4096);
    assert_eq!(offset % 4096, 0);
    assert_eq!(elf::unpack(&bytes).unwrap(), words);
    let mut bad = bytes;
    bad[176..184].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(elf::unpack(&bad).is_err());
}

#[test]
fn modeled_async_waits_advance_preparation_age() {
    let code=asm::assemble("{ ldg.async t0 = [r0] ; bprep b1 = done }\n{ ldg.wait r8 = t0 }\n{ br.reg b1 }\ndone: { halt }").unwrap();
    for timed in [false, true] {
        let mut m = Machine::new(Config {
            timed,
            wait_cycles: 6,
            external_latency: 4,
            ..Default::default()
        });
        let mut i = Interpreter::new(Options {
            timed,
            wait_cycles: 6,
            external_latency: 4,
            ..Default::default()
        });
        m.run(&code).unwrap();
        i.run(&code).unwrap();
        assert_eq!(m.cycle, if timed { 9 } else { 6 });
        assert_eq!(m.cycle, i.cycle);
        assert_eq!(m.prepared_snapshot(), i.prepared_snapshot());
        assert_eq!(m.fetch, i.fetch);
    }
}
