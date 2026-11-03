use strata64::v1::{assembly, image::InspectedImage, profile::MachineProfile, verify::analyze_v1};
#[path = "support/v1_image.rs"]
mod fixture_support;
#[path = "support/v1_oracle.rs"]
mod oracle;
fn accepted(source: &str) -> (bool, Vec<u32>) {
    let p = MachineProfile::reference();
    let words = assembly::assemble(source, Default::default()).unwrap();
    let file = fixture_support::analysis_image(&words, b"[]", None, &p);
    let image = InspectedImage::parse(&file, &p).unwrap();
    (analyze_v1(&image, &p, &Default::default()).is_ok(), words)
}
fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}
#[test]
fn seeded_reduced_integer_schedules_are_challenged_by_independent_transitions() {
    let mut seed = 0x5354_5241_5441_5631u64;
    let mut positives = 0;
    let mut negatives = 0;
    for case in 0..512 {
        let mut source = String::from("{movi 1,0,16}\n{movi 2,0,16}\n");
        for r in 8..16 {
            let bits = next(&mut seed) % 64;
            source.push_str(&format!("{{movi {r},0,{bits}}}\n"));
        }
        let dma = case % 4 == 0;
        if dma {
            source.push_str("{dma.get 1,0,2 [0]}\n{fence 0,0,0}\n");
        }
        for _ in 0..8 {
            let dst = 8 + (next(&mut seed) % 8) as u8;
            let a = 8 + (next(&mut seed) % 8) as u8;
            let b = 8 + (next(&mut seed) % 8) as u8;
            let op =
                ["add", "sub", "and", "or", "xor", "mul", "mulhu"][next(&mut seed) as usize % 7];
            source.push_str(&format!("{{{op} {dst},{a},{b}}}\n"));
            let n = if case % 2 == 0 {
                4
            } else {
                next(&mut seed) % 4
            };
            if n != 0 {
                source.push_str(&format!("{{nop.n 0,0,{n}}}\n"));
            }
        }
        if dma {
            source.push_str("{dma.wait 0,0,0}\n{ld.lsd 16,1,0}\n");
        }
        source.push_str("{nop.n 0,0,16}\n{halt 0,0,0}");
        let (yes, words) = accepted(&source);
        if yes {
            positives += 1;
            for external in 0..=8 {
                let outcome = oracle::run(&words, external).unwrap_or_else(|error| {
                    panic!("seeded case {case}, external {external}: {error}\n{source}")
                });
                assert!(outcome.cycles > 0 && outcome.issues > 0);
                assert_eq!(outcome.registers[0], 0);
                if dma {
                    assert_eq!(outcome.registers[16], 0x5555_5555_5555_5555);
                }
            }
        } else {
            negatives += 1;
        }
    }
    eprintln!(
        "V1_ORACLE cases=512 accepted={positives} rejected={negatives} schedules={}",
        positives * 9
    );
    assert!(positives >= 256, "{positives}");
    assert!(negatives >= 50, "{negatives}");
}
#[test]
fn minimized_early_read_and_tag_mutations_are_rejected() {
    let minimal = "{mul 8,0,0}\n{mov 9,8,0}\n{nop.n 0,0,16}\n{halt 0,0,0}";
    let (yes, words) = accepted(minimal);
    assert!(!yes);
    assert!(oracle::run(&words, 0).unwrap_err().contains("early"));
    let lease = "{movi 1,0,16}\n{movi 2,0,8}\n{dma.get 1,0,2 [0]}\n{fence 0,0,0}\n{st.lsd 0,1,0}\n{dma.wait 0,0,0}\n{halt 0,0,0}";
    let (yes, words) = accepted(lease);
    assert!(!yes);
    for external in 0..=8 {
        assert!(oracle::run(&words, external).unwrap_err().contains("lease"));
    }
    let valid = lease.replace(
        "{st.lsd 0,1,0}\n{dma.wait 0,0,0}",
        "{dma.wait 0,0,0}\n{st.lsd 0,1,0}",
    );
    let (yes, words) = accepted(&valid);
    assert!(yes);
    for external in 0..=8 {
        oracle::run(&words, external).unwrap();
    }
}

#[test]
fn seeded_encoded_operand_mutations_cannot_hide_unsafe_reduced_transitions() {
    let base=assembly::assemble("{movi 1,0,16}\n{movi 8,0,7}\n{movi 9,0,13}\n{mul 10,8,9}\n{nop.n 0,0,3}\n{add 11,10,8}\n{ld.lsd 12,1,0}\n{nop.n 0,0,16}\n{halt 0,0,0}",Default::default()).unwrap();
    let p = MachineProfile::reference();
    let mut seed = 0x4d55_5441_5445_5631;
    let mut accepted = 0;
    let mut rejected = 0;
    for case in 0..256 {
        let mut words = base.clone();
        let at = next(&mut seed) as usize % (words.len() - 1);
        let bit = next(&mut seed) % 18;
        words[at] ^= 1 << bit;
        if strata64::v1::decode(&words).is_err() {
            rejected += 1;
            continue;
        }
        let file = fixture_support::analysis_image(&words, b"[]", None, &p);
        let image = InspectedImage::parse(&file, &p).unwrap();
        if analyze_v1(&image, &p, &Default::default()).is_ok() {
            accepted += 1;
            oracle::run(&words, 0).unwrap_or_else(|e| {
                panic!("operand mutation {case}, at {at}, bit {bit}: {e}; words={words:08x?}")
            });
        } else {
            rejected += 1;
        }
    }
    assert!(
        accepted >= 50 && rejected >= 50,
        "accepted={accepted}, rejected={rejected}"
    );
    eprintln!("V1_MUTATIONS cases=256 accepted={accepted} rejected={rejected}");
}
