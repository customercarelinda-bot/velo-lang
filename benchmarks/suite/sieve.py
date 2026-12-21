"""Odd-only Eratosthenes with 64-bit packed words."""
from array import array
import sys


def main():
    n = int(sys.stdin.buffer.readline())
    odds = (n + 1) // 2
    composite = array('Q', [0]) * ((odds + 63) // 64)
    assert composite.itemsize == 8
    p = 3
    while p * p <= n:
        i = p // 2
        if composite[i // 64] & (1 << (i % 64)) == 0:
            for j in range(p * p // 2, odds, p):
                composite[j // 64] |= 1 << (j % 64)
        p += 2

    count = odds if n >= 2 else 0
    checksum = 0
    for k, word in enumerate(composite):
        hits = word.bit_count()
        count -= hits
        checksum += (k + 1) * hits
    sys.stdout.buffer.write(f"{count}\n{checksum}\n".encode("ascii"))


if __name__ == "__main__":
    main()
