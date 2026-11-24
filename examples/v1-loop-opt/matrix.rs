#![no_std]
#[path = "../../runtime/strata_v1.rs"]
mod runtime;
use runtime::{__strata_v1_global_readonly, __strata_v1_load_global64};

macro_rules! matrix {
    ($name:ident, $range:expr, $stride:expr) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name() -> u64 {
            let n = unsafe { (0x5000 as *const u64).read_volatile() } & 31;
            if n > 24 {
                return 0;
            }
            unsafe { __strata_v1_global_readonly(512, $range) };
            let a = unsafe { (0x5100 as *const u32).read_volatile() };
            let b = unsafe { (0x5104 as *const u32).read_volatile() };
            let out = 0x5500 as *mut u32;
            let mut j = 0;
            while j < n {
                let base = 512 + (j >> 3) * 64 + (j & 6) * 4;
                let shift = (j & 1) * 32;
                let x = (unsafe { __strata_v1_load_global64(base) } >> shift) as u32;
                let y = (unsafe { __strata_v1_load_global64(base + $stride) } >> shift) as u32;
                unsafe { out.add(j as usize).write(a.wrapping_mul(x).wrapping_add(b.wrapping_mul(y))) };
                j += 1;
            }
            n
        }
    };
}
matrix!(matrix, 192, 32);
matrix!(short_range, 64, 32);
matrix!(wrapped_range, u64::MAX, 32);
matrix!(other_layout, 192, 40);
