#include <stdint.h>

uint64_t shared_bias = 5;
extern uint64_t rust_mix(uint64_t a, uint64_t b);

uint64_t kernel(uint64_t a, uint64_t b) {
    uint64_t first = rust_mix(a, b);
    return first + rust_mix(b, a) + shared_bias;
}
