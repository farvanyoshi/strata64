typedef unsigned long U64;
#define COUNT (*(volatile const U64 *)0x4000 & 31)
#define MAP(name, op, dest)                                             \
    U64 name(void) {                                                     \
        U64 n = COUNT;                                                   \
        float *out = (float *)(dest);                                    \
        const float *a = (const float *)0x4100, *b = (const float *)0x4200; \
        for (U64 i = 0; i < n; ++i) out[i] = a[i] op b[i];                \
        return n;                                                        \
    }
MAP(map_add, +, 0x4400)
MAP(map_sub, -, 0x4400)
MAP(map_mul, *, 0x4400)
MAP(misaligned, *, 0x4404)
MAP(overlap, *, 0x4120)

U64 dot(void) {
    U64 n = COUNT;
    const float *a = (const float *)0x4100, *b = (const float *)0x4200;
    float sum = 0.0f;
    for (U64 i = 0; i < n; ++i) sum += a[i] * b[i];
    union { float f; unsigned u; } bits = {.f = sum};
    return bits.u;
}
