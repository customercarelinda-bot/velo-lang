import sys

n = int(sys.stdin.buffer.readline())
values = list(map(int, sys.stdin.buffer.read().split()))
assert len(values) == n
values.sort()
checksum = 0
for i, value in enumerate(values, 1):
    checksum = (checksum + i * (value + 2147483648)) % 1000000007
sys.stdout.buffer.write(f"{checksum}\n".encode())
