use std::{fs, path::Path, process::Command};
use strata64::{
    asm,
    fault::Cause,
    interpreter::{Interpreter, Options},
    profile::Profile,
    sim::{Config, Machine},
};

#[test]
fn emitted_arithmetic_faults_match_both_evaluators_and_fetched_rtl() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("build/arithmetic-faults");
    fs::create_dir_all(&work).unwrap();
    let rtl = work.join("core");
    let status = Command::new("iverilog")
        .current_dir(root)
        .args(["-g2012", "-Irtl", "-s", "tb_scalar_core", "-o"])
        .arg(&rtl)
        .args([
            "rtl/strata_scalar_core.sv",
            "rtl/strata_scalar_issue.sv",
            "rtl/tb_scalar_core.sv",
        ])
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    for (case, op, overflow) in [
        (0, "udiv", false),
        (1, "urem", false),
        (2, "sdiv", false),
        (3, "srem", false),
        (4, "sdiv", true),
    ] {
        let input = work.join(format!("{case}.ll"));
        let output = input.with_extension("s");
        fs::write(
            &input,
            format!("define i64 @kernel(i64 %a,i64 %b){{%v={op} i64 %a,%b\nret i64 %v}}\n"),
        )
        .unwrap();
        let status = Command::new(root.join("build/strata-llc"))
            .arg(&input)
            .args(["kernel"])
            .arg(&output)
            .arg("1024")
            .args(["--control-flow", "baseline"])
            .output()
            .expect("build the backend with make backend first");
        assert!(
            status.status.success(),
            "{}",
            String::from_utf8_lossy(&status.stderr)
        );
        let prefix = if overflow {
            "{ movi r8 = -1 ; movi r9 = -1 }\n{ movi r10 = 63 }\n{ shl r8 = r8, r10 }\n"
        } else {
            "{ movi r8 = 7 ; movi r9 = 0 }\n"
        };
        let words =
            asm::assemble(&(prefix.to_owned() + &fs::read_to_string(output).unwrap())).unwrap();
        Profile::ScalarCoreTest.verify(&words).unwrap();
        let mut m = Machine::new(Config::default());
        let mut i = Interpreter::new(Options::default());
        m.ls.resize(1024, 0);
        i.ls.resize(1024, 0);
        assert!(m.run(&words).is_err());
        assert!(i.run(&words).is_err());
        assert_eq!(m.fault, i.fault);
        assert_eq!(m.r, i.r);
        assert_eq!(m.ls, i.ls);
        let fault = m.fault.as_ref().unwrap();
        assert_eq!(fault.cause, Cause::Data);
        fs::write(
            root.join("build/core.hex"),
            words
                .iter()
                .map(|w| format!("{w:08x}\n"))
                .collect::<String>(),
        )
        .unwrap();
        let result = Command::new("vvp")
            .current_dir(root)
            .arg(&rtl)
            .arg("+fault")
            .output()
            .unwrap();
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(result.status.success(), "{text}");
        assert!(
            text.contains(&format!(
                "FAULT_CONTEXT {} {} {} 1\n",
                fault.pc, fault.issue_cycle, fault.ready_cycle
            )),
            "{text}"
        );
        for (n, value) in m.r.iter().enumerate() {
            assert!(
                text.contains(&format!("REG {n} {value}\n")),
                "case {case} register {n}"
            );
        }
        for (n, bytes) in m.ls.as_chunks::<8>().0.iter().enumerate() {
            assert!(
                text.contains(&format!("MEM {n} {}\n", u64::from_le_bytes(*bytes))),
                "case {case} word {n}"
            );
        }
    }
}
