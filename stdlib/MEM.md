# std.mem 区域分配器

`Arena` 适合生命周期一致的树节点、图边和邻接链表。每次 `alloc(count)` 获得一段连续的逻辑索引，首个索引从 0 开始。用 `-1` 表示空链接即可保留索引 0。下例每条边占两个 `Int` 槽，分别记录终点和上一条边的索引。

```velo
from std.mem import Arena

fn main():
    edges = Arena.new()
    var head = -1
    for target in 1..4:
        edge = edges.alloc(2)
        edges.set(edge, target)
        edges.set(edge + 1, head)
        head = edge
    while head >= 0:
        print(edges.get(head))
        head = edges.get(head + 1)
    edges.reset()
```

| 调用 | 说明 |
| --- | --- |
| `Arena.new(chunk: Int = 8192, limit: Int = 134217728)` | 页大小和总上限均以 64 位整数槽为单位。默认每页 64 KiB，按需申请，默认上限 1 GiB。要求 `0 < chunk <= limit`。 |
| `alloc(count: Int = 1) -> Int` | 预留 `count` 个初值为 0 的槽，返回首个索引。固定大小的节点分配摊销为 O(1)，大批量分配需要初始化新增页面。 |
| `get(index: Int) -> Int`、`set(index: Int, value: Int)` | 按索引 O(1) 读写。检查 `0 <= index < used()`。 |
| `used() -> Int`、`reserved() -> Int` | 分别给出已分配的槽数和底层已保留的槽数。 |
| `reset()` | 一次性回收所有槽，最多保留首个普通页以便复用。收尾成本与页数成正比。最后一个句柄释放时连同剩余页一起释放。 |

区域通过句柄共享，单次操作受互斥锁保护。每次重置后旧索引全部失效，新分配可能重用同一整数。不要跨区域或跨重置保存节点索引。页之间允许物理地址不连续，接口只暴露整数。无效大小、超过预算或越界访问会导致运行时错误。

可执行测试见 [mem.vl](../examples/stdlib_tests/mem.vl)。Rust 层的 `velo_rt::Arena` 使用字节大小和显式对齐，详见 [运行时说明](../crates/velo-rt/RUNTIME.md)。
