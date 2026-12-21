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
    std::vector<double> a(n * n), b(n * n), c(n * n);
    for (double& x : a) std::cin >> x;
    for (double& x : b) std::cin >> x;
    if (!std::cin) return 1;
    for (int i = 0; i < n; ++i) {
        for (int k = 0; k < n; ++k) {
            const double factor = a[i * n + k];
            for (int j = 0; j < n; ++j)
                c[i * n + j] += factor * b[k * n + j];
        }
    }
    double checksum = 0;
    for (int i = 0; i < n * n; ++i)
        checksum += c[i] * (i + 1);
    std::cout << static_cast<std::int64_t>(checksum) << '\n';
}
