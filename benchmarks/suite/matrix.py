from operator import mul
import sys


def main():
    n = int(sys.stdin.buffer.readline())
    numbers = map(float, sys.stdin.buffer.read().split())
    a = [[next(numbers) for _ in range(n)] for _ in range(n)]
    b = [[next(numbers) for _ in range(n)] for _ in range(n)]
    bt = list(zip(*b))
    c = [sum(map(mul, row, col), 0.0) for row in a for col in bt]
    checksum = 0.0
    weight = 1.0
    for value in c:
        checksum += value * weight
        weight += 1.0
    sys.stdout.buffer.write(f"{int(checksum)}\n".encode("ascii"))


if __name__ == "__main__":
    main()
