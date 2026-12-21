# Velo 原生运行时 ABI

`velo-rt` 使用 Rust 标准库和 `regex`、`serde_json`、`sha2`、`base64`。一次 `cargo build -p velo-rt --release` 同时生成供 Rust 宿主使用的 `rlib` 和面向目标平台的 `staticlib`。Windows MSVC 的静态库为 `target/release/velo_rt.lib`。Rust 2024 用 `#[unsafe(no_mangle)]` 保留链接名，生成代码一律使用目标平台的 C 调用约定。

## 标准库绑定

[标准库](../../stdlib/README.md) 中的 `@extern("velo_std_…")` 对应[运行时适配器](src/stdlib.rs)。每个导出项同时生成地址和参数个数。参数和返回值是 64 位槽，浮点值以原始位模式传递。原语借用实参，保存引用时增加强引用，返回的句柄转交给 Velo 调用方。泛型绑定在普通参数后按声明顺序追加类型编号，0 至 7 依次表示 Int、UInt、Float、Bool、Char、String、其他受管值和 Unit。该约定属于内部接口。

枚举载荷沿用中端布局，`Some`、`Err` 的标签为 0，`none`、`Ok` 为 1。可恢复失败由原语创建 `Err(String)`。快速输入等明确要求有效输入的接口在违约时进入 `velo_panic`。出现过派生任务的程序在入口返回前等待线程池排空，确保回调存活期间机器码有效。

## 调用与生命周期

[符号表](src/symbols.rs) 给出 JIT 注册的全部入口。[容器](collections.md)、[输入输出及计时](io.md)和[任务与同步](scheduler.md)各有参数与返回值清单。

- `P` 表示指针，`N` 表示目标平台的 `usize`。UTF-8 文本使用起始指针和字节数，可含 NUL。长度为零时允许传入空指针。
- 句柄指向对象载荷。每个新句柄带一份强引用，拥有者最后一次使用后调用 `velo_arc_release`。传参默认借用。传给任务或保留到调用结束之后时，应转移所有权，或为新所有者增加一份强引用。
- 传入的指针必须真实有效、对齐、类型正确。输出槽必须独占可写。借用期间不得释放对象。ARC 保护存活期，数据竞争由调用方通过独占访问或同步原语避免。
- 状态码 `0` 表示成功，`1` 在可选读取中表示无值，负值表示运行时错误。创建对象失败返回空指针。直接返回长度或时间的接口以对应无符号整数的最大值表示失败。
- 不允许 Rust 展开跨越调用边界。传入的析构器和任务回调也须遵守该规则。Rust 内部可展开的异常在受保护入口转为 `Panic` 错误。进程终止、无法恢复的分配器失败和非法指针不属于可恢复错误。

## 原始内存与 ARC

| 链接签名 | 约定 |
| --- | --- |
| `velo_alloc(size: N, align: N) -> P` | 返回未初始化区域，零长度保留一个可释放字节。对齐须为非零的 2 的幂。 |
| `velo_realloc(p: P, old: N, new: N, align: N) -> P` | 保持对齐和已有前缀。失败后旧指针仍有效。 |
| `velo_dealloc(p: P, size: N, align: N) -> i32` | 仅用于原始分配，布局必须匹配。 |
| `velo_arc_alloc(size: N, align: N, drop_fn: P) -> P` | 同一块内存含原子引用头和对齐载荷。先初始化，再共享或释放。 |
| `velo_arc_retain(p: P) -> i32` | 从活的强引用派生一份所有权。 |
| `velo_arc_release(p: P) -> i32` | 消费一份引用。最后一个所有者执行析构并释放整块。 |
| `velo_arc_strong_count(p: P) -> N` | 诊断快照，不能据此判断并发访问是否安全。 |

`drop_fn` 可为空或签名为 `extern "C" fn(P)` 的函数地址。回调接收载荷，可释放字段，不能再次释放当前对象。引用头由运行时独占，生成代码不应计算其偏移。引用增加使用宽松原子操作，减少使用 Release，最后一次释放执行 Acquire 栅栏。空指针的 retain、release 和原始 dealloc 均为空操作。ARC 不回收强引用环。

### 线程局部 ARC 小对象池

