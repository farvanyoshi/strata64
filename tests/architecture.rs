use strata64::{
    asm, compiler, elf, isa,
    sim::{Config, Machine},
    verify,
};
fn words(src: &str) -> Vec<u32> {
    asm::assemble(src).unwrap()
}
fn run(src: &str) -> Machine {
    let mut m = Machine::new(Config::default());
    m.run(&words(src)).unwrap();
    m
}
#[test]
fn published_encodings() {
    let a = isa::Inst {
        op: isa::op("add").unwrap(),
        qp: 0,
        rd: 5,
        ra: 3,
        rb: 4,
        imm: 0,
        extended: false,
    };
    assert_eq!(a.encode().unwrap()[0] | 0x80000000, 0x900050c4);
    let f = isa::Inst {
        op: isa::op("vfma.f32").unwrap(),
        qp: 3,
        rd: 8,
        ra: 1,
        rb: 2,
        imm: 0,
        extended: false,
    };
    assert_eq!(f.encode().unwrap()[0], 0x23408042);
}
#[test]
fn opcode_capacity() {
    let mut keys = std::collections::BTreeSet::new();
    for o in isa::ops() {
        assert!(o.code < 64 && o.class < 5);
        assert!(keys.insert((o.class, o.code)));
    }
}
#[test]
fn roundtrip_immediates() {
    for n in [
        -((1i64 << 61) - 1),
        -(1 << 33) - 1,
        -33,
        -32,
        0,
        31,
        32,
        1 << 33,
        (1i64 << 61) - 1,
    ] {
        let w = words(&format!("{{ movi r8 = {n} }}\n{{ halt }}"));
        let text = asm::disassemble(&w).unwrap();
        assert_eq!(words(&text), w);
        let mut m = Machine::new(Config::default());
        m.run(&w).unwrap();
        assert_eq!(m.r[8], n as u64);
    }
}
#[test]
fn elf_tampering_and_profile() {
    let w = words("{ halt }");
    let b = elf::pack(&w);
    assert_eq!(elf::unpack(&b).unwrap(), w);
    for n in [0, 18, 24, 32, 64, 72, 96, 104, 112, 120, 128, 160] {
        let mut x = b.clone();
        x[n] ^= 1;
        assert!(elf::unpack(&x).is_err(), "offset {n}");
    }
    assert!(elf::unpack(&b[..120]).is_err());
}
#[test]
fn parallel_swap() {
    let m = run("{ movi r1 = 4 ; movi r2 = 9 }\n{ mov r1 = r2 ; mov r2 = r1 }\n{ halt }");
    assert_eq!((m.r[1], m.r[2]), (9, 4));
}
#[test]
fn load_timing() {
    for gap in 0..4 {
        let src = format!(
            "{{ ld.lsd r1 = [r0] }}\n{}{{ mov r8 = r1 }}\n{{ halt }}",
            if gap > 0 {
                format!("{{ nop.n {gap} }}\n")
            } else {
                String::new()
            }
        );
        assert_eq!(verify::verify(&words(&src)).is_ok(), gap >= 2);
    }
}
#[test]
fn complementary_writes_use_max_latency() {
    let bad = words(
        "{ cmp.eq p2, p3 = r0, r0 }\n{ (p2) mul r8 = r1, r2 ; (p3) add r8 = r1, r2 }\n{ mov r9 = r8 }\n{ halt }",
    );
    assert!(verify::verify(&bad).is_err());
    let m = run("{ cmp.eq p2, p3 = r0, r0 }\n{ (p2) movi r8 = 17 ; (p3) movi r8 = 99 }\n{ halt }");
    assert_eq!(m.r[8], 17);
}
#[test]
fn malformed_code_rejected() {
    for w in [
        vec![0],
        vec![0xd0000000],
        vec![0xf0000000],
        vec![0x90000000, 0xd0000000],
    ] {
        assert!(verify::verify(&w).is_err());
    }
    assert!(verify::verify(&words("{ add r1 = r0, r0 ; add r1 = r0, r0 }\n{ halt }")).is_err());
    assert!(
        verify::verify(&words(
            "{ add r1 = r0, r0 ; ld.lsd r2 = [r0] }\n{ nop.n 2 }\n{ halt }"
        ))
        .is_err()
    );
}
#[test]
fn branch_into_extension_rejected() {
    let mut w = words("{ br destination }\n{ movi r1 = 99 }\ndestination:\n{ halt }");
    w[0] = (w[0] & !0x3ffff) | 1;
    assert!(verify::verify(&w).is_err());
}
#[test]
fn paths_and_loop_hazards() {
    let w = words(
        "{ cmp.eq p2, p3 = r0, r0 }\n{ (p2) br join }\n{ mul r8 = r1, r2 }\njoin:\n{ mov r9 = r8 }\n{ halt }",
    );
    assert!(verify::verify(&w).is_err());
    let w = words("loop:\n{ st.s [r0] = r1 }\n{ br loop }");
    assert!(verify::verify(&w).unwrap_err().contains("SSB"));
}
#[test]
fn poison_recovery_and_bundle_cancel() {
    let m = run(include_str!("../examples/recovery.s"));
    assert_eq!(m.r[8], 99);
    assert!(m.poison[2]);
    let mut m = Machine::new(Config::default());
    let w = words("{ movi r1 = -8 }\n{ ld.lsd r2 = [r1] ; movi r8 = 9 }\n{ nop.n 2 }\n{ halt }");
    assert!(m.run(&w).is_err());
    assert_eq!(m.r[8], 0);
}
#[test]
fn poison_propagates_and_compare_clears() {
    let m = run(
        "{ movi r1 = -8 }\n{ ld.s r2 = [r1] }\n{ nop.n 2 }\n{ add r3 = r2, r0 }\n{ cmp.eq p2, p3 = r3, r0 }\n{ halt }",
    );
    assert!(m.poison[3]);
    assert!(!m.p[2] && !m.p[3]);
}
#[test]
fn ssb_forward_commit_and_abort() {
    let m = run(
        "{ movi r1 = 71 }\n{ st.s [r0] = r1 }\n{ ld.lsd r8 = [r0] }\n{ nop.n 2 }\n{ scommit }\n{ nop.n 15 }\n{ halt }",
    );
    assert_eq!(m.r[8], 71);
    assert_eq!(m.ls[0], 71);
    let m = run(
        "{ movi r1 = 71 }\n{ st.s [r0] = r1 }\n{ sabort }\n{ ld.lsd r8 = [r0] }\n{ nop.n 2 }\n{ halt }",
    );
    assert_eq!(m.r[8], 0);
}
#[test]
fn alias_partial_overlap_reloads() {
    let m = run(
        "{ movi r1 = 4 ; movi r2 = 7 }\n{ ld.a r8 = [r0] }\n{ nop.n 2 }\n{ st.lsw [r1] = r2 }\n{ ld.c r8 = [r0] }\n{ nop.n 2 }\n{ halt }",
    );
    assert_eq!(m.r[8], 7u64 << 32);
}
#[test]
fn async_lifetimes() {
    for s in [
        "{ ldg.wait r8 = t0 }\n{ halt }",
        "{ ldg.async t0 = [r0] }\n{ ldg.async t0 = [r0] }\n{ halt }",
        "{ ldg.async t0 = [r0] }\n{ halt }",
    ] {
        assert!(verify::verify(&words(s)).is_err())
    }
}
#[test]
fn timed_wait_and_deadline() {
    let w = words(include_str!("../examples/async.s"));
    let mut cycles = vec![];
    for latency in [1, 20, 500] {
        let mut m = Machine::new(Config {
            timed: true,
            external_latency: latency,
            ..Default::default()
        });
        m.run(&w).unwrap();
        assert_eq!(m.r[8], 7);
        cycles.push(m.cycle);
    }
    assert_eq!(cycles, vec![604; 3]);
    let mut m = Machine::new(Config {
        timed: true,
        external_latency: 1000,
        ..Default::default()
    });
    assert!(m.run(&w).unwrap_err().contains("deadline"));
}
#[test]
fn same_bundle_memory_fault_is_atomic() {
    let mut m = Machine::new(Config::default());
    let w =
        words("{ movi r1 = 8 }\n{ st.lsd [r0] = r1 ; ld.lsd r8 = [r0] }\n{ nop.n 2 }\n{ halt }");
    assert!(m.run(&w).is_err());
    assert_eq!(m.ls[0], 0);
}
#[test]
fn crc_and_carryless_known_answers() {
    let m = run("{ movi r1 = 3 ; movi r2 = 3 }\n{ clmul r8 = r1, r2 }\n{ nop.n 1 }\n{ halt }");
    assert_eq!(m.r[8], 5);
    let m = run(
        "{ movi r1 = 875770417 }\n{ movi r2 = 943142453 }\n{ movi r3 = 32 }\n{ shl r2 = r2, r3 }\n{ or r1 = r1, r2 }\n{ movi r2 = 4294967295 }\n{ crc32c r8 = r2, r1 }\n{ nop.n 1 }\n{ halt }",
    );
    assert_eq!(!(m.r[8] as u32), 0x6087809a);
}
#[test]
fn compiled_phi_loop_and_zero_length() {
    let text = compiler::lower_llvm(include_str!("../examples/sum.ll"), "sum").unwrap();
    let w = words(&text);
    for n in [0, 1, 2, 100] {
        let mut m = Machine::new(Config::default());
        m.r[8] = n;
        m.run(&w).unwrap();
        assert_eq!(m.r[8], n * (n.saturating_sub(1)) / 2)
    }
}
#[test]
fn compiler_rejects_unknown_semantics() {
    assert!(
        compiler::lower_llvm(
            "define i64 @f(i64 %a) {\nentry:\n %b = udiv i64 %a, 3\n ret i64 %b\n}",
            "f"
        )
        .is_err()
    );
    assert!(
        compiler::lower_llvm(
            "define i64 @f(i64 %a) {\nentry:\n %b = add i32 %a, 3\n ret i64 %b\n}",
            "f"
        )
        .is_err()
    );
}
#[test]
fn randomized_functional_cycle_agreement() {
    let mut seed = 0xabc123u64;
    for _ in 0..32 {
        let mut src = String::new();
        for r in 1..8 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            src += &format!("{{ movi r{r} = {} }}\n", seed & 0xffff);
        }
        for k in 0..40 {
            let rd = 1 + (k % 7);
            let a = 1 + ((k * 3) % 7);
            let b = 1 + ((k * 5) % 7);
            let op = ["add", "xor", "mul", "sub", "and"][k % 5];
            src += &format!("{{ {op} r{rd} = r{a}, r{b} }}\n");
            if op == "mul" {
                src += "{ nop.n 2 }\n";
            }
        }
        src += "{ halt }";
        let w = words(&src);
        let mut cycle = Machine::new(Config::default());
        let mut functional = strata64::interpreter::Interpreter::new(Default::default());
        cycle.run(&w).unwrap();
        functional.run(&w).unwrap();
        assert_eq!(cycle.r, functional.r);
        assert_eq!(cycle.ls, functional.ls);
    }
}
#[test]
fn writeback_reservations_are_checked() {
    let w = words(
        "{ ld.lsd r20 = [r0] ; ld.lsd r21 = [r0] ; mul r1 = r0, r0 ; mul r3 = r0, r0 }\n{ clmul r4 = r0, r0 }\n{ cmp.eq p2, p3 = r0, r0 ; cmp.eq p4, p5 = r0, r0 }\n{ nop.n 3 }\n{ halt }",
    );
    assert!(verify::verify(&w).unwrap_err().contains("writeback"));
}
#[test]
fn scheduler_fills_independent_integer_slots() {
    let src = "{ movi r1 = 7 }\n{ movi r2 = 9 }\n{ mul r3 = r1, r2 }\n{ nop.n 2 }\n{ xor r4 = r1, r2 }\n{ add r8 = r3, r4 }\n{ halt }";
    let scheduled = strata64::schedule::compiler_regions(src).unwrap();
    let a = run(src);
    let b = run(&scheduled);
    assert_eq!(a.r, b.r);
    assert!(b.cycle < a.cycle);
}
#[test]
fn numeric_llvm_labels_are_symbols_not_offsets() {
    let w = words("{ br 4 }\n{ movi r8 = 99 }\n4:\n{ movi r8 = 7 }\n{ halt }");
    let mut m = Machine::new(Config::default());
    m.run(&w).unwrap();
    assert_eq!(m.r[8], 7);
}
#[test]
fn overwritten_alias_destination_fails_check() {
    let m = run(
        "{ ld.a r2 = [r0] }\n{ nop.n 2 }\n{ movi r2 = 10 }\n{ chk.a r2, recovery }\n{ movi r8 = 99 }\n{ br done }\nrecovery:\n{ movi r8 = 7 }\ndone:\n{ halt }",
    );
    assert_eq!(m.r[8], 7);
}
#[test]
fn speculative_load_through_poison_faults() {
    let w = words(
        "{ movi r1 = -8 }\n{ ld.s r2 = [r1] }\n{ nop.n 2 }\n{ ld.s r8 = [r2] }\n{ nop.n 2 }\n{ halt }",
    );
    let mut m = Machine::new(Config::default());
    assert!(m.run(&w).unwrap_err().contains("poisoned address"));
}
#[test]
fn arbitrary_binary_verification_does_not_panic() {
    let mut seed = 0xdeadbeef12345678u64;
    for k in 0..10000 {
        let mut w = vec![];
        for _ in 0..1 + k % 16 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            w.push(seed as u32);
        }
        let _ = verify::verify(&w);
    }
}
#[test]
fn varint_known_answers_and_overflow() {
    let m = run("{ movi r1 = 684 }\n{ varint.d r8 = r1, r0 }\n{ nop.n 1 }\n{ halt }");
    assert_eq!(m.r[8], 300);
    let mut m = Machine::new(Config::default());
    let w =
        words("{ movi r1 = -1 ; movi r2 = -1 }\n{ varint.d r8 = r1, r2 }\n{ nop.n 1 }\n{ halt }");
    assert!(m.run(&w).unwrap_err().contains("overflow"));
}
