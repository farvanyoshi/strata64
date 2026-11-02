//! Standalone conformance probe, compiled by the control/RTL acceptance scripts.
use strata64::{
    asm,
    interpreter::{Interpreter, Options},
    sim::{Config, Machine},
};
fn equal(m: &Machine, i: &Interpreter) {
    assert_eq!(m.r, i.r);
    assert_eq!(m.b, i.b);
    assert_eq!(m.lc, i.lc);
    assert_eq!(m.poison, i.poison);
    assert_eq!(m.ls, i.ls);
    assert_eq!(m.cycle, i.cycle);
    assert_eq!(m.fetch, i.fetch);
    assert_eq!(m.prepared_snapshot(), i.prepared_snapshot());
    assert_eq!(m.loop_snapshot(), i.loop_snapshot());
    assert_eq!(m.fault, i.fault);
}
fn main() {
    let a: Vec<_> = std::env::args().collect();
    let code = asm::assemble(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let repair = a.get(2).map(|x| x.parse::<u8>().unwrap());
    let branch = a.iter().any(|x| x == "branch");
    let counter = a.iter().any(|x| x == "lc");
    let retrap = a.iter().any(|x| x == "retrap");
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.ls.resize(1024, 0);
    i.ls.resize(1024, 0);
    assert!(m.run(&code).is_err());
    assert!(i.run(&code).is_err());
    equal(&m, &i);
    let f = m.fault.clone().unwrap();
    println!("TRAP {} {} {}", f.pc, f.issue_cycle, f.ready_cycle);
    println!("CAUSE {}", f.cause as u8);
    if let Some(register) = repair {
        m.service_fault(|m| {
            if branch {
                m.repair_branch_register(register, 0).unwrap();
            } else {
                m.repair_register(register, 0).unwrap();
            }
            if counter {
                m.repair_counter(0).unwrap();
            }
        })
        .unwrap();
        i.service_fault(|i| {
            if branch {
                i.repair_branch_register(register, 0).unwrap();
            } else {
                i.repair_register(register, 0).unwrap();
            }
            if counter {
                i.repair_counter(0).unwrap();
            }
        })
        .unwrap();
        assert_eq!(m.resume(&code).is_err(), retrap);
        assert_eq!(i.resume(&code).is_err(), retrap);
    }
    equal(&m, &i);
    if let Some(f) = &m.fault {
        println!(
            "FAULT_CONTEXT {} {} {} {}",
            f.pc, f.issue_cycle, f.ready_cycle, f.cause as u8
        );
    }
    println!("CYCLES {}", m.cycle);
    for (n, v) in m.r.iter().enumerate() {
        println!("REG {n} {v}");
    }
    for (n, v) in m.b.iter().enumerate() {
        println!("BREG {n} {v}");
    }
    for (n, v) in m.ls.chunks_exact(8).enumerate() {
        println!("MEM {n} {}", u64::from_le_bytes(v.try_into().unwrap()));
    }
    println!(
        "FETCHES {} {} {}",
        m.fetch.primary, m.fetch.preparation, m.fetch.loop_hits
    );
    for (n, p) in m.prepared_snapshot().iter().enumerate() {
        println!(
            "PREP {n} {} {} {} {}",
            u8::from(p.target.is_some()),
            p.target.unwrap_or(0),
            p.remaining,
            p.length
        );
        for (w, v) in p.words.iter().enumerate() {
            println!("PWORD {n} {w} {v}");
        }
    }
    println!("LC {}", m.lc);
    let l = m.loop_snapshot();
    println!(
        "LOOP {} {} {} {}",
        u8::from(l.started),
        u8::from(l.interval.is_some()),
        l.interval.unwrap_or_default().0,
        l.interval.unwrap_or_default().1
    );
    for (n, t) in l.tags.iter().enumerate() {
        println!(
            "LWORD {n} {} {} {}",
            u8::from(t.is_some()),
            t.unwrap_or_default(),
            l.words[n]
        );
    }
    for t in m.trace {
        if t.writes.is_empty() {
            println!("ISSUE {} {}", t.cycle, t.pc);
        }
    }
}