当载荷和引用头的合计布局对齐与引用头一致时，按 64、96、128、192、256、384、512 字节向上取整。每档在执行最终释放的线程上最多保留 32 块，合计最多 51 KiB 的块空间。引用计数归零后先按原顺序析构，再回收底层存储。大对象、超对齐或池满时走系统分配器。线程结束会释放其缓存，也可以从 Rust 调用 `velo_rt::clear_thread_cache()` 主动清空当前线程的空闲块。复用的载荷仍须先初始化。普通 `velo_alloc` 不经过此池。

## SSA 记录与单态化容器

v4 本机后端与运行时通过 `velo_error_code_words_abi_v4` 在链接时核对布局版本。堆和区域两种 `Words` 都在相同偏移提供数据指针及长度，偏移由 `WORDS_BASE` 和 `WORDS_LEN` 定义。扩容、释放或区域退出会使借来的指针失效。外部 sysroot 不应假定相同偏移。

- [VeloVec](src/collections/vector.rs) 的非空堆缓冲至少对齐至 64 字节。无引用的数值排序使用[无分支分区和退化回退](src/collections/pdqsort.rs)。
- [VeloStr](src/collections/string.rs) 内联最多 24 个 UTF-8 字节，包括正好 24 字节的情况。该限制按字节计算。保存 Velo 字符串句柄的 ARC 对象有独立生命周期。
- [Map 和 Set](src/collections/map.rs) 对整数使用 FxHash，字节序列保留随机化散列。每组 16 个控制字节并行筛选候选槽，之后比较完整键。删除标记不会终止探测。扩容会使遍历游标失效。

[word.rs](src/word.rs) 使用 64 位槽 `W` 保存标量位模式或 ARC 句柄。容器只在创建时指定元素是否为引用，编译器依据单态化类型决定读写方式。下表中标记为转移的值在调用成功后归接收方所有。

| 链接签名 | 约定 |
| --- | --- |
| `velo_record_new(size: N, offsets: P, count: N) -> P` | 生成清零的记录。起始两个 64 位字保存载荷长度和引用数，载荷从字节 16 开始。尾部存放复制的 `count` 个本机字节序 `u32` 偏移，每个偏移相对载荷起点、按 8 对齐、互不重复。析构时逆序释放对应槽的强引用。 |
| `velo_record_new_with_drop(size: N, offsets: P, count: N, drop: extern "C" fn(W) -> W) -> P` | 与普通记录布局相同。为具体类型登记单态化的 `__drop__`，参数指向保存记录句柄的可写槽。在最后一个所有者释放时先调用用户析构，再释放引用字段。入口必须存活到所有相关记录释放为止。 |
| `velo_record_begin_drop(record: P) -> W` | 若调用者持有唯一强引用且尚未执行析构，摘除回调并返回 1。调用方随即静态调用该入口并释放槽。共享句柄、已移走的空句柄和已摘除的回调返回 0。通用 ARC 释放路径会执行尚未摘除的回调。 |
| `velo_words_new(refs: W) -> P` | 非零表示元素是 ARC 句柄。 |
| `velo_words_with_capacity(refs: W, capacity: usize) -> P` | 预留 capacity 个元素的空向量。 |
| `velo_words_filled(value: W, count: W) -> P` | 重复初始化标量向量，负次数视为零。引用或值记录由编译器逐项复制。 |
| `velo_words_len(v: P) -> N`、`velo_words_get(v: P, i: N) -> W` | 下标读取借用元素，编译器在访问前检查范围。 |
| `velo_words_push(v: P, x: W) -> i32`、`velo_words_set(v: P, i: N, x: W) -> i32` | 转移元素，覆盖时释放旧元素。 |
| `velo_words_pop(v: P, out: P) -> i32` | 将移除的元素转移给输出槽，空向量返回 1。 |
| `velo_dict_new(text: W, refs: W) -> P` | 两个标志分别选择字符串键和引用值。 |
| `velo_dict_with_capacity(text: W, refs: W, capacity: usize) -> P` | 预留 capacity 对键值的空映射，每组 16 个槽，按 14/16 的负载上限计算容量。 |
| `velo_dict_next(dict: P, cursor: *usize, key: *W, value: *W) -> i32` | 游标从零开始，遍历中映射保持只读。成功返回 0，字符串键输出强引用，值借出。末尾返回 1，错误返回 -1。 |
| `velo_dict_insert(d: P, k: W, v: W) -> i32` | 复制字符串键，转移值，替换时释放旧值。 |
| `velo_dict_len(d: P) -> N`、`velo_dict_get(d: P, k: W, out: P) -> i32` | 成功时输出槽接收借用值，缺键返回 1。 |
| `velo_format_word(x: W, kind: W) -> P`、`velo_print_word(x: W, kind: W) -> i32` | 0 至 4 对应 Int、UInt、Float、Bool、Char。打印还可用 5 传入借用的字符串。格式化返回新的字符串句柄。 |
| `velo_str_compare(a: P, b: P) -> W` | 按 UTF-8 内容比较，分别返回 -1、0 或 1。 |

