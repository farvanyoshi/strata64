typedef struct { _Alignas(32) float lanes[8]; } block;
typedef struct { block head; float tail[3]; } input;
typedef union { float f; unsigned i; } bits;
__attribute__((noinline))
void products8(block *restrict out, const block *restrict a, const block *restrict b) {
    out = __builtin_assume_aligned(out, 32);
    a = __builtin_assume_aligned(a, 32);
    b = __builtin_assume_aligned(b, 32);
    for (unsigned i = 0; i < 8; ++i) out->lanes[i] = a->lanes[i] * b->lanes[i];
}
unsigned long entry(void) {
    unsigned long n = *(const volatile unsigned long *)0x4000 & 11;
    const input *a = (const input *)0x4100;
    const input *b = (const input *)0x4200;
    block *products = (block *)0x4300;
    float sum = 0;
    if (n >= 8) {
        products8(products, &a->head, &b->head);
        for (unsigned i = 0; i < 8; ++i)
            sum += products->lanes[i];
    }
    unsigned tail = n & 3;
    if (n >= 8) {
        for (unsigned i = 0; i < 3; ++i)
            if (i < tail) sum += a->tail[i] * b->tail[i];
    } else {
        for (unsigned i = 0; i < 3; ++i)
            if (i < tail) sum += a->head.lanes[i] * b->head.lanes[i];
    }
    return ((bits){ .f = sum }).i;
}
