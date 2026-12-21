"""In-place two-way quicksort, insertion sort for at most 16 items."""
from array import array
import sys


def quick(a, lo, hi):
    while hi - lo >= 16:
        pivot = a[(lo + hi) // 2]
        i, j = lo, hi
        while i <= j:
            while a[i] < pivot:
                i += 1
            while a[j] > pivot:
                j -= 1
            if i <= j:
                a[i], a[j] = a[j], a[i]
                i += 1
                j -= 1
        if j - lo < hi - i:
            if lo < j:
                quick(a, lo, j)
            lo = i
        else:
            if i < hi:
                quick(a, i, hi)
            hi = j
    for k in range(lo + 1, hi + 1):
        value = a[k]
        pos = k
        while pos > lo and a[pos - 1] > value:
            a[pos] = a[pos - 1]
            pos -= 1
        a[pos] = value


def main():
    source = sys.stdin.buffer
    n = int(source.readline())
    data = array("q", map(int, source.read().split()))
    if len(data) != n or data.itemsize != 8:
        raise ValueError("expected n signed 64-bit integers")
    quick(data, 0, n - 1)
    checksum, previous = 0, -1
    for x in data:
        if previous > x:
            raise ValueError("out-of-order result")
        previous = x
        checksum = (checksum * 1_000_003 + x) % 1_000_000_007
    sys.stdout.buffer.write(f"{checksum}\n".encode("ascii"))


if __name__ == "__main__":
    main()
