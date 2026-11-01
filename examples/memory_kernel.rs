#![no_std]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kernel(base:u64,n:u64)->u64 {
    let p=base as *mut u64;
    for i in 0..n { unsafe { p.add(i as usize).write(i.wrapping_mul(7).wrapping_add(3)); } }
    let mut sum=0u64;
    for i in 0..n { sum=sum.wrapping_add(unsafe { p.add(i as usize).read() }); }
    sum
}
