//! Reference V1 compiler builtins for freestanding Rust.
//!
//! Vector operands must address valid, 32-byte-aligned local buffers. Floating
//! scalars carry binary32 bits in their low 32 bits. Global addresses are
//! tagged V1 byte addresses. DMA copy and global load consume their own waits.
#![allow(dead_code)]

unsafe extern "C" {
    /// Return byte_offset & mask, retaining the mask in the emitted code.
    pub fn __strata_v1_window_offset(byte_offset: u64, mask: u64) -> u64;
    pub fn __strata_v1_f32_fma(acc: u64, a: u64, b: u64) -> u64;
    pub fn __strata_v1_f32x8_fma(acc: *mut u32, a: *const u32, b: *const u32);
    pub fn __strata_v1_f32x8_sum(acc: *const u32) -> u64;
    pub fn __strata_v1_i32x8_mac(acc: *mut u32, right: *const u32, coefficient: u64);
    pub fn __strata_v1_copy32(destination: *mut u32, source: *const u32);
    pub fn __strata_v1_varint_len(low: u64, high: u64) -> u64;
    pub fn __strata_v1_varint_decode(low: u64, high: u64) -> u64;
    pub fn __strata_v1_crc32c(crc: u64, word: u64) -> u64;
    pub fn __strata_v1_aesenc(state: *mut u64, round_key: *const u64);
    pub fn __strata_v1_aesenclast(state: *mut u64, round_key: *const u64);
    pub fn __strata_v1_dma_copy(destination: u64, source: u64, bytes: u64);
    pub fn __strata_v1_dma_get_start(destination: *mut u32, source: u64, bytes: u64, tag: u64);
    pub fn __strata_v1_dma_wait(tag: u64);
    /// The host keeps this DRAM range readable and immutable until return.
    pub fn __strata_v1_global_readonly(base: u64, bytes: u64);
    pub fn __strata_v1_load_global64(address: u64) -> u64;
}
