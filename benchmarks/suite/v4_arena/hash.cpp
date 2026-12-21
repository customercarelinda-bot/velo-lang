#include "output.hpp"
#include <cstdint>
#include <iostream>
#include <unordered_map>

int main() {
    binary_output();
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    std::int64_t n;
    std::cin >> n;
    std::int64_t state;
    std::cin >> state;
    std::unordered_map<std::int64_t, std::int64_t> table;
    std::int64_t total = 0;
    for (std::int64_t i = 0; i < n; ++i) {
        state = state * 48271 % 2147483647;
        table[state % 262144] = i + 1;
        state = state * 48271 % 2147483647;
        auto hit = table.find(state % 262144);
        if (hit != table.end())
            total += hit->second;
    }
    std::cout << total << '\n';
}
