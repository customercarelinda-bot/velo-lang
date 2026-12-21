from math import isqrt
import sys


def main():
    n = int(sys.stdin.buffer.readline())
    odds = (n + 1) // 2
    prime = bytearray(b"\x01") * odds
    if odds:
        prime[0] = 0
    for p in range(3, isqrt(n) + 1, 2):
        if prime[p // 2]:
            start = p * p // 2
            prime[start::p] = bytes((odds - start + p - 1) // p)
    count = prime.count(1) + (n >= 2)
    total = sum(2 * i + 1 for i, flag in enumerate(prime) if flag)
    if n >= 2:
        total += 2
    sys.stdout.buffer.write(f"{count}\n{total}\n".encode("ascii"))


if __name__ == "__main__":
    main()
