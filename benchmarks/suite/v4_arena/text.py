import sys

read = sys.stdin.buffer.readline
totals = {}
for _ in range(int(read())):
    line = read()
    key = line[:8]
    totals[key] = totals.get(key, 0) + int(line[9:])

checksum = len(totals) + sum((total % 10000019) ** 2 for total in totals.values())
sys.stdout.buffer.write(f"{checksum}\n".encode())
