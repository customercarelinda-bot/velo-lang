#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif
#include <cstdint>
#include <iostream>
#include <array>
#include <cassert>
#include <deque>
#include <string>
#include <string_view>
#include <unordered_map>

using I64 = std::int64_t;

static I64 decimal(std::string_view digits) {
    assert(!digits.empty());
    I64 value = 0;
    for (char c : digits) {
        assert(c >= '0' && c <= '9');
        value = value * 10 + c - '0';
    }
    return value;
}

// Two 64-bit slots per node. All pages are released together.
class Arena {
    static constexpr I64 slots = 8192;
    std::deque<std::array<I64, slots>> pages;
    I64 used = 0;

public:
    I64 alloc_pair() {
        if (used % slots == 0) pages.emplace_back();
        used += 2;
        return used - 2;
    }
    I64& operator[](I64 i) { return pages[i / slots][i % slots]; }
};

int main() {
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    std::string item;
    if (!(std::cin >> item) || item != "[") return 1;
    std::unordered_map<std::string, I64> heads;
    Arena rows;
    bool more = true;
    while (more) {
        if (!(std::cin >> item)) return 1;
        more = item.back() == ',';
        const auto end = item.size() - more;
        if (item.find("{\"key\":\"") != 0 || item[end - 1] != '}') return 1;
        const auto at = item.find("\",\"value\":");
        if (at == std::string::npos || at <= 8 || end <= at + 11) return 1;
        const auto key = item.substr(8, at - 8);
        const I64 value = decimal(std::string_view(item).substr(at + 10, end - at - 11));
        const I64 row = rows.alloc_pair();
        rows[row] = value;
        const auto prev = heads.find(key);
        rows[row + 1] = prev == heads.end() ? -1 : prev->second;
        heads[key] = row;
    }
    if (!(std::cin >> item) || item != "]") return 1;
    I64 checksum = 0;
    for (const auto& [key, head] : heads) {
        if (key.front() != 'g') return 1;
        I64 total = 0;
        for (I64 row = head; row >= 0; row = rows[row + 1])
            total += rows[row];
        checksum += total * (1 + decimal(std::string_view(key).substr(1)));
    }
    std::cout << checksum << '\n';
}
