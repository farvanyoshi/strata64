#include "../../runtime/strata_v1.h"

typedef unsigned int U32;
typedef strata_u64 U64;

#define MATRIX(name, range, stride)                                      \
    U64 name(void) {                                                     \
        U64 n = (*(volatile const U64 *)0x5000) & 31;                    \
        if (n > 24) return 0;                                            \
        __strata_v1_global_readonly(512, range);                         \
        U32 a = *(volatile const U32 *)0x5100;                           \
        U32 b = *(volatile const U32 *)0x5104;                           \
        U32 *out = (U32 *)0x5500;                                        \
        for (U64 j = 0; j < n; ++j) {                                    \
            U64 base = 512 + (j >> 3) * 64 + (j & 6) * 4;                \
            U64 shift = (j & 1) * 32;                                    \
            U32 x = (U32)(__strata_v1_load_global64(base) >> shift);      \
            U32 y = (U32)(__strata_v1_load_global64(base + stride) >> shift); \
            out[j] = a * x + b * y;                                      \
        }                                                               \
        return n;                                                        \
    }

MATRIX(matrix, 192, 32)
MATRIX(short_range, 64, 32)
MATRIX(wrapped_range, ~(U64)0, 32)
MATRIX(other_layout, 192, 40)
