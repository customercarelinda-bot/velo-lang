#include "output.hpp"
#include "fast.hpp"
#include <cstdint>
#include <iostream>
#include <algorithm>
#include <vector>

int main() {
    binary_output();
    FastInput in;
    const auto n = in.integer();
    std::vector<std::int64_t> values(n);
    for (auto& x : values)
        x = in.integer();
    std::sort(values.begin(), values.end());
    std::int64_t checksum = 0;
    for (std::int64_t i = 0; i < n; ++i)
        checksum = (checksum + (i + 1) * (values[i] + 2147483648LL)) % 1000000007;
    std::cout << checksum << '\n';
}
