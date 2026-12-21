#include <cstdint>
#include <iostream>
#include <utility>
#include <vector>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

using I = std::int64_t;

static void quick(std::vector<I>& a, I lo, I hi) {
    while (hi - lo >= 16) {
        const I pivot = a[(lo + hi) / 2];
        I i = lo, j = hi;
        while (i <= j) {
            while (a[i] < pivot) ++i;
            while (a[j] > pivot) --j;
            if (i <= j) {
                std::swap(a[i], a[j]);
                ++i;
                --j;
            }
        }
        if (j - lo < hi - i) {
            if (lo < j) quick(a, lo, j);
            lo = i;
        } else {
            if (i < hi) quick(a, i, hi);
            hi = j;
        }
    }
    for (I k = lo + 1; k <= hi; ++k) {
        const I value = a[k];
        I pos = k;
        while (pos > lo && a[pos - 1] > value) {
            a[pos] = a[pos - 1];
            --pos;
        }
        a[pos] = value;
    }
}

int main() {
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    I n;
    if (!(std::cin >> n)) return 1;
    std::vector<I> data(n);
    for (I& x : data)
        if (!(std::cin >> x)) return 1;
    quick(data, 0, n - 1);
    I checksum = 0, previous = -1;
    for (I x : data) {
        if (previous > x) return 1;
        previous = x;
        checksum = (checksum * 1'000'003 + x) % 1'000'000'007;
    }
    std::cout << checksum << '\n';
}
