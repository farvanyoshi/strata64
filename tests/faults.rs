use strata64::{
    asm,
    interpreter::{Interpreter, Options},
    sim::{Config, Machine},
};
#[test]
fn drain_repair_and_retry_match_without_replaying_stores() {
    let w = asm::assemble(
        "{ movi r1 = 3 ; movi r2 = 5 }\n{ movi r3 = 1 ; movi r4 = 99 }\n{ st.lsd [r1] = r4 }\n{ halt }",
    );
    assert!(w.is_ok());
    let w=asm::assemble("{ movi r1 = 3 ; movi r2 = 5 }\n{ movi r3 = 1 ; movi r4 = 99 }\n{ st.lsd [r0] = r4 }\n{ mul r10 = r1, r2 }\n{ ld.lsd r8 = [r3] ; addi r9 = r1, 9 }\n{ nop.n 2 }\n{ halt }").unwrap();
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    assert!(m.run(&w).is_err());
    assert!(i.run(&w).is_err());
    assert_eq!(m.fault, i.fault);
    assert_eq!(m.r, i.r);
    assert_eq!(m.r[10], 15);
    assert_eq!(m.r[9], 0);
    m.service_fault(|m| {
        m.repair_register(3, 0).unwrap();
        m.repair_local(0, &[71]).unwrap();
    })
    .unwrap();
    i.service_fault(|m| {
        m.repair_register(3, 0).unwrap();
        m.repair_local(0, &[71]).unwrap();
    })
    .unwrap();
    m.resume(&w).unwrap();
    i.resume(&w).unwrap();
    assert_eq!(m.r, i.r);
    assert_eq!(m.cycle, i.cycle);
    assert_eq!(m.r[8], 71);
    assert_eq!(m.r[9], 12);
    assert!(m.fault.is_none());
}
#[test]
fn async_tags_and_open_ssb_survive_a_fault() {
    let w=asm::assemble("{ movi r1 = 99 ; movi r3 = 1 }\n{ ldg.async t0 = [r0] }\n{ st.s [r0] = r1 }\n{ ld.lsd r8 = [r3] }\n{ nop.n 2 }\n{ ldg.wait r9 = t0 }\n{ scommit }\n{ nop.n 15 }\n{ halt }").unwrap();
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.global[0] = 57;
    i.global[0] = 57;
    assert!(m.run(&w).is_err());
    assert!(i.run(&w).is_err());
    assert_eq!(m.fault, i.fault);
    m.service_fault(|m| m.repair_register(3, 0).unwrap())
        .unwrap();
    i.service_fault(|m| m.repair_register(3, 0).unwrap())
        .unwrap();
    m.resume(&w).unwrap();
    i.resume(&w).unwrap();
    assert_eq!(m.r, i.r);
    assert_eq!(m.ls, i.ls);
    assert_eq!(m.r[8], 99);
    assert_eq!(m.r[9], 57);
}
#[test]
fn previous_commit_finishes_before_handler_entry() {
    let w=asm::assemble("{ movi r1 = 99 ; movi r2 = -1 }\n{ st.s [r0] = r1 }\n{ scommit }\n{ varint.d r8 = r2, r2 }\n{ nop.n 15 }\n{ halt }").unwrap();
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    assert!(m.run(&w).is_err());
    assert!(i.run(&w).is_err());
    assert_eq!(m.cycle, i.cycle);
    assert_eq!(m.ls, i.ls);
    assert_eq!(m.ls[0], 99);
}
#[test]
fn unchanged_bad_input_retraps_and_changed_code_is_rejected() {
    let w = asm::assemble("{ movi r1 = 1 }\n{ ld.lsd r8 = [r1] }\n{ nop.n 2 }\n{ halt }").unwrap();
    let mut m = Machine::new(Config::default());
    assert!(m.run(&w).is_err());
    let original = m.fault.clone();
    let mut changed = w.clone();
    changed[0] ^= 1;
    assert!(m.resume(&changed).is_err());
    assert_eq!(m.fault, original);
    assert!(m.resume(&w).is_err());
    assert_eq!(m.fault.as_ref().unwrap().pc, original.unwrap().pc);
}
#[test]
fn fetched_rtl_retries_the_same_bundle_at_the_same_drained_cycle() {
    use std::{fs, path::Path, process::Command};
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::create_dir_all(root.join("build")).unwrap();
    for pending in [
        "mul r10 = r1, r2",
        "mulhu r10 = r1, r2",
        "mulhs r10 = r1, r2",
        "ld.lsd r10 = [r0]",
        "ld.lsd r11 = [r0] ; mulhs r10 = r1, r2",
    ] {
        let source="{ movi r1 = 3 ; movi r2 = 5 }\n{ movi r3 = 1 ; movi r4 = 99 }\n{ st.lsd [r0] = r4 }\n{ mul r10 = r1, r2 }\n{ ld.lsd r8 = [r3] ; addi r9 = r9, 1 }\n{ nop.n 2 }\n{ halt }".replace("mul r10 = r1, r2",pending);
        let w = asm::assemble(&source).unwrap();
        let mut m = Machine::new(Config::default());
        let mut oracle = Interpreter::new(Options::default());
        assert!(m.run(&w).is_err());
        assert!(oracle.run(&w).is_err());
        let f = m.fault.clone().unwrap();
        assert_eq!(m.fault, oracle.fault);
        m.service_fault(|m| m.repair_register(3, 0).unwrap())
            .unwrap();
        oracle
            .service_fault(|m| m.repair_register(3, 0).unwrap())
            .unwrap();
        m.resume(&w).unwrap();
        oracle.resume(&w).unwrap();
        assert_eq!(m.r, oracle.r);
        assert_eq!(m.cycle, oracle.cycle);
        assert_eq!(m.r[9], 1);
        fs::write(
            root.join("build/core.hex"),
            w.iter().map(|w| format!("{w:08x}\n")).collect::<String>(),
        )
        .unwrap();
        let build = Command::new("iverilog")
            .current_dir(root)
            .args([
                "-g2012",
                "-Irtl",
                "-s",
                "tb_scalar_core",
                "-o",
                "build/tb_faults",
                "rtl/strata_scalar_core.sv",
                "rtl/strata_scalar_issue.sv",
                "rtl/tb_scalar_core.sv",
            ])
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let result = Command::new("vvp")
            .current_dir(root)
            .args(["build/tb_faults", "+fault", "+repair"])
            .output()
            .unwrap();
        let out = String::from_utf8(result.stdout).unwrap();
        assert!(result.status.success(), "{out}");
        assert!(
            out.contains(&format!(
                "TRAP {} {} {}",
                f.pc, f.issue_cycle, f.ready_cycle
            )),
            "{out}"
        );
        assert!(out.contains(&format!("CAUSE {}", f.cause as u8)), "{out}");
        assert!(out.contains(&format!("CYCLES {}\n", m.cycle)), "{out}");
        for (n, v) in m.r.iter().enumerate() {
            assert!(out.contains(&format!("REG {n} {v}\n")), "{out}");
        }
    }
}
#[test]
fn exhausted_host_budget_does_not_admit_a_partial_handler_context() {
    let w = asm::assemble(
        "{ movi r1 = 1 }\n{ mulhs r10 = r0, r0 }\n{ ld.lsd r8 = [r1] }\n{ nop.n 3 }\n{ halt }",
    )
    .unwrap();
    let mut m = Machine::new(Config {
        max_cycles: 3,
        ..Default::default()
    });
    let mut i = Interpreter::new(Options {
        max_cycles: 3,
        ..Default::default()
    });
    assert_eq!(m.run(&w).unwrap_err(), "cycle limit exceeded");
    assert_eq!(i.run(&w).unwrap_err(), "cycle limit exceeded");
    assert!(m.fault.is_none());
    assert!(i.fault.is_none());
    assert!(m.service_fault(|_| {}).is_err());
    assert!(i.service_fault(|_| {}).is_err());
}
#[test]
fn deadline_wait_fault_saves_the_same_context_without_consuming_tag() {
    let w = asm::assemble("{ ldg.async t0 = [r0] }\n{ ldg.wait r8 = t0 }\n{ halt }").unwrap();
    let mut m = Machine::new(Config {
        timed: true,
        external_latency: 1000,
        ..Default::default()
    });
    let mut i = Interpreter::new(Options {
        timed: true,
        external_latency: 1000,
        ..Default::default()
    });
    assert!(m.run(&w).is_err());
    assert!(i.run(&w).is_err());
    assert_eq!(m.fault, i.fault);
    assert_eq!(
        m.fault.as_ref().unwrap().cause,
        strata64::fault::Cause::Deadline
    );
    assert!(m.resume(&w).is_err());
    assert!(i.resume(&w).is_err());
    assert_eq!(m.fault, i.fault);
}
#[test]
fn pending_poison_and_existing_alias_records_survive_host_service() {
    let w=asm::assemble("{ movi r1 = -8 ; movi r3 = 1 }\n{ ld.a r5 = [r0] }\n{ ld.s r7 = [r1] }\n{ ld.lsd r8 = [r3] }\n{ nop.n 2 }\n{ chk.a r5, bad }\n{ movi r9 = 7 }\n{ br done }\nbad:\n{ movi r9 = 99 }\ndone:\n{ halt }").unwrap();
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    assert!(m.run(&w).is_err());
    assert!(i.run(&w).is_err());
    assert_eq!(m.fault, i.fault);
    assert!(m.poison[7] && i.poison[7]);
    m.service_fault(|m| m.repair_register(3, 0).unwrap())
        .unwrap();
    i.service_fault(|m| m.repair_register(3, 0).unwrap())
        .unwrap();
    m.resume(&w).unwrap();
    i.resume(&w).unwrap();
    assert_eq!(m.r, i.r);
    assert_eq!(m.r[9], 7);
    assert_eq!(m.poison, i.poison);
}
