use std::{fs, path::Path, process::Command};
use strata64::{
    asm,
    interpreter::{Interpreter, Options},
    isa,
    profile::Profile,
    program::ControlFlowMetadata,
    sim::{Config, Machine},
};

#[test]
fn native_faults_and_repairs_match_full_context_on_fetched_rtl() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let work = root.join("build/native-faults");
    fs::create_dir_all(&work).unwrap();
    let bad = |value: &str| {
        format!(
            "{{ br.call b0 = f }}\n{{ halt }}\nf: {{ movi r2 = 123456 }}\n{{ movi r1 = {value} }}\n{{ bset b0 = r1 ; bset b7 = r2 }}\n{{ bget r9 = b7 }}\n{{ movi r8 = 42 }}\n{{ br.ret b0 }}"
        )
    };
    let cases=[
        ("zero",bad("0"),Some((true,0,1))),
        ("extension",bad("3"),Some((true,0,1))),
        ("outside",bad("1099511627776"),Some((true,0,1))),
        ("callee","@value=global i64 41\ndefine i64 @leaf(ptr %p){%v=load volatile i64,ptr %p,align 8\nret i64 %v}\ndefine i64 @kernel(){%v=call i64 @leaf(ptr inttoptr(i64 1 to ptr))\n%r=add i64 %v,1\nret i64 %r}".into(),Some((false,16,32))),
        ("overflow","define i64 @kernel(){%v=call i64 @kernel()\nret i64 %v}".into(),None),
    ];
    let cases = cases.into_iter().flat_map(|(name, source, repair)| {
        [
            (
                format!("{name}-block-local"),
                source.clone(),
                repair,
                "block-local",
            ),
            (format!("{name}-global"), source, repair, "global"),
        ]
    });
    for (name, source, repair, allocation) in cases {
        let assembly = if source.starts_with('{') {
            source
        } else {
            let input = work.join(format!("{name}.ll"));
            let output = input.with_extension("s");
            fs::write(&input, source).unwrap();
            let result = Command::new(root.join("build/strata-llc"))
                .arg(input)
                .arg("kernel")
                .arg(&output)
                .args([
                    "1024",
                    "--native-calls",
                    "--regalloc",
                    allocation,
                    "--control-flow",
                    "baseline",
                ])
                .output()
                .expect("make backend first");
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            fs::read_to_string(output).unwrap()
        };
        let words = asm::assemble(&assembly).unwrap();
        Profile::ScalarCoreTest.verify(&words).unwrap();
        let mut m = Machine::new(Config::default());
        let mut i = Interpreter::new(Options::default());
        m.ls.resize(1024, 0);
        i.ls.resize(1024, 0);
        assert!(m.run(&words).is_err());
        assert!(i.run(&words).is_err());
        assert_eq!(m.fault, i.fault);
        assert_eq!(m.r, i.r);
        assert_eq!(m.b, i.b);
        assert_eq!(m.ls, i.ls);
        let fault = m.fault.clone().unwrap();
        let saved_r = m.r;
        let saved_b = m.b;
        let saved_memory = m.ls.clone();
        if let Some((branch, reg, value)) = repair {
            m.service_fault(|m| {
                if branch {
                    m.repair_branch_register(reg, value).unwrap()
                } else {
                    m.repair_register(reg, value).unwrap()
                }
            })
            .unwrap();
            i.service_fault(|i| {
                if branch {
                    i.repair_branch_register(reg, value).unwrap()
                } else {
                    i.repair_register(reg, value).unwrap()
                }
            })
            .unwrap();
            m.resume(&words).unwrap();
            i.resume(&words).unwrap();
            assert_eq!(m.r[8], 42);
            assert_eq!(m.r, i.r);
            assert_eq!(m.b, i.b);
            assert_eq!(m.ls, i.ls);
            assert_eq!(m.cycle, i.cycle);
        } else {
            assert!(m.r[7] >= 512);
            assert!(m.ls[..512].iter().all(|b| *b == 0));
        }
        fs::write(
            root.join("build/core.hex"),
            words
                .iter()
                .map(|w| format!("{w:08x}\n"))
                .collect::<String>(),
        )
        .unwrap();
        let metadata = ControlFlowMetadata::derive(&isa::decode(&words).unwrap()).unwrap();
        fs::write(
            root.join("build/core.targets.hex"),
            metadata
                .bitmap(1024)
                .iter()
                .map(|w| format!("{w:08x}\n"))
                .collect::<String>(),
        )
        .unwrap();
        let rtl = work.join(&name);
        let mut command = Command::new("iverilog");
        command
            .current_dir(root)
            .args(["-g2012", "-Irtl", "-s", "tb_scalar_core"]);
        if let Some((branch, reg, value)) = repair {
            command
                .arg(format!("-Ptb_scalar_core.TRAP_BRANCH={}", u8::from(branch)))
                .arg(format!("-Ptb_scalar_core.TRAP_REGISTER={reg}"))
                .arg(format!("-Ptb_scalar_core.TRAP_VALUE={value}"));
        }
        let result = command
            .arg("-o")
            .arg(&rtl)
            .args([
                "rtl/strata_scalar_core.sv",
                "rtl/strata_scalar_issue.sv",
                "rtl/tb_scalar_core.sv",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let mut command = Command::new("vvp");
        command
            .current_dir(root)
            .arg(rtl)
            .args(["+native", "+fault", "+stale_bitmap"]);
        if repair.is_some() {
            command.arg("+repair");
        }
        let result = command.output().unwrap();
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(result.status.success(), "{name}: {text}");
        let tag = if repair.is_some() {
            "TRAP"
        } else {
            "FAULT_CONTEXT"
        };
        assert!(
            text.contains(&format!(
                "{tag} {} {} {}",
                fault.pc, fault.issue_cycle, fault.ready_cycle
            )),
            "{name}: {text}"
        );
        assert!(
            text.contains(&format!("CYCLES {}\n", m.cycle)),
            "{name}: cycles"
        );
        for (n, v) in m.r.iter().enumerate() {
            assert!(text.contains(&format!("REG {n} {v}\n")), "{name}: r{n}");
        }
        for (n, v) in m.b.iter().enumerate() {
            assert!(text.contains(&format!("BREG {n} {v}\n")), "{name}: b{n}");
        }
        for (n, v) in m.ls.as_chunks::<8>().0.iter().enumerate() {
            assert!(
                text.contains(&format!("MEM {n} {}\n", u64::from_le_bytes(*v))),
                "{name}: memory {n}"
            );
        }
        if repair.is_some() {
            assert!(
                text.contains(&format!("CAUSE {}\n", fault.cause as u8)),
                "{name}: cause"
            );
            for (n, v) in saved_r.iter().enumerate() {
                assert!(
                    text.contains(&format!("SAVED_REG {n} {v}\n")),
                    "{name}: saved r{n}"
                );
            }
            for (n, v) in saved_b.iter().enumerate() {
                assert!(
                    text.contains(&format!("SAVED_BREG {n} {v}\n")),
                    "{name}: saved b{n}"
                );
            }
            for (n, v) in saved_memory.as_chunks::<8>().0.iter().enumerate() {
                assert!(
                    text.contains(&format!("SAVED_MEM {n} {}\n", u64::from_le_bytes(*v))),
                    "{name}: saved memory {n}"
                );
            }
        } else {
            assert!(text.contains(&format!(
                "FAULT_CONTEXT {} {} {} {}\n",
                fault.pc, fault.issue_cycle, fault.ready_cycle, fault.cause as u8
            )));
        }
    }
}
