#![no_std]

unsafe extern "C" {
    fn stack_small(
        a: u64,
        b: u64,
        c: u64,
        d: u64,
        e: u64,
        f: u64,
        g: u64,
        h: u64,
        last: i64,
    ) -> u64;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn stack_wide(
    a: u64,
    b: u64,
    c: u64,
    d: u64,
    e: u64,
    f: u64,
    g: u64,
    h: u64,
    signed: i8,
    narrow: u16,
    object: *mut u64,
    flag: bool,
    single: f32,
    delta: i16,
    byte: u8,
    last: u64,
) -> u64 {
    let borrowed = unsafe { core::ptr::read_volatile(object) };
    let inner = unsafe { stack_small(a, b, c, d, e, f, g, h, i64::from(delta)) };
    unsafe { core::ptr::write_volatile(object, borrowed ^ inner) };
    inner
        .wrapping_add(signed as u64)
        .wrapping_add(u64::from(narrow))
        .wrapping_add(u64::from(flag))
        .wrapping_add(u64::from(single.to_bits()))
        .wrapping_add(u64::from(byte))
        .wrapping_add(last)
}
