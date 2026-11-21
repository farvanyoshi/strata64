#include "../../runtime/strata_v1.h"

typedef __UINT32_TYPE__ U32;
typedef unsigned char U8;
typedef strata_u64 U64;

/* The reference harness seeds these local buffers before entry. */
#define READ(T, address) (*(volatile const T *)(address))
#define WINDOW(offset, mask) __strata_v1_window_offset((offset), (mask))
#define WRITE(T, address, value) (*(volatile T *)(address) = (value))

U64 dot(void) {
    U64 n = READ(U64, 0x4000) & 31;
    U32 *acc = (U32 *)0x4300;
    WRITE(U64, 0x4300, 0);
    WRITE(U64, 0x4308, 0);
    WRITE(U64, 0x4310, 0);
    WRITE(U64, 0x4318, 0);
    U64 i = 0;
    for (; i + 8 <= n; i += 8)
        __strata_v1_f32x8_fma(acc, (const U32 *)(0x4100 + WINDOW(4 * i, 96)), (const U32 *)(0x4200 + WINDOW(4 * i, 96)));
    U64 sum = __strata_v1_f32x8_sum(acc);
    for (; i < n; ++i)
        sum = __strata_v1_f32_fma(sum, READ(U32, 0x4100 + WINDOW(4 * i, 124)), READ(U32, 0x4200 + WINDOW(4 * i, 124)));
    WRITE(U32, 0x4400, (U32)sum);
    return sum;
}

U64 matmul(void) {
    U64 rows = READ(U64, 0x5000) & 3;
    U64 depth = READ(U64, 0x5008) & 3;
    for (U64 row = 0; row < rows; ++row) {
        for (U64 tile = 0; tile < 2; ++tile) {
            WRITE(U64, 0x5400, 0);
            WRITE(U64, 0x5408, 0);
            WRITE(U64, 0x5410, 0);
            WRITE(U64, 0x5418, 0);
            for (U64 k = 0; k < depth; ++k) {
                const U32 *right = (const U32 *)(0x5200 + WINDOW(64 * k + 32 * tile, 224));
                U32 left = READ(U32, 0x5100 + WINDOW(16 * row + 4 * k, 60));
                __strata_v1_i32x8_mac((U32 *)0x5400, right, left);
            }
            U64 output = 0x5500 + WINDOW(64 * row, 192);
            if (tile == 0)
                __strata_v1_copy32((void *)output, (const void *)0x5400);
            else
                WRITE(U64, output + 32, READ(U64, 0x5400));
        }
    }
    return rows;
}

U64 varint(void) {
    U64 end = READ(U64, 0x6000) & 63;
    U64 at = 0, count = 0;
    while (at < end && count < 8) {
        U64 available = end - at;
        U64 base = 0x6100 + WINDOW(at, 56);
        U64 shift = 8 * (at & 7);
        U64 lo = READ(U64, base), hi = READ(U64, base + 8);
        if (shift != 0) {
            lo = (lo >> shift) | (hi << (64 - shift));
            hi = (hi >> shift) | (READ(U64, base + 16) << (64 - shift));
        }
        U64 length = __strata_v1_varint_len(lo, hi);
        if (length > available)
            return (U64)-1;
        U64 value = __strata_v1_varint_decode(lo, hi);
        WRITE(U64, 0x6200 + WINDOW(16 * count, 112), value);
        WRITE(U64, 0x6208 + WINDOW(16 * count, 112), length);
        at += length;
        ++count;
    }
    return count;
}

U64 crc(void) {
    U64 n = READ(U64, 0x7000) & 15;
    U32 crc = 0xffffffffU;
    U64 i = 0;
    if (n >= 8) {
        crc = (U32)__strata_v1_crc32c(crc, READ(U64, 0x7100));
        i = 8;
    }
    for (; i < n; ++i) {
        crc ^= READ(U8, 0x7100 + WINDOW(i, 15));
        for (U64 bit = 0; bit < 8; ++bit)
            crc = (crc >> 1) ^ (0x82f63b78U & (0U - (crc & 1U)));
    }
    return ~crc;
}

U64 aes(void) {
    U64 blocks = READ(U64, 0x7200) & 3;
    if (blocks == 0 || blocks > 2)
        return 0;
    U64 *state = (U64 *)0x7400;
    for (U64 word = 0; word < 4; ++word) {
        U64 offset = WINDOW(8 * word, 24);
        U64 input = word < 2 * blocks ? READ(U64, 0x7300 + offset) : 0;
        WRITE(U64, 0x7400 + offset, input ^ READ(U64, 0x7500 + offset));
    }
    for (U64 round = 1; round < 10; ++round)
        __strata_v1_aesenc(state, (const U64 *)(0x7500 + WINDOW(32 * round, 480)));
    __strata_v1_aesenclast(state, (const U64 *)0x7640);
    for (U64 word = 0; word < 2 * blocks; ++word)
        WRITE(U64, 0x7800 + WINDOW(8 * word, 24), READ(U64, 0x7400 + WINDOW(8 * word, 24)));
    return blocks;
}

U64 dma_copy(void) {
    U64 mode = READ(U64, 0x8000);
    if (!(mode & 3))
        __strata_v1_dma_copy(544, 512, 0);
    else if (mode & 1)
        __strata_v1_dma_copy(544, 512, 96);
    else
        __strata_v1_dma_copy(1024, 512, 96);
    return mode;
}

U64 pointer_chase(void) {
    U64 link = READ(U64, 0x9000);
    U64 remaining = READ(U64, 0x9008) & 7;
    U64 digest = 0;
    while (remaining != 0) {
        U64 pointer = WINDOW(link, 56);
        if (!pointer)
            break;
        digest ^= pointer;
        link = __strata_v1_load_global64(pointer);
        --remaining;
    }
    return digest;
}
