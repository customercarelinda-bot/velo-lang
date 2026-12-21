#include <cstdint>
#include <iostream>
#include <utility>
#include <vector>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

using I = std::int64_t;
using Vec = std::vector<I>;

struct HLD {
    Vec parent, depth, sizes, top, pos;
};

static HLD decompose(Vec parent) {
    const I n = parent.size();
    Vec first(n, -1), sibling(n, -1), depth(n), sizes(n, 1), heavy(n, -1);
    for (I u = 1; u < n; ++u) {
        const I p = parent[u];
        depth[u] = depth[p] + 1;
        sibling[u] = first[p];
        first[p] = u;
    }
    for (I u = n - 1; u > 0; --u) {
        const I p = parent[u];
        sizes[p] += sizes[u];
        if (heavy[p] == -1 || sizes[heavy[p]] < sizes[u]) heavy[p] = u;
    }

    Vec stack(n), top(n), pos(n);
    I pending = 1, index = 0;
    while (pending) {
        const I head = stack[--pending];
        for (I v = head; v != -1; v = heavy[v]) {
            top[v] = head;
            pos[v] = index++;
            for (I child = first[v]; child != -1; child = sibling[child])
                if (child != heavy[v]) stack[pending++] = child;
        }
    }
    return {std::move(parent), std::move(depth), std::move(sizes),
            std::move(top), std::move(pos)};
}

struct Ranges {
    Vec sums, lazy;

    void build(I p, I lo, I hi, const Vec& values) {
        if (hi - lo == 1) {
            sums[p] = values[lo];
            return;
        }
        const I mid = (lo + hi) / 2;
        build(2 * p, lo, mid, values);
        build(2 * p + 1, mid, hi, values);
        sums[p] = sums[2 * p] + sums[2 * p + 1];
    }

    // Keep additive tags at the covering nodes. Account for the overlap
    // with each ancestor tag only on a partial query.
    I access(I p, I lo, I hi, I l, I r, I delta) {
        if (delta) sums[p] += delta * (r - l);
        if (l == lo && r == hi) {
            if (!delta) return sums[p];
            lazy[p] += delta;
            return 0;
        }
        const I total = delta ? 0 : lazy[p] * (r - l);
        const I mid = (lo + hi) / 2;
        if (r <= mid) return total + access(2 * p, lo, mid, l, r, delta);
        if (l >= mid) return total + access(2 * p + 1, mid, hi, l, r, delta);
        return total + access(2 * p, lo, mid, l, mid, delta)
                     + access(2 * p + 1, mid, hi, mid, r, delta);
    }

    I path(const HLD& h, I n, I u, I v, I delta) {
        I total = 0;
        while (h.top[u] != h.top[v]) {
            if (h.depth[h.top[u]] < h.depth[h.top[v]]) std::swap(u, v);
            const I head = h.top[u];
            total += access(1, 0, n, h.pos[head], h.pos[u] + 1, delta);
            u = h.parent[head];
        }
        if (h.pos[u] > h.pos[v]) std::swap(u, v);
        return total + access(1, 0, n, h.pos[u], h.pos[v] + 1, delta);
    }
};

int main() {
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    I n, m;
    if (!(std::cin >> n >> m)) return 1;
    Vec weights(n), parent(n);
    for (I& w : weights) std::cin >> w;
    for (I i = 1; i < n; ++i) {
        I a, b;
        if (!(std::cin >> a >> b) || b != i + 1 || a <= 0 || a >= b) return 1;
        parent[i] = a - 1;
    }
    const HLD h = decompose(std::move(parent));
    Vec values(n);
    for (I v = 0; v < n; ++v) values[h.pos[v]] = weights[v];
    Ranges tree{Vec(4 * n), Vec(4 * n)};
    tree.build(1, 0, n, values);
    I checksum = 0;
    for (I i = 0; i < m; ++i) {
        I op, u, v, delta, answer = 0;
        if (!(std::cin >> op >> u)) return 1;
        --u;
        if (op == 1) {
            if (!(std::cin >> v >> delta)) return 1;
            if (delta) tree.path(h, n, u, v - 1, delta);
        } else if (op == 2) {
            if (!(std::cin >> v)) return 1;
            answer = tree.path(h, n, u, v - 1, 0);
        } else {
            const I l = h.pos[u], r = l + h.sizes[u];
            if (op == 3) {
                if (!(std::cin >> delta)) return 1;
                if (delta) tree.access(1, 0, n, l, r, delta);
            } else {
                answer = tree.access(1, 0, n, l, r, 0);
            }
        }
        if (op == 2 || op == 4) {
            checksum = (checksum * 1'000'003 + answer) % 1'000'000'007;
            if (checksum < 0) checksum += 1'000'000'007;
        }
    }
    std::cout << checksum << '\n';
}
