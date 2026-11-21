#![no_std]
#[path = "../../runtime/strata_v1.rs"]
mod v1;

use v1::{__strata_v1_window_offset as window, *};

// The installed reference scenario supplies the memory behind these addresses.
unsafe fn read<T>(address: u64) -> T {
    unsafe { (address as *const T).read_volatile() }
}
unsafe fn write<T>(address: u64, value: T) {
    unsafe { (address as *mut T).write_volatile(value) }
}

#[unsafe(no_mangle)]
pub extern "C" fn dot() -> u64 {
    unsafe {
        let n = read::<u64>(0x4000) & 31;
        write(0x4300, 0u64);
        write(0x4308, 0u64);
        write(0x4310, 0u64);
        write(0x4318, 0u64);
        let mut i = 0;
        while i + 8 <= n {
            __strata_v1_f32x8_fma(
                0x4300 as *mut u32,
                (0x4100 + window(4 * i, 96)) as *const u32,
                (0x4200 + window(4 * i, 96)) as *const u32,
            );
            i += 8;
        }
        let mut sum = __strata_v1_f32x8_sum(0x4300 as *const u32);
        while i < n {
            sum = __strata_v1_f32_fma(
                sum,
                u64::from(read::<u32>(0x4100 + window(4 * i, 124))),
                u64::from(read::<u32>(0x4200 + window(4 * i, 124))),
            );
            i += 1;
        }
        write(0x4400, sum as u32);
        sum
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn matmul() -> u64 {
    unsafe {
        let rows = read::<u64>(0x5000) & 3;
        let depth = read::<u64>(0x5008) & 3;
        for row in 0..rows {
            for tile in 0..2 {
                write(0x5400, 0u64);
                write(0x5408, 0u64);
                write(0x5410, 0u64);
                write(0x5418, 0u64);
                for k in 0..depth {
                    let right = (0x5200 + window(64 * k + 32 * tile, 224)) as *const u32;
                    let left = read::<u32>(0x5100 + window(16 * row + 4 * k, 60));
                    __strata_v1_i32x8_mac(0x5400 as *mut u32, right, u64::from(left));
                }
                let output = 0x5500 + window(64 * row, 192);
                if tile == 0 {
                    __strata_v1_copy32(output as *mut u32, 0x5400 as *const u32);
                } else {
                    write(output + 32, read::<u64>(0x5400));
                }
            }
        }
        rows
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn varint() -> u64 {
    unsafe {
        let end = read::<u64>(0x6000) & 63;
        let (mut at, mut count) = (0, 0);
        while at < end && count < 8 {
            let available = end - at;
            let base = 0x6100 + window(at, 56);
            let shift = 8 * (at & 7);
            let mut lo = read::<u64>(base);
            let mut hi = read::<u64>(base + 8);
            if shift != 0 {
                lo = (lo >> shift) | (hi << (64 - shift));
                hi = (hi >> shift) | (read::<u64>(base + 16) << (64 - shift));
            }
            let length = __strata_v1_varint_len(lo, hi);
            if length > available {
                return u64::MAX;
            }
            let value = __strata_v1_varint_decode(lo, hi);
            write(0x6200 + window(16 * count, 112), value);
            write(0x6208 + window(16 * count, 112), length);
            at += length;
            count += 1;
        }
        count
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn crc() -> u64 {
    unsafe {
        let n = read::<u64>(0x7000) & 15;
        let mut crc = u32::MAX;
        let mut i = 0;
        if n >= 8 {
            crc = __strata_v1_crc32c(u64::from(crc), read(0x7100)) as u32;
            i = 8;
        }
        while i < n {
            crc ^= u32::from(read::<u8>(0x7100 + window(i, 15)));
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0x82f63b78 & 0u32.wrapping_sub(crc & 1));
            }
            i += 1;
        }
        u64::from(!crc)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn aes() -> u64 {
    unsafe {
        let blocks = read::<u64>(0x7200) & 3;
        if blocks == 0 || blocks > 2 {
            return 0;
        }
        let state = 0x7400 as *mut u64;
        for word in 0..4 {
            let offset = window(8 * word, 24);
            let input = if word < 2 * blocks {
                read::<u64>(0x7300 + offset)
            } else {
                0
            };
            write(0x7400 + offset, input ^ read::<u64>(0x7500 + offset));
        }
        for round in 1..10 {
            __strata_v1_aesenc(state, (0x7500 + window(32 * round, 480)) as *const u64);
        }
        __strata_v1_aesenclast(state, 0x7640 as *const u64);
        for word in 0..2 * blocks {
            write(
                0x7800 + window(8 * word, 24),
                read::<u64>(0x7400 + window(8 * word, 24)),
            );
        }
        blocks
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn dma_copy() -> u64 {
    unsafe {
        let mode = read::<u64>(0x8000);
        if mode & 3 == 0 {
            __strata_v1_dma_copy(544, 512, 0);
        } else if mode & 1 != 0 {
            __strata_v1_dma_copy(544, 512, 96);
        } else {
            __strata_v1_dma_copy(1024, 512, 96);
        }
        mode
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pointer_chase() -> u64 {
    unsafe {
        let mut link = read::<u64>(0x9000);
        let mut remaining = read::<u64>(0x9008) & 7;
        let mut digest = 0;
        while remaining != 0 {
            let pointer = window(link, 56);
            if pointer == 0 {
                break;
            }
            digest ^= pointer;
            link = __strata_v1_load_global64(pointer);
            remaining -= 1;
        }
        digest
    }
}
