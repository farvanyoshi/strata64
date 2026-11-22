#include "../../runtime/strata_v1.h"
typedef __UINT32_TYPE__ U32;
typedef strata_u64 U64;
#define READ(T, address) (*(volatile const T *)(address))
#define WRITE(T, address, value) (*(volatile T *)(address) = (value))

static void tile(U64 right, U64 column) {
    U64 left = 0x5100;
    U64 dst = 0x5500 + column;
    WRITE(U64, 0x5400, 0);
    WRITE(U64, 0x5408, 0);
    WRITE(U64, 0x5410, 0);
    WRITE(U64, 0x5418, 0);
    __strata_v1_i32x8_mac((void *)0x5400, (const void *)right, READ(U32, left));
    __strata_v1_i32x8_mac((void *)0x5400, (const void *)(right + 32), READ(U32, left + 4));
    if (column == 0) __strata_v1_copy32((void *)dst, (const void *)0x5400);
    else WRITE(U64, dst, READ(U64, 0x5400));
}

U64 entry(void) {
    if (!(READ(U64, 0x5000) & 1)) return 0;
    __strata_v1_dma_get_start((void *)0x5200, 512, 64, 0);
    __strata_v1_dma_get_start((void *)0x5280, 576, 64, 1);
    __strata_v1_dma_wait(0);
    tile(0x5200, 0);
    __strata_v1_dma_wait(1);
    tile(0x5280, 32);
    return 2;
}
