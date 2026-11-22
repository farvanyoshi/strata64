#![no_std]
#[path = "../../runtime/strata_v1.rs"]
mod v1;

use v1::*;

unsafe fn read<T>(address: u64) -> T {
    unsafe { (address as *const T).read_volatile() }
}

unsafe fn write<T>(address: u64, value: T) {
    unsafe { (address as *mut T).write_volatile(value) };
}

#[inline(always)]
unsafe fn tile(right: u64, column: u64) {
    unsafe {
        let left = 0x5100;
        let dst = 0x5500 + column;
        write(0x5400, 0u64);
        write(0x5408, 0u64);
        write(0x5410, 0u64);
        write(0x5418, 0u64);
        __strata_v1_i32x8_mac(
            0x5400 as *mut u32,
            right as *const u32,
            u64::from(read::<u32>(left)),
        );
        __strata_v1_i32x8_mac(
            0x5400 as *mut u32,
            (right + 32) as *const u32,
            u64::from(read::<u32>(left + 4)),
        );
        if column == 0 {
            __strata_v1_copy32(dst as *mut u32, 0x5400 as *const u32);
        } else {
            write(dst, read::<u64>(0x5400));
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn entry() -> u64 {
    unsafe {
        if read::<u64>(0x5000) & 1 == 0 {
            return 0;
        }
        __strata_v1_dma_get_start(0x5200 as *mut u32, 512, 64, 0);
        __strata_v1_dma_get_start(0x5280 as *mut u32, 576, 64, 1);
        __strata_v1_dma_wait(0);
        tile(0x5200, 0);
        __strata_v1_dma_wait(1);
        tile(0x5280, 32);
        2
    }
}
