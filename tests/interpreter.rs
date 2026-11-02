use strata64::{
    asm,
    interpreter::{Interpreter, Options},
    isa,
    sim::{Config, Machine},
};
fn compare(source: &str, config: Config) -> (Machine, Interpreter) {
    let words = asm::assemble(source).unwrap();
    let mut model = Machine::new(config.clone());
    let mut oracle = Interpreter::new(Options {
        timed: config.timed,
        wait_cycles: config.wait_cycles,
        external_latency: config.external_latency,
        max_cycles: config.max_cycles,
    });
    model.run(&words).unwrap();
    oracle.run(&words).unwrap();
    assert_eq!(model.r, oracle.r, "{source}");
    assert_eq!(model.b, oracle.b, "{source}");
    assert_eq!(model.poison, oracle.poison, "{source}");
    assert_eq!(model.p, oracle.p, "{source}");
    assert_eq!(model.ls, oracle.ls, "{source}");
    assert_eq!(model.cycle, oracle.cycle);
    assert_eq!(
        (model.issued, model.operations, model.memory_bytes),
        (oracle.issued, oracle.operations, oracle.memory_bytes)
    );
    assert_eq!(
        model
            .trace
            .iter()
            .filter(|event| event.writes.is_empty())
            .map(|event| (event.cycle, event.pc))
            .collect::<Vec<_>>(),
        oracle.issues
    );
    (model, oracle)
}
#[test]
fn independent_semantics_cover_every_enabled_opcode() {
    for (source, _) in [
        (include_str!("../examples/memory.s"), "memory"),
        (include_str!("../examples/recovery.s"), "recovery"),
        (include_str!("../examples/async.s"), "async"),
    ] {
        compare(source, Config::default());
    }
    compare(
        "{ br.call b0 = f }\n{ halt }\nf: { bget r8 = b0 }\n{ br.ret b0 }",
        Config::default(),
    );
    for operation in isa::ops()
        .iter()
        .filter(|op| op.class == 1 || op.class == 3)
    {
        let line = match operation.format {
            "rrr" => format!("{} r8 = r1, r2", operation.name),
            "rri" => format!("{} r8 = r1, -17", operation.name),
            "ri" => format!("{} r8 = -99", operation.name),
            "rr" => format!("{} r8 = r1", operation.name),
            "lcget" => "lc.get r8 = LC".into(),
            "bget" => "bget r8 = b7".into(),
            "bset" => "bset b7 = r1".into(),
            "cmp" => format!("{} p2, p3 = r1, r2", operation.name),
            _ => unreachable!(),
        };
        let source = format!(
            "{{ movi r1 = 684 ; movi r2 = -7 }}\n{{ {line} }}\n{{ nop.n {} }}\n{{ halt }}",
            operation.latency.max(1)
        );
        compare(&source, Config::default());
    }
    compare(
        "{ movi r1 = 31 ; movi r2 = 4 }\n{ st.lsw [r2] = r1 }\n{ ld.lsw r8 = [r2] }\n{ nop.n 2 }\n{ st.lsb [r0] = r1 }\n{ ld.lsb.u r9 = [r0] }\n{ nop.n 2 }\n{ halt }",
        Config::default(),
    );
    compare(
        "{ ld.a r2 = [r0] }\n{ nop.n 2 }\n{ ld.c r2 = [r0] }\n{ nop.n 2 }\n{ movi r1 = 71 }\n{ st.lsd [r0] = r1 }\n{ ld.c r2 = [r0] }\n{ nop.n 2 }\n{ chk.a r2, recovery }\n{ movi r8 = 99 }\n{ br done }\nrecovery:\n{ movi r8 = 7 }\ndone:\n{ halt }",
        Config::default(),
    );
    compare(
        "{ movi r1 = 71 }\n{ st.s [r0] = r1 }\n{ ld.lsd r8 = [r0] }\n{ nop.n 2 }\n{ sabort }\n{ st.s [r0] = r1 }\n{ scommit }\n{ nop.n 15 }\n{ fence }\n{ halt }",
        Config::default(),
    );
}
#[test]
fn commit_invalidation_is_visible_at_publication_not_issue() {
    let (m, _) = compare(
        "{ movi r1 = 99 }\n{ st.s [r0] = r1 }\n{ ld.a r2 = [r0] }\n{ nop.n 2 }\n{ scommit }\n{ chk.a r2, wrong }\n{ movi r8 = 7 }\n{ nop.n 13 }\n{ chk.a r2, good }\nwrong:\n{ movi r8 = 99 }\n{ br done }\ngood:\n{ addi r8 = r8, 1 }\ndone:\n{ nop.n 15 }\n{ halt }",
        Config::default(),
    );
    assert_eq!(m.r[8], 8);
}
#[test]
fn random_integer_memory_and_branch_sequences() {
    let mut rng = 0x12864abc12345678u64;
    for _ in 0..64 {
        let mut source = String::new();
        for r in 1..12 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            source += &format!("{{ movi r{r} = {} }}\n", (rng as i64) >> 3);
        }
        for k in 0..32 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let op = [
                "add", "sub", "and", "xor", "shl", "sra", "mul", "mulhu", "mulhs", "crc32c",
                "hmix", "clmul", "clmulh", "pext", "pdep",
            ][rng as usize % 15];
            let a = 1 + ((rng >> 12) % 11);
            let b = 1 + ((rng >> 24) % 11);
            let dest = 1 + ((rng >> 36) % 11);
            source += &format!(
                "{{ {op} r{dest} = r{a}, r{b} }}\n{{ nop.n {} }}\n",
                isa::op(op).unwrap().latency
            );
            if k % 4 == 0 {
                source += &format!(
                    "{{ movi r16 = {} }}\n{{ st.lsd [r16] = r{dest} }}\n{{ ld.lsd r17 = [r16] }}\n{{ nop.n 2 }}\n{{ cmp.eq p2, p3 = r17, r{dest} }}\n{{ (p2) addi r18 = r18, 1 ; (p3) movi r18 = 99 }}\n",
                    k * 8
                );
            }
        }
        source += "{ halt }";
        compare(&source, Config::default());
    }
}
#[test]
fn independent_wait_timing_and_deadlines() {
    for timed in [false, true] {
        for latency in [1, 20, 600] {
            compare(
                include_str!("../examples/async.s"),
                Config {
                    timed,
                    external_latency: latency,
                    ..Default::default()
                },
            );
        }
    }
    let code = asm::assemble(include_str!("../examples/async.s")).unwrap();
    let mut oracle = Interpreter::new(Options {
        timed: true,
        external_latency: 1000,
        ..Default::default()
    });
    assert!(oracle.run(&code).unwrap_err().contains("deadline"));
}
#[test]
fn interpreter_preserves_parallel_reads_and_cancels_faulting_bundle() {
    compare(
        "{ movi r1 = 9 ; movi r2 = 17 }\n{ mov r1 = r2 ; mov r2 = r1 }\n{ cmp.eq p2, p3 = r1, r2 }\n{ (p2) movi r8 = 3 ; (p3) movi r8 = 7 }\n{ halt }",
        Config::default(),
    );
    let w = asm::assemble(
        "{ movi r1 = -8 }\n{ ld.lsd r2 = [r1] ; movi r8 = 9 }\n{ nop.n 2 }\n{ halt }",
    )
    .unwrap();
    let mut oracle = Interpreter::new(Options::default());
    assert!(oracle.run(&w).is_err());
    assert_eq!(oracle.r[8], 0);
}
#[test]
fn act_eviction_tag_capacity_and_byte_forwarding_agree() {
    let mut source = String::new();
    for register in 1..=33 {
        source += &format!("{{ ld.a r{register} = [r0] }}\n{{ nop.n 2 }}\n");
    }
    source += "{ chk.a r1, evicted }\n{ movi r8 = 99 }\n{ br done }\nevicted:\n{ movi r8 = 7 }\ndone:\n{ halt }";
    assert_eq!(compare(&source, Config::default()).0.r[8], 7);
    let mut source = String::new();
    for tag in (0..16).step_by(2) {
        source += &format!(
            "{{ ldg.async t{tag} = [r0] ; ldg.async t{} = [r0] }}\n",
            tag + 1
        );
    }
    for tag in 0..16 {
        source += &format!("{{ ldg.wait r{} = t{tag} }}\n", tag + 1);
    }
    source += "{ halt }";
    compare(&source, Config::default());
    let (model, _) = compare(
        "{ movi r1 = -1 ; movi r2 = 4 }\n{ st.s [r0] = r1 }\n{ ld.lsw r8 = [r2] }\n{ nop.n 2 }\n{ sabort }\n{ halt }",
        Config::default(),
    );
    assert_eq!(model.r[8], u64::MAX);
}
#[test]
fn global_data_zero_wait_budget_and_completion_overflow() {
    let code = asm::assemble("{ ldg.async t0 = [r0] }\n{ ldg.wait r8 = t0 }\n{ halt }").unwrap();
    let mut model = Machine::new(Config {
        timed: true,
        wait_cycles: 0,
        external_latency: 0,
        ..Default::default()
    });
    let mut oracle = Interpreter::new(Options {
        timed: true,
        wait_cycles: 0,
        external_latency: 0,
        ..Default::default()
    });
    for (i, byte) in 0xdeadbeef12345678u64.to_le_bytes().iter().enumerate() {
        model.global[i] = *byte;
        oracle.global[i] = *byte;
    }
    model.run(&code).unwrap();
    oracle.run(&code).unwrap();
    assert_eq!(model.r, oracle.r);
    assert_eq!(model.cycle, oracle.cycle);
    assert_eq!(model.r[8], 0xdeadbeef12345678);
    let code =
        asm::assemble("{ nop.n 1 }\n{ ldg.async t0 = [r0] }\n{ ldg.wait r8 = t0 }\n{ halt }")
            .unwrap();
    let mut model = Machine::new(Config {
        external_latency: u64::MAX,
        ..Default::default()
    });
    let mut oracle = Interpreter::new(Options {
        external_latency: u64::MAX,
        ..Default::default()
    });
    assert!(model.run(&code).unwrap_err().contains("overflow"));
    assert!(oracle.run(&code).unwrap_err().contains("overflow"));
}
#[test]
fn special_operation_fault_cancels_earlier_memory_operation_in_bundle() {
    let code=asm::assemble("{ movi r1 = -1 ; movi r2 = 17 }\n{ st.lsd [r0] = r2 ; varint.d r8 = r1, r1 }\n{ nop.n 1 }\n{ halt }").unwrap();
    let mut model = Machine::new(Config::default());
    let mut oracle = Interpreter::new(Options::default());
    assert!(model.run(&code).is_err());
    assert!(oracle.run(&code).is_err());
    assert_eq!(model.ls, oracle.ls);
    assert_eq!(model.ls[..8], [0; 8]);
    assert_eq!(model.r[8], 0);
    assert_eq!(oracle.r[8], 0);
}
#[test]
fn buffered_stores_invalidate_advanced_loads_before_commit() {
    let (model, _) = compare(
        "{ ld.a r2 = [r0] }\n{ nop.n 2 }\n{ movi r1 = 99 }\n{ st.s [r0] = r1 }\n{ ld.c r2 = [r0] }\n{ nop.n 2 }\n{ mov r8 = r2 }\n{ sabort }\n{ halt }",
        Config::default(),
    );
    assert_eq!(model.r[8], 99);
    assert_eq!(model.ls[0], 0);
}
