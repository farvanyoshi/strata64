typedef unsigned long word;
volatile word depth = 3;
volatile word log_value;

__attribute__((noinline))
word descend(word n, word a, word b, word c, word d, word e, word f, word g,
             word h, word i, word j, word k, word l, word m, word o, word p,
             word tally) {
    if (!n) return a+b+c+d+e+f+g+h+i+j+k+l+m+o+p+tally;
    word child = descend(n - 1, a, b, c, d, e, f, g, h, i, j, k, l, m, o, p,
                         tally + 1);
    log_value = log_value * 11 + n;
    return child + n;
}

word entry(void) {
    word answer = descend(depth, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
                          13, 14, 15, 16, 17);
    return answer + log_value;
}
