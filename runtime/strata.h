#ifndef STRATA_RUNTIME_H
#define STRATA_RUNTIME_H
#include <stddef.h>
#include <stdint.h>
/* Backend-owned, zero-argument layout queries, evaluated in the final inlined
 * entry frame (inline mode), or reserved stack window (direct-call mode).
 * They are not ordinary external calls or host addresses. */
uint64_t __strata_frame_base(void) __attribute__((const));
uint64_t __strata_global_end(void) __attribute__((const));
typedef struct { uint64_t cursor, end; } strata_arena;
static inline int strata_arena_init(strata_arena *a, uint64_t begin, uint64_t end) {
    a->cursor = a->end = 0;
    if (begin < __strata_global_end() || begin > end || end > __strata_frame_base()) return 0;
    a->cursor = begin; a->end = end; return 1;
}
/* Local allocations only. Zero size, invalid alignment or exhaustion return
 * null and leave the cursor unchanged. No deallocation or global heap exists. */
static inline void *strata_alloc(strata_arena *a, uint64_t bytes, uint64_t alignment) {
    if (!bytes || !alignment || alignment > 32 || (alignment & (alignment-1))) return (void *)0;
    if (a->cursor > a->end || a->end > __strata_frame_base()) return (void *)0;
    /* cursor <= frame base <= 512 KiB, so this addition cannot overflow. */
    uint64_t aligned = (a->cursor + alignment-1) & ~(alignment-1);
    if (aligned > a->end || bytes > a->end-aligned) return (void *)0;
    a->cursor = aligned+bytes; return (void *)(uintptr_t)aligned;
}
static inline void *strata_memcpy(void *dst, const void *src, size_t n) {
    return __builtin_memcpy(dst,src,n);
}
static inline void *strata_memmove(void *dst, const void *src, size_t n) {
    return __builtin_memmove(dst,src,n);
}
static inline void *strata_memset(void *dst, int byte, size_t n) {
    return __builtin_memset(dst,byte,n);
}
#endif