## Arena

| 链接签名 | 约定 |
| --- | --- |
| `velo_arena_new(chunk: N, limit: N) -> P` | 创建独占分配区，要求 `0 < chunk <= limit`。 |
| `velo_arena_alloc(arena: P, size: N, align: N) -> P` | 按对齐递增游标。跨块后旧地址不变，失败保留既有分配。 |
| `velo_arena_used(arena: P) -> N` | 已使用的字节数，含实际消耗的对齐填充。 |
| `velo_arena_reset(arena: P) -> i32` | 一次回收区内所有分配，至多留一个常规块供下一轮复用。 |

`limit` 限制总块容量。分配区只管理字节，不跟踪元素析构。清空或销毁前须先完成引用字段清理，之后不得继续使用区内指针。只对 Arena 句柄本身调用 `velo_arc_release`。

Velo 层的 [std.mem.Arena](../../stdlib/MEM.md) 通过分页的整数槽索引提供受检查的访问。默认页为 8192 槽，固定大小节点分配摊销 O(1)，清空时按页回收。索引与上述原始字节指针不能互用。

## 训练程序的计数区

`velo_profile_write(data: P, count: N) -> i32` 借用 8 字节对齐的程序私有计数区，开头 32 字节为程序摘要，其后为 `count` 个已初始化的 64 位原子计数器。训练程序只在正常返回时调用一次。原子读保证各计数器不撕裂，需要覆盖后台任务时应先等待这些任务完成。写盘失败经运行时错误通道报告。详见[画像格式](../../docs/NATIVE.md#跨模块优化与性能画像)。

## 错误与源码栈

[RtError](src/error.rs) 保存错误种类、消息、可选的操作系统错误号和 Velo 调用栈快照。负码依次为 `Invalid -1`、`Bounds -2`、`Allocation -3`、`Utf8 -4`、`Io -5`、`Overflow -6`、`Closed -7`、`Poisoned -8`、`Task -9`、`Panic -10`。

| 链接签名 | 约定 |
| --- | --- |
| `velo_frame_push(fn_ptr: P, fn_len: N, file_ptr: P, file_len: N, line: u32, column: u32) -> i32` | 复制函数和文件名，位置从 1 开始。 |
| `velo_frame_location(line: u32, column: u32) -> i32` | 更新当前帧的源码位置。 |
| `velo_frame_pop() -> i32` | 正常和错误出口都须配对弹栈。 |
| `velo_error_set(code: i32, msg: P, len: N) -> i32` | 缓存指定错误及其源码栈，返回负码。 |
| `velo_error_code() -> i32` | 返回当前线程的错误码，无错误为 0。 |
| `velo_error_message(dst: P, cap: N) -> N` | 复制 UTF-8 消息。 |
| `velo_error_trace(dst: P, cap: N) -> N` | 复制消息和调用栈，从最内层开始。 |
| `velo_error_print() -> i32` | 将当前错误打印到标准错误流。 |
| `velo_error_clear()` | 调用方处理完错误后显式清除。 |
| `velo_panic(msg: P, len: N) -> !` | 不可恢复的陷阱。打印源码栈并以 101 退出。 |

复制接口返回所需字节数，不附加终止符。以 `(null, 0)` 查询长度，容量不足不会部分写入。成功调用不覆盖尚未处理的错误，清理对象和弹出帧不会丢失原始回溯。下一个错误会替换当前错误。任务继承提交时的栈，具有独立错误槽，等待任务时可把失败传回调用线程。语言级 `Result` 和 `Option` 的具体布局由编译器决定。

## 验证

```sh
cargo test -p velo-rt
cargo test -p velo-rt --test leaks
cargo test -p velo-codegen --test runtime
cargo run -p velo-codegen --example runtime
```

[泄漏测试](tests/leaks.rs) 在独立测试进程中用计数分配器跟踪 Rust 的实际分配块与字节数。它先预热一次，验证探针能观测到分配，再反复创建和释放跨模块资源。此检查涵盖测试路径，不能证明任意用户程序没有泄漏。

[原生示例](../velo-codegen/examples/runtime.rs) 使用同一份 [runtime.vl](../../examples/runtime.vl) 生成 JIT 或 AOT 入口。下列 PowerShell 命令在 Windows MSVC 目标上验证静态链接。驱动只声明外部 C 符号，不通过 Cargo 引入运行时的 Rust 库。

```powershell
cargo build -p velo-rt --release
cargo run -p velo-codegen --example runtime -- target/runtime.obj
rustc --edition=2024 crates/velo-codegen/tests/fixtures/aot_driver.rs -C link-arg=target/runtime.obj -C link-arg=target/release/velo_rt.lib -o target/runtime-aot.exe
.\target\runtime-aot.exe
```

JIT 与 AOT 均应输出以下三行。

```text
Velo runtime
2048
你好，Velo
```

## 开启 ARC 审计

在启动程序前设置 `VELO_AUDIT_MEM=1`。Debug 和 Release 共用同一选项。CLI、普通原生 AOT 和 Studio 宿主在退出时调用 `velo_audit_finish()`，向标准错误写一行计数。`live` 统计仍存活的块，`strong` 统计这些块上的未释放强引用总数。正常退出要求 `allocated` 等于 `freed`，且 `live`、`strong`、`double_free`、`invalid` 为零，否则返回非零退出码。自行嵌入 JIT 的应用应等全部任务结束、应用句柄和会话状态释放后显式调用该函数。程序主动提前退出或发生不可恢复的陷阱时，尚未执行词法清理，此时只能得到中止时的快照。

审计器记录运行时 ARC 堆块及其独占释放路径，最后真正释放驻留缓存的引用，再检查应用仍持有的对象。线程局部小块池保留的空闲物理内存不计入存活对象。审计模式在访问引用头前检查地址登记，已归还且未重新分配的句柄会触发诊断。裸地址已被新对象复用时无法区分两个世代。原始 `velo_alloc`、区域内单个对象、GPU 内存、Wasm 和精简交叉运行时不在此计数范围内。审计会改变运行速度和线程调度，测速时请关闭。

在单独的 PowerShell 会话中执行以下命令。串行测试保证运行时单元测试完成后再汇总审计，测试内部仍会并发调度任务。两个故意构造的负对照只在隔离子进程中运行，分别要求检测出一次重复释放和一个应用仍持有的驻留对象。

```powershell
$env:VELO_AUDIT_MEM = '1'
$env:RUST_TEST_THREADS = '1'
cargo test --locked -p velo-rt -p velo-db -- --nocapture
```

[审计与压力测试](tests/audit.rs) · [实际分配器计数](tests/leaks.rs) · [并发查询回归](../velo-db/tests/queries.rs)

## SIMD 数值缓冲区

`velo_words_data(v)` 返回无引用载荷的 `Words` 连续数据指针。它不转移所有权。调用方保证句柄有效、整组读写均在长度内，且期间无释放、扩容或并发写入。空向量的指针不可解引用。带引用的向量会设置错误并返回空指针。普通容器槽保持 64 位表示，向量与容器槽之间的转换由 Cranelift 完成。

`velo_fma_f32(a, b, c)` 和 `velo_fma_f64(a, b, c)` 的参数与结果均为 64 位位模式，单精度使用低 32 位。没有硬件 FMA 时后端逐通道调用 Rust `mul_add`，保留单次舍入语义。
