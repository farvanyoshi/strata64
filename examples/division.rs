#![no_std]

#[unsafe(no_mangle)]
pub extern "C" fn kernel(a: u64, b: u64) -> u64 {
    // A nonzero divisor avoids requiring a Rust panic implementation.
    let divisor = b | 1;
    (a / divisor).wrapping_mul(13).wrapping_add(a % divisor)
}
