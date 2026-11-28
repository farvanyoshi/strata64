typedef unsigned long word;
word stack_small(word a, word b, word c, word d, word e, word f, word g, word h, long last) {
    return a + 2*b + 3*c + 4*d + 5*e + 6*f + 7*g + 8*h + (word)last + 23;
}
