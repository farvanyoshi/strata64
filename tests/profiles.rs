use strata64::{asm, elf, isa, profile::Profile};
#[test]
fn built_in_profile_contracts_are_consistent() {
    for profile in [
        Profile::Reference,
        Profile::IntegerIssue,
        Profile::ScalarCore,
    ] {
        assert_eq!(Profile::parse(profile.name()).unwrap(), profile);
        assert_eq!(Profile::from_id(profile.id()).unwrap(), profile);
        if let Some(names) = profile.instructions() {
            let mut unique = std::collections::BTreeSet::new();
            for name in names {
                assert!(unique.insert(name));
                isa::op(name).unwrap();
            }
        }
    }
    assert_ne!(
        Profile::IntegerIssue.fingerprint(),
        Profile::ScalarCore.fingerprint()
    );
    assert!(Profile::parse("untrusted-target").is_err());
    assert!(Profile::from_id(42).is_err());
}
#[test]
fn targets_reject_unsupported_code_even_when_unreachable() {
    let multiply = asm::assemble("{ mul r8 = r0, r0 }\n{ nop.n 2 }\n{ halt }").unwrap();
    assert!(Profile::Reference.verify(&multiply).is_ok());
    assert!(Profile::ScalarCore.verify(&multiply).is_ok());
    assert!(Profile::IntegerIssue.verify(&multiply).is_err());
    let crypto = asm::assemble("{ halt }\n{ clmul r8 = r0, r0 }\n{ nop.n 1 }\n{ halt }").unwrap();
    assert!(Profile::Reference.verify(&crypto).is_ok());
    assert!(Profile::ScalarCore.verify(&crypto).is_err());
    let invalid = elf::pack_for(&crypto, Profile::ScalarCore);
    assert!(elf::unpack(&invalid).unwrap_err().contains("unsupported"));
}
#[test]
fn executable_target_binding_and_fingerprint_are_enforced() {
    let words = asm::assemble("{ movi r8 = 7 }\n{ halt }").unwrap();
    for profile in [
        Profile::Reference,
        Profile::IntegerIssue,
        Profile::ScalarCore,
    ] {
        let b = elf::pack_for(&words, profile);
        let (decoded, bound) = elf::inspect(&b).unwrap();
        assert_eq!(decoded, words);
        assert_eq!(bound, profile);
        for index in [136, 137, 144, 145, 151, 152] {
            let mut bad = b.clone();
            bad[index] ^= 1;
            assert!(elf::unpack(&bad).is_err(), "{profile:?} offset {index}");
        }
    }
    // Existing reference-scalar files use zero for both new metadata fields.
    let b = elf::pack(&words);
    assert_eq!(&b[136..152], &[0u8; 16]);
    assert_eq!(elf::unpack(&b).unwrap(), words);
}
#[test]
fn reduced_capacity_has_a_distinct_contract() {
    assert_eq!(Profile::ScalarCore.local_bytes(), 524288);
    assert_eq!(Profile::ScalarCore.code_bytes(), 131072);
    assert_eq!(Profile::ScalarCoreTest.local_bytes(), 1024);
    assert_eq!(Profile::ScalarCoreTest.code_bytes(), 4096);
    assert_ne!(
        Profile::ScalarCore.fingerprint(),
        Profile::ScalarCoreTest.fingerprint()
    );
    let source = "{ nop.n 1 }\n".repeat(1024) + "{ halt }";
    let words = asm::assemble(&source).unwrap();
    assert!(Profile::ScalarCore.verify(&words).is_ok());
    assert!(
        Profile::ScalarCoreTest
            .verify(&words)
            .unwrap_err()
            .contains("capacity")
    );
    assert!(elf::unpack(&elf::pack_for(&words, Profile::ScalarCoreTest)).is_err());
}
