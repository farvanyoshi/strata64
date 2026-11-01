// Restricted bridge: 64-bit integer arguments and return, no host ABI pointers.
unsigned long kernel(unsigned long a, unsigned long b) {
    unsigned long product = a * b;
    return product + (a ^ b);
}
