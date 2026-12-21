#include <charconv>
#include <cstdint>
#include <iostream>
#include <string>
#include <unordered_map>
#include "output.hpp"
#include "fast.hpp"

int main() {
    binary_output();
    FastInput in;
    const auto n = in.integer();
    std::unordered_map<std::string, std::int64_t> totals;
    totals.reserve(4096);
    for (std::int64_t i = 0; i < n; ++i) {
        auto line = in.word();
        std::int64_t value;
        const char* end = line.data() + line.size();
        auto parsed = std::from_chars(line.data() + 9, end, value);
        if (parsed.ec != std::errc{} || parsed.ptr != end) return 1;
        line.resize(8);
        totals[line] += value;
    }
    std::int64_t checksum = totals.size();
    for (const auto& [key, total] : totals) {
        auto x = total % 10000019;
        checksum += x * x;
    }
    std::cout << checksum << '\n';
}
