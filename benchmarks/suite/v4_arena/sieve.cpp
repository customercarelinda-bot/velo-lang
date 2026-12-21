#include "output.hpp"
#include <cstdint>
#include <iostream>
#include <vector>

int main() {
    binary_output();
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int n;
    if (!(std::cin >> n)) return 1;
    const int odds = (n + 1) / 2;
    std::vector<bool> composite(odds);
    for (int p = 3; p * p <= n; p += 2) {
        if (composite[p / 2]) continue;
        for (int j = p * p / 2; j < odds; j += p)
            composite[j] = true;
    }
    int count = n >= 2;
    std::int64_t total = 2 * count;
    for (int i = 1; i < odds; ++i) {
        if (!composite[i]) {
            ++count;
            total += 2 * i + 1;
        }
    }
    std::cout << count << '\n' << total << '\n';
}
