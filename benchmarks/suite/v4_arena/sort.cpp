#include "output.hpp"
#include <cstdint>
#include <iostream>
#include <algorithm>
#include <vector>

int main() {
    binary_output();
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    std::int64_t n;
    std::cin >> n;
    std::vector<std::int64_t> values(n);
    for (auto& x : values)
        std::cin >> x;
    std::sort(values.begin(), values.end());
    std::int64_t checksum = 0;
    for (std::int64_t i = 0; i < n; ++i)
        checksum = (checksum + (i + 1) * (values[i] + 2147483648LL)) % 1000000007;
    std::cout << checksum << '\n';
}
