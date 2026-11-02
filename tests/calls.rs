use std::{fs, path::Path, process::Command};
use strata64::{
    asm,
    interpreter::{Interpreter, Options},
    sim::{Config, Machine},
};
fn compile(name: &str, source: &str) -> Vec<u32> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::create_dir_all(root.join("build")).unwrap();
    let input = root.join(format!("build/call-{name}.ll"));
    let output = root.join(format!("build/call-{name}.s"));
    fs::write(&input, source).unwrap();
    let result = Command::new(root.join("build/strata-llc"))
        .arg(&input)
        .args(["kernel"])
        .arg(&output)
        .args(["1024", "--calls"])
        .args(["--control-flow", "baseline"])
        .output()
        .expect("build the LLVM backend with make backend first");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    asm::assemble(&fs::read_to_string(output).unwrap()).unwrap()
}
static RTL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn check_rtl_fault(words: &[u32], m: &Machine) {
    let _guard = RTL_LOCK.lock().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::write(
        root.join("build/core.hex"),
        words
            .iter()
            .map(|w| format!("{w:08x}\n"))
            .collect::<String>(),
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
            "build/call-overflow-rtl",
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
        .args(["build/call-overflow-rtl", "+fault"])
        .output()
        .unwrap();
    let out = String::from_utf8(result.stdout).unwrap();
    assert!(result.status.success(), "{out}");
    let f = m.fault.as_ref().unwrap();
    assert!(
        out.contains(&format!(
            "FAULT_CONTEXT {} {} {} {}",
            f.pc, f.issue_cycle, f.ready_cycle, f.cause as u8
        )),
        "{out}"
    );
    for (n, v) in m.r.iter().enumerate() {
        assert!(out.contains(&format!("REG {n} {v}\n")), "{out}");
    }
    for (n, b) in m.ls.as_chunks::<8>().0.iter().enumerate() {
        let v = u64::from_le_bytes(*b);
        assert!(out.contains(&format!("MEM {n} {v}\n")), "{out}");
    }
}

fn check_rtl_retry(words: &[u32], m: &Machine, f: &strata64::fault::Fault) {
    let _guard = RTL_LOCK.lock().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    fs::write(
        root.join("build/core.hex"),
        words
            .iter()
            .map(|w| format!("{w:08x}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let build = Command::new("iverilog")
        .current_dir(root)
        .args([
            "-g2012",
            "-Irtl",
            "-s",
            "tb_scalar_core",
            "-Ptb_scalar_core.TRAP_REGISTER=16",
            "-Ptb_scalar_core.TRAP_VALUE=32",
            "-o",
            "build/call-retry-rtl",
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
        .args(["build/call-retry-rtl", "+fault", "+repair"])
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
    assert!(out.contains(&format!("CYCLES {}\n", m.cycle)), "{out}");
    for (n, v) in m.r.iter().enumerate() {
        assert!(out.contains(&format!("REG {n} {v}\n")), "{out}");
    }
    for (n, b) in m.ls.as_chunks::<8>().0.iter().enumerate() {
        let v = u64::from_le_bytes(*b);
        assert!(out.contains(&format!("MEM {n} {v}\n")), "{out}");
    }
}

#[test]
fn recursive_stack_exhaustion_faults_before_touching_heap() {
    let words = compile(
        "overflow",
        "define i64 @kernel(i64 %n){\n %r=call i64 @kernel(i64 %n)\n ret i64 %r\n}\n",
    );
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.ls.resize(1024, 0);
    i.ls.resize(1024, 0);
    assert!(m.run(&words).is_err());
    assert!(i.run(&words).is_err());
    assert_eq!(m.fault, i.fault);
    assert_eq!(m.r, i.r);
    assert_eq!(m.ls, i.ls);
    assert!(m.r[7] >= 512 && m.r[7] < 1024);
    assert!(m.ls[..512].iter().all(|b| *b == 0));
    check_rtl_fault(&words, &m);
}
#[test]
fn host_fault_retry_inside_callee_preserves_return_chain() {
    let words = compile(
        "retry",
        "@value=global i64 41\ndefine i64 @leaf(ptr %p){\n %v=load volatile i64,ptr %p,align 8\n ret i64 %v\n}\ndefine i64 @kernel(){\n %v=call i64 @leaf(ptr inttoptr (i64 1 to ptr))\n %r=add i64 %v,1\n ret i64 %r\n}\n",
    );
    let mut m = Machine::new(Config::default());
    let mut i = Interpreter::new(Options::default());
    m.ls.resize(1024, 0);
    i.ls.resize(1024, 0);
    assert!(m.run(&words).is_err());
    assert!(i.run(&words).is_err());
    assert_eq!(m.fault, i.fault);
    assert!(m.r[7] < 1024);
    let saved = m.fault.clone().unwrap();
    m.service_fault(|m| m.repair_register(16, 32).unwrap())
        .unwrap();
    i.service_fault(|m| m.repair_register(16, 32).unwrap())
        .unwrap();
    m.resume(&words).unwrap();
    i.resume(&words).unwrap();
    assert_eq!(m.r, i.r);
    assert_eq!(m.cycle, i.cycle);
    assert_eq!(m.r[8], 42);
    assert_eq!(m.r[7], 1024);
    check_rtl_retry(&words, &m, &saved);
}
