#![no_std]
#[unsafe(no_mangle)]
pub extern "C" fn kernel(a: u64, b: u64) -> u64 {
    a.wrapping_mul(b).wrapping_add(a ^ b)
}
