"""Heavy-light decomposition with permanent additive segment tags."""
from array import array
import sys


def slots(n, initial=0):
    return array("q", [initial]) * n


def decompose(parent):
    n = len(parent)
    first, sibling = slots(n, -1), slots(n, -1)
    depth, sizes, heavy = slots(n), slots(n, 1), slots(n, -1)
    for u in range(1, n):
        p = parent[u]
        depth[u] = depth[p] + 1
        sibling[u] = first[p]
        first[p] = u
    for u in range(n - 1, 0, -1):
        p = parent[u]
        sizes[p] += sizes[u]
        if heavy[p] == -1 or sizes[heavy[p]] < sizes[u]:
            heavy[p] = u
    stack, top, pos = slots(n), slots(n), slots(n)
    pending, index = 1, 0
    while pending:
        pending -= 1
        v = head = stack[pending]
        while v != -1:
            top[v] = head
            pos[v] = index
            index += 1
            child = first[v]
            while child != -1:
                if child != heavy[v]:
                    stack[pending] = child
                    pending += 1
                child = sibling[child]
            v = heavy[v]
    return depth, sizes, top, pos


def main():
    words = map(int, sys.stdin.buffer.read().split())
    n, m = next(words), next(words)
    weights = array("q", (next(words) for _ in range(n)))
    assert weights.itemsize == 8
    parent = slots(n)
    for i in range(1, n):
        a, b = next(words), next(words)
        if b != i + 1 or not 0 < a < b:
            raise ValueError("expected parent-first tree")
        parent[i] = a - 1
    depth, sizes, top, pos = decompose(parent)
    values = slots(n)
    for v in range(n):
        values[pos[v]] = weights[v]
    sums, lazy = slots(4 * n), slots(4 * n)

    def build(p, lo, hi):
        if hi - lo == 1:
            sums[p] = values[lo]
            return
        mid = (lo + hi) // 2
        build(2 * p, lo, mid)
        build(2 * p + 1, mid, hi)
        sums[p] = sums[2 * p] + sums[2 * p + 1]

    def access(p, lo, hi, left, right, delta):
        if delta:
            sums[p] += delta * (right - left)
        if left == lo and right == hi:
            if not delta:
                return sums[p]
            lazy[p] += delta
            return 0
        total = 0 if delta else lazy[p] * (right - left)
        mid = (lo + hi) // 2
        if right <= mid:
            return total + access(2 * p, lo, mid, left, right, delta)
        if left >= mid:
            return total + access(2 * p + 1, mid, hi, left, right, delta)
        return (total + access(2 * p, lo, mid, left, mid, delta)
                + access(2 * p + 1, mid, hi, mid, right, delta))

    def path(u, v, delta):
        total = 0
        while top[u] != top[v]:
            if depth[top[u]] < depth[top[v]]:
                u, v = v, u
            head = top[u]
            total += access(1, 0, n, pos[head], pos[u] + 1, delta)
            u = parent[head]
        if pos[u] > pos[v]:
            u, v = v, u
        return total + access(1, 0, n, pos[u], pos[v] + 1, delta)

    build(1, 0, n)
    checksum = 0
    for _ in range(m):
        op, u = next(words), next(words) - 1
        if op == 1:
            v, delta = next(words) - 1, next(words)
            if delta:
                path(u, v, delta)
        elif op == 2:
            answer = path(u, next(words) - 1, 0)
        else:
            left, right = pos[u], pos[u] + sizes[u]
            if op == 3:
                delta = next(words)
                if delta:
                    access(1, 0, n, left, right, delta)
            else:
                answer = access(1, 0, n, left, right, 0)
        if op == 2 or op == 4:
            checksum = (checksum * 1_000_003 + answer) % 1_000_000_007
    sys.stdout.buffer.write(f"{checksum}\n".encode("ascii"))


if __name__ == "__main__":
    main()
