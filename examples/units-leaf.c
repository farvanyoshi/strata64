#include <stdint.h>

extern uint64_t shared_bias;
__attribute__((noinline)) uint64_t c_leaf(uint64_t value) {
    shared_bias += 1;
    return value * 3 + shared_bias;
}
