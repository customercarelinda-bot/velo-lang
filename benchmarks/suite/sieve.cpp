#include <cstdint>
#include <iostream>
#include <vector>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

using I = std::int64_t;
using Word = std::uint64_t;

int main() {
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    I n;
    if (!(std::cin >> n)) return 1;
    const I odds = (n + 1) / 2;
    std::vector<Word> composite((odds + 63) / 64);
    for (I p = 3; p * p <= n; p += 2) {
        const I i = p / 2;
        if ((composite[i / 64] & (Word{1} << (i % 64))) == 0) {
            for (I j = p * p / 2; j < odds; j += p)
                composite[j / 64] |= Word{1} << (j % 64);
        }
    }

    I count = n < 2 ? 0 : odds, checksum = 0;
    for (I k = 0; k < static_cast<I>(composite.size()); ++k) {
        const I hits = __builtin_popcountll(composite[k]);
        count -= hits;
        checksum += (k + 1) * hits;
    }
    std::cout << count << '\n' << checksum << '\n';
}
