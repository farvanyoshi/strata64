#![no_std]

unsafe extern "C" {
    fn c_leaf(value: u64) -> u64;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rust_mix(a: u64, b: u64) -> u64 {
    unsafe { c_leaf(a).wrapping_add(b) }
}
