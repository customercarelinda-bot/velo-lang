import sys


def statistics(n, state):
    table = {}
    total = 0
    for i in range(n):
        state = state * 48271 % 2147483647
        table[state % 262144] = i + 1
        state = state * 48271 % 2147483647
        total += table.get(state % 262144, 0)
    return total


n, seed = map(int, sys.stdin.buffer.readline().split())
sys.stdout.buffer.write(f"{statistics(n, seed)}\n".encode())
