# std.algo

`std.algo` 使用 Velo 编写，按类型单态化。数组下标和顶点编号从 **0** 开始，区间均为 **左闭右开** 的 `[l, r)`，树上路径包含两个端点。调用者应保证下标合法，满足 `0 ≤ l ≤ r ≤ n`。最大值和最小值查询要求区间非空。

## 区间数据结构

```velo
from std.algo import SegTree, Fenwick, SparseTable
from std.test import assert_eq

fn main():
    a = [3, 1, 4, 1, 5]
    var t = SegTree.new(a)
    t.range_add(0, 2, 1)
    t.range_mul(0, 3, -2)
    assert_eq(t.range_min(0, 5), -8)
    assert_eq(t.range_sum(0, 5), -14)
    t.range_affine(1, 4, 0, 7)
    assert_eq(t.range_max(0, 5), 7)

    var f = Fenwick.from_vec(a)
    f.add(1, 2)
    assert_eq(f.prefix_sum(2), 6)
    rmq = SparseTable.new(a)
    assert_eq(rmq.query(0, 3), 1)
```

| 结构 | 创建方式 | 公开操作 | 复杂度 |
| --- | --- | --- | --- |
| 懒标记线段树 | `SegTree.new(values)` | `range_add(l, r, b)`、`range_mul(l, r, k)`、`range_affine(l, r, k, b)`、`range_sum(l, r)`、`range_min(l, r)`、`range_max(l, r)` | O(n) 建树和空间，单次 O(log n) |
| 树状数组 | `Fenwick.from_vec(values)` 或 `Fenwick[Int].new(n)` | `add(i, delta)`、`prefix_sum(r)`、`range_sum(l, r)` | O(n) 构建和空间，单次 O(log n) |
| 静态最值表 | `SparseTable.new(values)` | `query(l, r)` 等同于 `range_min(l, r)`，另有 `range_max(l, r)` | O(n log n) 构建和空间，单次 O(1) |

用向量构建时要求输入非空。三种结构均单独存储数据，修改原数组中的数值不会改变已构建的结构。线段树和树状数组提供 `len()`。树状数组的 `prefix_sum(r)` 返回前 `r` 项之和，`Fenwick[Int].new(n)` 允许长度为 0。空区间求和返回零，空区间更新不改变数据。

线段树按调用顺序组合仿射变换 `x → k*x + b`，标记在需要访问子节点时才下推。系数为负时交换变换后的最大值和最小值，系数为零时整段赋值为 `b`。查询也可能下推标记，请使用 `var` 绑定。树状数组要求 `T: RangeNumber`，线段树另要求 `OrderedKey`。内置数值实现覆盖 `Int` 和 `Float`。使用整数时请保证区间和、标记及中间结果能够用 `Int` 表示。浮点求和受运算顺序影响。

## 并查集

`DSU.new(n)` 以 O(n) 时间和空间创建 n 个独立集合。`union(a, b)` 按秩合并，仅在发生合并时返回 `true`。`find(v)` 返回代表元并执行路径压缩，`connected(a, b)` 检查是否同组，`size(v)` 返回所在集合的元素数。上述操作均摊 O(α(n))，`components()` 在 O(1) 时间内返回剩余集合数。

## 稳定排序与二分

```velo
from std.algo import sort, binary_search, lower_bound, upper_bound
from std.test import assert_eq

fn main():
    var a = [4, 3, 4, 1]
    sort(a)
    assert_eq(binary_search(a, 4), 2)
    assert_eq(binary_search(a, 2), -1)
    assert_eq(upper_bound(a, 4) - lower_bound(a, 4), 2)
```

`sort(a)` 直接修改向量，采用 TimSort 风格的自然有序段检测、严格降序段反转、二分插入补齐短段和逐轮相邻归并。归并复用左段缓冲区，相等元素保持原顺序。已升序或严格降序时耗时 O(n)，最坏 O(n log n)，额外空间上界 O(n)。

对按相同比较规则升序排列的数组，`binary_search(a, key)` 在 O(log n) 时间内返回首个等价元素的下标，找不到时返回 -1。`lower_bound` 和 `upper_bound` 分别返回首个不小于和首个大于目标的位置，越过末尾时返回 `a.len()`。

排序、二分和静态最值表使用 `OrderedKey`。内置实现覆盖 `Int`、`UInt`、`Float`、`String` 和 `Char`。自定义类型须实现 `ordered_before(self, ref other: Self) -> Bool` 形成严格弱序。浮点输入应排除 NaN。按优先级排序并保留相同优先级的原始顺序可参考 [Ticket 示例](../examples/stdlib_tests/algo.vl)。

## 树链剖分

`HLD.new(adj, root)` 接受非空无向树的邻接表，要求每条边在两端各出现一次。按层遍历、逆序统计子树大小和沿重边编号均使用迭代实现。构建时间和空间为 O(n)，深链无需递归遍历。

1. 用 `h = HLD.new(adj, root)` 构建剖分。用 `var t = SegTree.new(h.linearize(weights))` 在 O(n) 时间内按剖分序构造点权线段树。
2. 用 `h.path_add(t, u, v, delta)` 和 `h.path_sum(t, u, v)` 修改或查询整条路径的整数点权，单次耗时 O(log² n)。
3. 用 `l, r = h.subtree(u)` 在 O(1) 时间内得到包含 u 的连续区间，再调用 `t.range_add(l, r, delta)` 或 `t.range_sum(l, r)`，单次耗时 O(log n)。

[树链剖分示例](../examples/hld_segtree_v2.vl) 从标准输入读取 `n q root p`、n 个初始点权、n−1 对无向边端点和 q 次操作。**示例输入使用 1 到 n 的顶点编号**，传给标准库时统一减 1。模数 p 必须为正。

| 输入 | 含义 |
| --- | --- |
| `1 u v d` | 路径 u 到 v 的点权分别加 d |
| `2 u v` | 输出路径 u 到 v 的点权和模 p |
| `3 u d` | 以 u 为根的子树内所有点权分别加 d |
| `4 u` | 输出以 u 为根的子树点权和模 p |

示例读入点权及增量时取绝对值至多为 `p / 2` 的同余代表，查询输出统一到 `[0, p)`。当 n 和 q 均不超过 100000、p 不超过 1000000007 时，累计区间和可用有符号 64 位整数表示。更大输入请先核算 `n × (q + 1) × floor(p / 2)` 的上界。

在仓库根目录用 PowerShell 运行[样例输入](../examples/hld_segtree_v2.in)，预期逐行输出 [11、41、31、4、28](../examples/hld_segtree_v2.out)。

```powershell
Get-Content -Raw ./examples/hld_segtree_v2.in | velo run -O3 ./examples/hld_segtree_v2.vl
velo run ./examples/stdlib_tests/algo.vl
cargo test -p velo-cli --test algo
```

最后一条命令将 JIT 和 AOT 结果与固定样例核对，再分别用朴素树遍历和逐项数组更新核对随机操作结果。
