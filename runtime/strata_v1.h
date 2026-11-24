#ifndef STRATA_V1_H
#define STRATA_V1_H

/* V1 compiler builtins. Vector operands address 32-byte-aligned local buffers.
 * Floating arguments and results use IEEE binary32 bits in the low 32 bits.
 * Global addresses are tagged V1 addresses, not C pointers. */
typedef __UINT64_TYPE__ strata_u64;

/* Return byte_offset & mask and keep the mask in the emitted instruction stream. */
strata_u64 __strata_v1_window_offset(strata_u64 byte_offset, strata_u64 mask);
strata_u64 __strata_v1_f32_fma(strata_u64 acc, strata_u64 a, strata_u64 b);
void __strata_v1_f32x8_fma(void *acc, const void *a, const void *b);
strata_u64 __strata_v1_f32x8_sum(const void *acc);
void __strata_v1_i32x8_mac(void *acc, const void *right, strata_u64 coefficient);
void __strata_v1_copy32(void *destination, const void *source);
strata_u64 __strata_v1_varint_len(strata_u64 low, strata_u64 high);
strata_u64 __strata_v1_varint_decode(strata_u64 low, strata_u64 high);
strata_u64 __strata_v1_crc32c(strata_u64 crc, strata_u64 word);
void __strata_v1_aesenc(void *state, const void *round_key);
void __strata_v1_aesenclast(void *state, const void *round_key);
void __strata_v1_dma_copy(strata_u64 destination, strata_u64 source, strata_u64 bytes);
/* Consume the same literal tag before accessing an incoming buffer. */
void __strata_v1_dma_get_start(void *destination, strata_u64 source, strata_u64 bytes, strata_u64 tag);
void __strata_v1_dma_wait(strata_u64 tag);
/* The host keeps this DRAM range readable and immutable until return.
 * A dominating constant range enables checked prefetch of packed panels. */
void __strata_v1_global_readonly(strata_u64 base, strata_u64 bytes);
strata_u64 __strata_v1_load_global64(strata_u64 address);

#endif
