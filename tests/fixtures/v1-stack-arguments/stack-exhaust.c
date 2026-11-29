typedef unsigned long word;
extern word stack_wide(word, word, word, word, word, word, word, word,
                       signed char, unsigned short, volatile word *, _Bool,
                       float, short, unsigned char, word);
volatile word index = 7;

word entry(void) {
    /* The fixed frame leaves 32 bytes, short of the 64-byte outgoing area. */
    volatile word object[31736] __attribute__((aligned(32)));
    word slot = index & 31;
    object[slot] = 11;
    return stack_wide(1, 2, 3, 4, 5, 6, 7, 8, -7, 60000, &object[slot],
                      1, -0.0f, -99, 0xee, 0x8899aabbccddeefful);
}
