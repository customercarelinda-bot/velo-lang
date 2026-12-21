a = list(map(int, input().split()))
b = list(map(int, input().split()))
for i in (0, 2):
    row = [a[i] * b[j] + a[i+1] * b[j+2] for j in range(2)]
    print(*row)
