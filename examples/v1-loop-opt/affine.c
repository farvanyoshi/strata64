#include "../../runtime/strata_v1.h"

typedef unsigned int U32;
typedef strata_u64 U64;

#define AFFINE(name, lower, extent, row0, row1)                            \
    U64 name(void) {                                                      \
        U64 n = (*(volatile const U64 *)0x5000) & 31;                     \
        if (n > 24) return 0;                                             \
        __strata_v1_global_readonly(lower, extent);                        \
        U32 a = *(volatile const U32 *)0x5100;                            \
        U32 b = *(volatile const U32 *)0x5104;                            \
        U32 *out = (U32 *)0x5500;                                         \
        U64 stride = (*(volatile const U64 *)0x5008 & 1) ? 160 : 112;    \
        (void)stride;                                                     \
        for (U64 j = 0; j < n; ++j) {                                     \
            U64 offset = (j & 6) * 4;                                    \
            U64 shift = (j & 1) * 32;                                     \
            U32 x = (U32)(__strata_v1_load_global64((row0) + offset) >> shift); \
            U32 y = (U32)(__strata_v1_load_global64((row1) + offset) >> shift); \
            out[j] = a * x + b * y;                                       \
        }                                                                \
        return n;                                                        \
    }

AFFINE(row_major, 512, 256, 512 + (j >> 3) * 32, 640 + (j >> 3) * 32)
AFFINE(reverse_rows, 512, 256, 640 + (j >> 3) * 32, 512 + (j >> 3) * 32)
AFFINE(padded_panels, 512, 264, 512 + (j >> 3) * 96, 552 + (j >> 3) * 96)
AFFINE(reverse_panels, 512, 256, 576 - (j >> 3) * 32, 704 - (j >> 3) * 32)
AFFINE(runtime_stride, 512, 256, 512 + (j >> 3) * 32, 512 + stride + (j >> 3) * 32)
AFFINE(short_affine, 512, 223, 512 + (j >> 3) * 32, 640 + (j >> 3) * 32)
AFFINE(nonlinear, 512, 320, 512 + (j >> 3) * (j >> 3) * 32, 640 + (j >> 3) * 32)
AFFINE(runtime_short, 512, 208, 512 + (j >> 3) * 32, 512 + stride + (j >> 3) * 32)
