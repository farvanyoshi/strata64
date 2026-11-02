use strata64::v1::diagnostic::Cause;
#[test]
fn all_architectural_causes_and_interrupts_have_exact_codes() {
    for n in 1..=27 {
        let c = Cause::from_code(n).unwrap();
        assert_eq!(c as u8, n);
        if n >= 12 {
            assert_eq!(c.interrupt_line(), Some(n - 12));
            assert_eq!(Cause::interrupt(n - 12).unwrap(), c);
        } else {
            assert!(c.interrupt_line().is_none());
        }
    }
    assert!(Cause::from_code(0).is_err());
    assert!(Cause::from_code(28).is_err());
    assert!(Cause::from_code(255).is_err());
    assert!(Cause::interrupt(16).is_err());
    assert!(Cause::interrupt(255).is_err());
    assert_eq!(Cause::Resource as u8, 7);
    assert_eq!(Cause::DoubleFault as u8, 11);
}
