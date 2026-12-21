#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif
#include <cstdint>
#include <iostream>
#include <vector>

int main() {
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    std::int64_t n;
    if (!(std::cin >> n)) return 1;
    std::vector<double> a(n * n), b(n * n), bt(n * n), c(n * n);
    // The input contains decimal integers in [-8, 8]. Store them as binary64.
    for (auto* matrix : {&a, &b}) {
        for (auto& x : *matrix) {
            std::int64_t value;
            if (!(std::cin >> value)) return 1;
            x = static_cast<double>(value);
        }
    }
    for (std::int64_t j = 0; j < n; ++j)
        for (std::int64_t k = 0; k < n; ++k)
            bt[j * n + k] = b[k * n + j];
    for (std::int64_t i = 0; i < n; ++i) {
        for (std::int64_t j = 0; j < n; ++j) {
            double value = 0.0;
            for (std::int64_t k = 0; k < n; ++k)
                value += a[i * n + k] * bt[j * n + k];
            c[i * n + j] = value;
        }
    }
    double checksum = 0.0, weight = 1.0;
    for (auto value : c) checksum += value * weight++;
    std::cout << static_cast<std::int64_t>(checksum) << '\n';
}
