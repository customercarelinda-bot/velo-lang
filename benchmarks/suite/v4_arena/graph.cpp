#include "output.hpp"
#include <cstdint>
#include <iostream>
#include <queue>
#include <vector>

int main() {
    binary_output();
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int n, m;
    std::cin >> n >> m;
    std::vector<std::vector<int>> adjacency(n);
    for (int i = 0; i < m; ++i) {
        int u, v;
        std::cin >> u >> v;
        adjacency[u].push_back(v);
        adjacency[v].push_back(u);
    }

    std::vector<int> dist(n, -1);
    std::queue<int> queue;
    queue.push(0);
    dist[0] = 0;
    while (!queue.empty()) {
        const int u = queue.front();
        queue.pop();
        for (int v : adjacency[u]) {
            if (dist[v] == -1) {
                dist[v] = dist[u] + 1;
                queue.push(v);
            }
        }
    }
    std::int64_t digest = 0;
    for (int i = 0; i < n; ++i)
        digest += (i + 1LL) * dist[i];
    std::cout << digest << '\n';
}
