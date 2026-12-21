#include "output.hpp"
#include "fast.hpp"
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <vector>

static void multiply(const double* __restrict a, const double* __restrict b,
                     double* __restrict c, int n) {
    constexpr int tile = 32;
    for (int ii = 0; ii < n; ii += tile) {
        for (int kk = 0; kk < n; kk += tile) {
            for (int i = ii; i < std::min(ii + tile, n); ++i) {
                double* row = c + i * n;
                for (int k = kk; k < std::min(kk + tile, n); ++k) {
                    const double factor = a[i * n + k];
                    const double* source = b + k * n;
                    for (int j = 0; j < n; ++j)
                        row[j] += factor * source[j];
                }
            }
        }
    }
}

int main() {
    binary_output();
    FastInput in;
    const int n = in.integer();
    std::vector<double> a(n * n), b(n * n), c(n * n);
    for (double& x : a) x = in.integer();
    for (double& x : b) x = in.integer();
    multiply(a.data(), b.data(), c.data(), n);
    double checksum = 0;
    for (int i = 0; i < n * n; ++i)
        checksum += c[i] * (i + 1);
    std::printf("%lld\n", static_cast<long long>(checksum));
}
