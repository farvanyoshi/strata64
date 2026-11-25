#![no_std]
#[path = "../../runtime/strata_v1.rs"]
mod runtime;
use runtime::{__strata_v1_global_readonly, __strata_v1_load_global64};

macro_rules! affine {
    ($name:ident, $lower:expr, $extent:expr, $j:ident, $stride:ident, $row0:expr, $row1:expr) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name() -> u64 {
            let n = unsafe { (0x5000 as *const u64).read_volatile() } & 31;
            if n > 24 {
                return 0;
            }
            unsafe { __strata_v1_global_readonly($lower, $extent) };
            let a = unsafe { (0x5100 as *const u32).read_volatile() };
            let b = unsafe { (0x5104 as *const u32).read_volatile() };
            let out = 0x5500 as *mut u32;
            let $stride = if unsafe { (0x5008 as *const u64).read_volatile() } & 1 == 0 {
                112
            } else {
                160
            };
            let _ = $stride;
            let mut $j = 0u64;
            while $j < n {
                let offset = ($j & 6) * 4;
                let shift = ($j & 1) * 32;
                let x = (unsafe { __strata_v1_load_global64($row0 + offset) } >> shift) as u32;
                let y = (unsafe { __strata_v1_load_global64($row1 + offset) } >> shift) as u32;
                unsafe {
                    out.add($j as usize).write(a.wrapping_mul(x).wrapping_add(b.wrapping_mul(y)))
                };
                $j += 1;
            }
            n
        }
    };
}
affine!(row_major, 512, 256, j, stride, 512 + (j >> 3) * 32, 640 + (j >> 3) * 32);
affine!(reverse_rows, 512, 256, j, stride, 640 + (j >> 3) * 32, 512 + (j >> 3) * 32);
affine!(padded_panels, 512, 264, j, stride, 512 + (j >> 3) * 96, 552 + (j >> 3) * 96);
affine!(reverse_panels, 512, 256, j, stride, 576 - (j >> 3) * 32, 704 - (j >> 3) * 32);
affine!(runtime_stride, 512, 256, j, stride, 512 + (j >> 3) * 32, 512 + stride + (j >> 3) * 32);
affine!(short_affine, 512, 223, j, stride, 512 + (j >> 3) * 32, 640 + (j >> 3) * 32);
affine!(nonlinear, 512, 320, j, stride, 512 + (j >> 3) * (j >> 3) * 32, 640 + (j >> 3) * 32);
affine!(runtime_short, 512, 208, j, stride, 512 + (j >> 3) * 32, 512 + stride + (j >> 3) * 32);
