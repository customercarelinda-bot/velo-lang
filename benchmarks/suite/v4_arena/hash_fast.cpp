#include "output.hpp"
#include "fast.hpp"
#include <cstdint>
#include <iostream>
#include <unordered_map>

int main() {
    binary_output();
    FastInput in;
    const auto n = in.integer();
    auto state = in.integer();
    std::unordered_map<std::int64_t, std::int64_t> table;
    table.max_load_factor(0.75f);
    table.reserve(262144);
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
