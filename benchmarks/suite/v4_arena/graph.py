import sys
from collections import deque


def main():
    read = sys.stdin.buffer.readline
    n, m = map(int, read().split())
    adjacency = [[] for _ in range(n)]
    for _ in range(m):
        u, v = map(int, read().split())
        adjacency[u].append(v)
        adjacency[v].append(u)

    dist = [-1] * n
    dist[0] = 0
    queue = deque([0])
    while queue:
        u = queue.popleft()
        depth = dist[u] + 1
        for v in adjacency[u]:
            if dist[v] == -1:
                dist[v] = depth
                queue.append(v)
    digest = sum(i * d for i, d in enumerate(dist, 1))
    sys.stdout.buffer.write(f"{digest}\n".encode())


if __name__ == "__main__":
    main()
