#include "../runtime/strata.h"
uint64_t kernel(uint64_t bytes, uint64_t alignment) {
    strata_arena arena;
    if (!strata_arena_init(&arena,__strata_global_end(),__strata_frame_base())) return 999;
    uint8_t *p=(uint8_t *)strata_alloc(&arena,bytes,alignment);
    if (!p) return 0;
    strata_memset(p,7,(size_t)bytes);
    uint64_t sum=0;
    for (uint64_t i=0;i<bytes;i++) sum+=p[i];
    return sum;
}
