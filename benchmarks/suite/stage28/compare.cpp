// Standalone C++17 controls for the matching .vl files in this directory.
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <iomanip>
#include <iostream>
#include <numeric>
#include <string>
#include <unordered_map>
#include <vector>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

using i64 = std::int64_t;
using std::cin;
using std::cout;
using std::vector;
static_assert(sizeof(double) == 8 && sizeof(long long) == 8);

static i64 lookup(i64 n) {
    std::unordered_map<i64, i64> table;
    for (i64 i = 0; i < n; ++i)
        table.emplace(i * 1000003, i - 19);
    i64 total = 0;
    for (i64 i = 0; i < n; ++i) {
        const auto it = table.find((i * 97 % n) * 1000003);
        if (it == table.end()) return -1;
        total += it->second;
    }
    return total;
}

static i64 checksum(const vector<i64>& values) {
    i64 digest = 0;
    for (i64 i = 0; i < static_cast<i64>(values.size()); ++i)
        digest = (digest + (i + 1) * values[i]) % 1000000007;
    return digest;
}

static i64 neighbors(const vector<i64>& xs) {
    i64 s = 0;
    for (i64 i = 1; i < static_cast<i64>(xs.size()) - 1; ++i)
        s = s + xs[i - 1] + xs[i] + xs[i + 1];
    return s;
}

static i64 scratch(i64 n, i64 value) {
    const vector<i64> a(n, value);
    return std::accumulate(a.begin(), a.end(), i64{0});
}

static void prefix(vector<i64>& xs) {
    i64 sum = 0;
    for (i64& x : xs) {
        sum += x;
        x = sum;
    }
}

static double inner(const vector<double>& a, const vector<double>& b, i64 n) {
    double result = 0;
    for (i64 i = 0; i < n; ++i)
        result += a[i] * b[i];
    return result;
}

static void multiply(vector<double>& c, const vector<double>& a, const vector<double>& b, i64 n) {
    for (i64 i = 0; i < n; ++i) {
        const i64 row = i * n;
        for (i64 k = 0; k < n; ++k) {
            const double factor = a[row + k];
            const i64 offset = k * n;
            for (i64 j = 0; j < n; ++j)
                c[row + j] += factor * b[offset + j];
        }
    }
}

static i64 reduce(i64 n) {
    i64 s = 0;
    for (; n > 0; --n)
        s = (s * 17 + n) % 1000000007;
    return s;
}

static int stdio_io() {
    long long n, x;
    if (std::scanf("%lld", &n) != 1 || n < 0) return 1;
    for (long long i = 0; i < n; ++i) {
        if (std::scanf("%lld", &x) != 1) return 1;
        if (std::printf("%lld\n", x + 1) < 0) return 1;
    }
    return std::fflush(stdout) != 0;
}

int main(int argc, char** argv) {
    if (argc != 2) return 2;
#ifdef _WIN32
    if (_setmode(_fileno(stdout), _O_BINARY) == -1) return 1;
#endif
    const std::string mode = argv[1];
    if (mode == "stdio") return stdio_io();
    std::ios::sync_with_stdio(false);
    cin.tie(nullptr);
    cout << std::fixed << std::setprecision(0);
    i64 n;
    if (!(cin >> n) || n < 0) return 1;
    if (mode == "map") {
        cout << lookup(n) << '\n';
    } else if (mode == "sort") {
        vector<i64> values(n);
        for (auto& x : values)
            if (!(cin >> x)) return 1;
        std::sort(values.begin(), values.end());
        cout << checksum(values) << '\n';
    } else if (mode == "io") {
        i64 x;
        for (i64 i = 0; i < n; ++i) {
            if (!(cin >> x)) return 1;
            cout << x + 1 << '\n';
        }
    } else if (mode == "strings") {
        i64 count = 0;
        std::string word;
        for (i64 i = 0; i < n; ++i) {
            if (!(cin >> word)) return 1;
            count += static_cast<i64>(word.size());
        }
        cout << count << '\n';
    } else if (mode == "stencil" || mode == "prefix") {
        i64 value;
        if (!(cin >> value)) return 1;
        vector<i64> xs(n, value);
        if (mode == "stencil") {
            cout << neighbors(xs) << '\n';
        } else {
            prefix(xs);
            cout << std::accumulate(xs.begin(), xs.end(), i64{0}) << '\n';
        }
    } else if (mode == "scratch") {
        i64 repeats;
        if (!(cin >> repeats)) return 1;
        i64 total = 0;
        for (i64 i = 0; i < repeats; ++i)
            total += scratch(n, i);
        cout << total << '\n';
    } else if (mode == "dot") {
        i64 times;
        double x, y;
        if (!(cin >> times >> x >> y) || times > n) return 1;
        vector<double> a(n, x), b(n, y);
        double total = 0;
        for (i64 j = 0; j < times; ++j) {
            a[j] += 1;
            total += inner(a, b, n);
        }
        cout << total << '\n';
    } else if (mode == "matrix") {
        double x, y;
        if (!(cin >> x >> y)) return 1;
        const vector<double> a(n * n, x), b(n * n, y);
        vector<double> c(n * n, 0);
        multiply(c, a, b, n);
        cout << std::accumulate(c.begin(), c.end(), 0.0) << '\n';
    } else if (mode == "tail") {
        cout << reduce(n) << '\n';
    } else {
        return 2;
    }
    cout.flush();
    return !cout;
}
