typedef unsigned long word;
extern word stack_wide(word, word, word, word, word, word, word, word,
                       signed char, unsigned short, volatile word *, _Bool,
                       float, short, unsigned char, word);
volatile word seed = 5;

word entry(void) {
    word live = seed;
    volatile word object = 11;
    word result = stack_wide(1, 2, 3, 4, 5, 6, 7, 8, -7, 60000, &object,
                             1, -0.0f, -99, 0xee, 0x8899aabbccddeefful);
    return result + object + live;
}
