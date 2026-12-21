# Velo 原生容器接口

Rust 可直接使用泛型 [VeloVec](src/collections/vector.rs)、[VeloMap](src/collections/map.rs)、[VeloHeap](src/collections/heap.rs) 与 [VeloStr](src/collections/string.rs)。JIT 和 AOT 使用相同的 [C ABI 导出](src/collections/abi.rs)。

## 所有权与状态

下表中的 `Vec`、`Map`、`TextMap`、`Heap`、`Str` 均为指针宽度的不透明 ARC 句柄。每次创建、拼接字符串或截取字符串返回一个独立的强引用。最后一次使用后调用 `velo_arc_release`。若调用者要持有第二份强引用，应先调用 `velo_arc_retain`。作为参数传入的句柄都仅在调用期间借用，调用方保留所有权。

写操作要求独占访问。跨线程读写同一容器应由调用方同步。只读借用存在时严禁修改或销毁对象。所有句柄必须有效、对齐并与操作所要求的类型匹配。所有 `out` 指针必须指向对齐、可写、不与其他参数重叠的空间，不要求预先初始化。

| 返回类型 | 正常返回 | 失败 |
| --- | --- | --- |
| 句柄或指针 | 非空指针 | 空指针 |
| `usize` | 元素数、字节数或容量 | `usize::MAX` |
| `i32` | `0` 成功，可选读取的 `1` 表示缺少结果 | 负的运行时错误码 |

只有 `0` 表示 `out` 已写入。按返回值检查本次调用是否失败，出错后读取当前线程的结构化错误。长度、容量和下标都采用目标平台的 `usize`。区间统一为左闭右开，超界或逆序时报告 `Bounds`。

## 向量与切片

`Vec` 持有连续的 `i64` 元素。初始容量为 0 时首次写入分配 4 个槽。非零容量用满后按两倍扩容。`pop` 保留容量。

| 导出签名 | 含义 |
| --- | --- |
| `velo_vec_new(capacity: usize) -> Vec` | 创建空向量 |
| `velo_vec_len(Vec) -> usize` | 已初始化元素数 |
| `velo_vec_capacity(Vec) -> usize` | 当前容量 |
| `velo_vec_push(Vec, i64) -> i32` | 追加 |
| `velo_vec_pop(Vec, out: *mut i64) -> i32` | 移除末项，空向量返回 1 |
| `velo_vec_get(Vec, index: usize, out: *mut i64) -> i32` | 按下标读取，越界报错 |
| `velo_vec_set(Vec, index: usize, value: i64) -> i32` | 替换已有元素 |
| `velo_vec_slice(Vec, start: usize, end: usize, out: *mut VeloSlice) -> i32` | 零拷贝只读借用 |

`VeloSlice` 按 C 布局依次保存 `data: *const i64` 和 `len: usize`。切片不持有引用计数，严禁单独释放其数据。借用期间必须保持原向量存活且不可写。零长度切片不可解引用。

## 映射

开放寻址表采用线性探测和随机种子哈希。桶数保持为 2 的幂，装载率上限为 75%。删除后沿探测链回填空洞，低负载时尝试缩容。`Map` 对应 `Map[Int, Int]`，`TextMap` 对应 `Map[String, Float]`。插入新字符串键时复制其字节，之后调用方可以释放键句柄。更新已有键时替换旧值，映射大小不变。

| 导出签名 | 含义 |
| --- | --- |
| `velo_map_new() -> Map` | 创建整数映射 |
| `velo_map_len(Map) -> usize` | 键数 |
| `velo_map_insert(Map, i64, i64) -> i32` | 插入或替换 |
| `velo_map_get(Map, i64, out: *mut i64) -> i32` | 查询，缺键返回 1 |
| `velo_map_remove(Map, i64, out: *mut i64) -> i32` | 移除并取值，缺键返回 1 |
| `velo_map_str_f64_new() -> TextMap` | 创建字符串映射 |
| `velo_map_str_f64_len(TextMap) -> usize` | 键数 |
| `velo_map_str_f64_insert(TextMap, Str, f64) -> i32` | 插入或替换 |
| `velo_map_str_f64_get(TextMap, Str, out: *mut f64) -> i32` | 查询，缺键返回 1 |
| `velo_map_str_f64_remove(TextMap, Str, out: *mut f64) -> i32` | 移除并取值，缺键返回 1 |

## 优先队列

二叉堆按 `i64` 直接比较元素，支持重复值和整个有符号整数范围。

| 导出签名 | 含义 |
| --- | --- |
| `velo_heap_new(mode: u8) -> Heap` | `0` 最小堆，`1` 最大堆，其他值报错 |
| `velo_heap_len(Heap) -> usize` | 元素数 |
| `velo_heap_push(Heap, i64) -> i32` | 插入并上浮 |
| `velo_heap_peek(Heap, out: *mut i64) -> i32` | 查看堆顶，空堆返回 1 |
| `velo_heap_pop(Heap, out: *mut i64) -> i32` | 移除堆顶并下沉，空堆返回 1 |

## UTF-8 字符串

`Str` 保存有效的 UTF-8 字节，允许内嵌 NUL，长度不包含额外终止符。语言层不可变字符串用 `concat` 生成新值。运行时构建字符串时可在独占且尚未发布的对象上使用 `push_str` 复用缓冲区。

| 导出签名 | 含义 |
| --- | --- |
| `velo_str_new(data: *const u8, len: usize) -> Str` | 校验并复制字节，空指针只允许配零长度 |
| `velo_str_len(Str) -> usize` | UTF-8 字节数 |
| `velo_str_data(Str) -> *const u8` | 只读借用，原字符串被修改或销毁后失效 |
| `velo_str_concat(Str, Str) -> Str` | 预留两个输入的总长度，一次分配拼接正文 |
| `velo_str_push_str(target: Str, text: Str) -> i32` | 追加到独占的目标，允许自身追加 |
| `velo_str_slice(Str, start: usize, end: usize) -> Str` | 按字节截取独立字符串，两端都必须在字符边界 |
