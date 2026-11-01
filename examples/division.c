#include <stdint.h>

uint64_t kernel(uint64_t dividend, uint64_t divisor) {
    uint64_t live = dividend ^ UINT64_C(17);
    return (dividend / divisor) * 13 + (dividend % divisor) + live;
}
