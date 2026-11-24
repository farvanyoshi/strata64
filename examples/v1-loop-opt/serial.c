/* Serial DMA schedule for the same bounded kernel, stack panels and tail. */
#include "../../runtime/strata_v1.h"

typedef strata_u64 U64;
typedef unsigned int U32;
extern void __strata_v1_i32x8_panel_mac(void *, const void *, U64, U64);

U64 serial(void) {
    U64 n = *(volatile const U64 *)0x5000 & 31;
    if (n == 0 || n > 24) return 0;
    U64 a = *(volatile const U32 *)0x5100;
    U64 b = *(volatile const U32 *)0x5104;
    _Alignas(32) U32 panel0[16], panel1[16], sum[8];
    U32 *destination = (U32 *)0x5500;
    U64 column = 0;
    __strata_v1_dma_get_start(panel0, 512, 64, 0);
    __strata_v1_dma_wait(0);
    __strata_v1_i32x8_panel_mac(sum, panel0, a, b);
    if (n > 8) {
        __strata_v1_copy32(destination, sum);
        column = 8;
        __strata_v1_dma_get_start(panel1, 576, 64, 1);
        __strata_v1_dma_wait(1);
        __strata_v1_i32x8_panel_mac(sum, panel1, a, b);
        if (n > 16) {
            __strata_v1_copy32(destination + 8, sum);
            column = 16;
            __strata_v1_dma_get_start(panel0, 640, 64, 0);
            __strata_v1_dma_wait(0);
            __strata_v1_i32x8_panel_mac(sum, panel0, a, b);
        }
    }
    U64 remaining = n - column;
    destination += column;
    if (remaining == 8) {
        __strata_v1_copy32(destination, sum);
    } else {
        for (U64 lane = 0; lane < remaining; ++lane) {
            U64 i = __strata_v1_window_offset(lane, 7);
            destination[i] = sum[i];
        }
    }
    return n;
}
