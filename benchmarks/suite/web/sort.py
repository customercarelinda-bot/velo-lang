def quick(keys):
    if not keys:
        return []
    p = keys[len(keys) // 2]
    left = quick([x for x in keys if x < p])
    right = quick([x for x in keys if x > p])
    return left + [p] + right

nums = list(map(int, input().split()))
ordered = quick(list(set(nums)))
print(ordered)
print(len(nums) - len(ordered))
