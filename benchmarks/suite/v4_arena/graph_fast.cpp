#include "output.hpp"
#include "fast.hpp"
#include <cstdint>
#include <iostream>
#include <vector>

struct Edge {
    int vertex;
    int next;
};

int main() {
    binary_output();
    FastInput in;
    const int n = in.integer();
    const int m = in.integer();
    std::vector<int> head(n);
    std::vector<Edge> edges(2 * m + 1);
    for (int i = 0; i < m; ++i) {
        const int u = in.integer();
        const int v = in.integer();
        const int k = 2 * i + 1;
        edges[k] = {v, head[u]};
        head[u] = k;
        edges[k + 1] = {u, head[v]};
        head[v] = k + 1;
    }

    std::vector<int> dist(n, -1), queue(n);
    dist[0] = 0;
    int tail = 1;
    for (int front = 0; front < tail; ++front) {
        const int u = queue[front];
        const int depth = dist[u] + 1;
        for (int e = head[u]; e != 0; e = edges[e].next) {
            const int v = edges[e].vertex;
            if (dist[v] == -1) {
                dist[v] = depth;
                queue[tail++] = v;
            }
        }
    }
    std::int64_t digest = 0;
    for (int i = 0; i < n; ++i)
        digest += (i + 1LL) * dist[i];
    std::cout << digest << '\n';
}
