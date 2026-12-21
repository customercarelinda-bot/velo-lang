#include <charconv>
#include <cstdint>
#include <iostream>
#include <string>
#include <unordered_map>
#include "output.hpp"

int main() {
    binary_output();
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    std::unordered_map<std::string, std::int64_t> totals;
    int n;
    std::cin >> n;
    std::string line;
    for (int i = 0; i < n; ++i) {
        std::cin >> line;
        std::int64_t value;
        const char* end = line.data() + line.size();
        auto parsed = std::from_chars(line.data() + 9, end, value);
        if (parsed.ec != std::errc{} || parsed.ptr != end) return 1;
        totals[line.substr(0, 8)] += value;
    }
    std::int64_t checksum = totals.size();
    for (const auto& [key, total] : totals) {
        auto x = total % 10000019;
        checksum += x * x;
    }
    std::cout << checksum << '\n';
}
