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
        m.r[3] = 0;
        m.ls[0] = 71;
    })
    .unwrap();
    i.service_fault(|m| {
        m.r[3] = 0;
        m.ls[0] = 71;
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
    m.service_fault(|m| m.r[3] = 0).unwrap();
    i.service_fault(|m| m.r[3] = 0).unwrap();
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
