// Exact integer evaluation of the RTL polynomial's rounding enclosure.
#include <algorithm>
#include <array>
#include <charconv>
#include <cstdint>
#include <fstream>
#include <iostream>
#include <string_view>
#include <thread>
#include <vector>

using Word = std::uint64_t;
using Product = unsigned __int128;
constexpr Word one = Word{1} << 62;
constexpr Word error_bound = 16;

Word qmul(Word a, Word b) {
    return Word((Product(a) * b) >> 62);
}

std::uint32_t pack(Word significand, int exponent) {
    const int cut = exponent < -126 ? 62 - 149 - exponent : 62 - 23;
    const Word kept = significand >> cut;
    const Word midpoint = Word{1} << (cut - 1);
    const Word residue = significand & ((midpoint << 1) - 1);
    const auto rounded = std::uint32_t(kept + (residue > midpoint || (residue == midpoint && (kept & 1))));
    return exponent < -126 ? rounded : (std::uint32_t(exponent + 126) << 23) + rounded;
}

bool ambiguous(std::uint32_t magnitude, bool negative,
               const std::array<Word, 256> &table, const std::array<Word, 8> &coefficients) {
    const int shift = 150 - int(magnitude >> 23);
    const Word mantissa = (magnitude & 0x7fffff) | 0x800000;
    const auto whole = int(mantissa >> shift);
    const Word rest = mantissa & ((Word{1} << shift) - 1);
    if (rest == 0) return false; // An exact power of two.
    const int floor = negative ? -whole - 1 : whole;
    const Word fractional = rest << (62 - shift);
    const Word fraction = negative ? one - fractional : fractional;
    const Word residual = fraction & ((Word{1} << 54) - 1);

    Word polynomial = coefficients.back();
    for (int i = 6; i >= 0; --i) polynomial = coefficients[i] + qmul(residual, polynomial);
    const Word lower = qmul(table[fraction >> 54], polynomial);
    return pack(lower, floor) != pack(lower + error_bound, floor);
}

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    std::ifstream input(argv[1]);
    input >> std::hex;
    std::array<Word, 256> table{};
    std::array<Word, 8> coefficients{};
    for (auto &value : table) if (!(input >> value)) return 2;
    for (auto &value : coefficients) if (!(input >> value)) return 2;
    unsigned count;
    const std::string_view workers(argv[2]);
    const auto [end, ec] = std::from_chars(workers.begin(), workers.end(), count);
    if (end != workers.end() || ec != std::errc{} || count == 0 || count > 64) return 2;

    constexpr std::uint32_t first = 0x32800001;
    constexpr std::uint32_t positive = 0x43000000 - first;
    constexpr std::uint32_t negative = 0x43160000 - first;
    constexpr Word total = Word(positive) + negative;
    std::vector<std::vector<std::uint32_t>> candidates(count);
    std::vector<std::jthread> threads;
    for (unsigned id = 0; id < count; ++id) {
        threads.emplace_back([&, id] {
            const Word begin = total * id / count;
            const Word end = total * (id + 1) / count;
            for (Word index = begin; index < end; ++index) {
                const bool sign = index >= positive;
                const auto magnitude = first + std::uint32_t(sign ? index - positive : index);
                if (ambiguous(magnitude, sign, table, coefficients))
                    candidates[id].push_back(magnitude | (sign ? 0x80000000 : 0));
            }
        });
    }
    threads.clear(); // Join before publishing any completeness claim.
    std::cout << "checked " << total << '\n';
    for (const auto &group : candidates)
        for (auto bits : group) std::cout << std::hex << bits << '\n';
}
