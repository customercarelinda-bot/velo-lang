#include "output.hpp"
#include "fast.hpp"
#include <cstdint>
#include <cstdio>
#include <vector>

int main() {
    binary_output();
    FastInput in;
    const int n = in.integer();
    const int odds = (n + 1) / 2;
    std::vector<std::uint64_t> composite((odds + 63) / 64);
    for (int p = 3; p * p <= n; p += 2) {
        const int i = p / 2;
        if (composite[i >> 6] & (1ULL << (i & 63))) continue;
        for (int j = p * p / 2; j < odds; j += p)
            composite[j >> 6] |= 1ULL << (j & 63);
    }
    int count = n >= 2;
    long long total = 2 * count;
    for (int k = 0; k < static_cast<int>(composite.size()); ++k) {
        auto live = ~composite[k];
        while (live) {
            const int prime = k * 128 + 2 * __builtin_ctzll(live) + 1;
            if (prime > 1 && prime <= n) {
                ++count;
                total += prime;
            }
            live &= live - 1;
        }
    }
    std::printf("%d\n%lld\n", count, total);
}
