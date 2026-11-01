#include <stdint.h>
__attribute__((noinline)) static uint64_t mix(uint64_t a, uint64_t b) { return a * 7 + b; }
uint64_t kernel(uint64_t base, uint64_t n) {
    uint64_t *p = (uint64_t *)(uintptr_t)base;
    for (uint64_t i=0; i<n; ++i) p[i] = mix(i, 3);
    uint64_t sum=0;
    for (uint64_t i=0; i<n; ++i) sum += p[i];
    volatile uint32_t local[2];
    local[0] = (uint32_t)sum;
    local[1] = (uint32_t)(sum >> 3);
    return (uint64_t)local[0] + local[1];
}
