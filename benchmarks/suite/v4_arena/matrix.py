from operator import mul
import sys


def main():
    n = int(sys.stdin.buffer.readline())
    a = [list(map(float, sys.stdin.buffer.readline().split())) for _ in range(n)]
    b = [list(map(float, sys.stdin.buffer.readline().split())) for _ in range(n)]
    columns = list(zip(*b))
    c = [sum(map(mul, row, column), 0.0) for row in a for column in columns]
    checksum = sum(i * value for i, value in enumerate(c, 1))
    sys.stdout.buffer.write(f"{int(checksum)}\n".encode("ascii"))


if __name__ == "__main__":
    main()
