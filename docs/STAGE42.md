# Velo v5.0 日常开发与游戏开发

本页对应仓库中的原生编译器。用 `cargo build --locked --release -p velo-cli -p velo-rt` 构建。下文的 `velo` 指此次构建的 `target/release/velo.exe` 或 `target/release/velo`。旧版已安装工具不会随仓库构建自动更新。

## 简化条件和数据处理

[条件判断示例](../examples/phase42/syntax.vl) 用有副作用的函数检查求值次数。运行 `velo test examples/phase42/syntax.vl` 可重复验证。

- 链式比较从左向右执行。以 `0 <= x < width` 为例，先检查下界，成功才计算上界，`x` 只求值一次。
- `in` 和 `not in` 对 Set 和 Map 查键，对列表和切片逐项比较，对字符串查子串。判断 Map 是否含某个键时，值为零仍算存在。
- `enemy?.target?.hp ?? 0` 中任一可选对象缺失都会使用默认值。仅在缺失时计算右侧。省略默认值会保留 Option。安全访问针对字段，已有的 `?.method()` 和 Result 传播写法继续按原语义处理。

### 免导入工具

[Prelude 示例](../examples/phase42/prelude.vl) 创建临时文件，验证结果后清理。文件读写沿用 `std.fs` 的 Result 返回类型，可使用 `try` 和 `?`。下面这段脚本会在当前目录写入或覆盖 `notes.txt`，建议在空目录运行。

```velo
try:
    write_text("notes.txt", "boss")?
    let word = read_text("notes.txt")?
    println(word)
    println(glob("*.txt"))
    sleep_ms(0)
    println(clamp(rand_int(4, 4), 0, 8))
    println(lerp(0.0, 4.0, rand_float(0.5,0.5)))
catch problem:
    println(problem)
```

| 名称 | 约定 |
| --- | --- |
| `glob` | 返回排序后的匹配路径，支持 `**` 递归模式。无匹配得到空列表。 |
| `read_text`、`write_text` | UTF-8 文本，返回可处理的读写结果。 |
| `sleep_ms` | 阻塞当前线程，游戏主循环通常应使用时间步。 |
| `rand_int` | 两端均包含，适合骰子点数等离散值。 |
| `rand_float` | 默认范围 [0, 1)，相同上下界返回该值。 |
| `clamp`、`lerp` | 分别用于限制数值范围和浮点线性插值。插值参数不会被自动截断。 |

### 从字段生成常用方法

[派生示例](../examples/phase42/derive.vl) 展示敌人记录、嵌套小队、列表复制、JSON 回读与存档恢复。运行 `velo test examples/phase42/derive.vl`。

对具体的 `struct` 使用 `@derive(Debug, Clone, Eq, Json, Save)`，只列需要的派生项。编译器在条件裁剪后按保留的字段生成普通方法，重复的派生项、未知名称和不适用的目标会产生诊断。

| 派生项 | 生成的接口与范围 |
| --- | --- |
| Debug | `debug()` 和供打印调用的 `__str__`，依声明顺序显示名字和字段。 |
| Clone | `clone()` 按字段复制，直接声明的 Vec 字段创建独立外层列表。引用元素仍保留引用语义。 |
| Eq | `__eq__` 支持 `==` 和 `!=`。列表先比长度再比内容。 |
| Json | 实现 `std.json.ToJson`，可用 `to_json()` 或 `json.dumps`。类型的 `from_json(doc)` 接受 Json，返回 Option。支持常见数值、布尔、字符串、嵌套的派生记录和一维列表。 |
| Save | 实例的 `save(slot, key, directory)` 与类型的 `load(slot, key, directory)`，后两个参数可省略。采用 [SaveFile](../stdlib/TOOLS.md) 的完整性和备份机制。固定数据采用二进制消息编码。直接含 Vec 字段的记录需同时派生 Json，由生成的方法保存 JSON 字符串。 |

派生针对具体数据结构体，泛型声明和前向声明暂不支持。跨版本更改字段名或类型前请设计数据迁移。

[组合示例](../examples/phase42/combined.vl) 把状态名移交给独占函数，更新分列实体，再对其中一条记录执行克隆、JSON 往返和可选字段读取。运行 `velo run examples/phase42/combined.vl`，两行 `patrol` 之间应打印 `UnitInfo(id=3, hp=100, name=scout)`。

## 在原窗口更新游戏

按[热重载演示](../examples/phase42/hot/README.md)切到示例目录，再执行 `velo run main.vl --hot-reload`。编辑 `level.json` 或修改轨道半径。入口目录与工程目录不同时，文件读取仍以程序工作目录为准。

源码通过同一 VeloDb 增量检查和优化，在帧边界生成并切换 JIT 代码。编译失败继续使用原版本。引擎保留 `@game` 窗口、场景和已加载资源，跳过重复初始化。局部变量不会跨版本迁移。显式窗口循环会重新进入 main。配置文件由无参的 `on_reload()` 或 `std.game.reloaded()` 通知应用重读。纹理和声音沿用句柄，播放中的流式音乐重新开始。大型程序切换时可能出现短暂停顿。

## 内存布局与编译性能

- 在 [Enemy](../examples/phase42/soa.vl) 的声明上加 `@soa`，`Vec[Enemy]` 按标量叶字段分列。单独使用的 Enemy 仍按普通值布局。适用于经常只改部分字段的批量更新。支持标量、字符串和嵌套值结构体。含显式借用、析构、动态容器或 C 布局的实体会被拒绝。读出整个实体或生成快照仍有重建成本。
- `-O3` 可向量化满足依赖和边界条件的浮点列循环，标量尾部仍有保护。整数实体示例的加速比单独测量，不能据此推断所有循环都会向量化。
- 构建编译器时产生 `stdlib.vlib` 并嵌入编译器。CLI 与 LSP 只解码导入的模块，按文件重定位字节区间。它缓存语法树，具体泛型和目标代码仍由查询缓存处理。
- `velo build main.vl -O3 --timings` 可查看镜像命中、重编函数、机器码生成和链接耗时。主机 AOT 默认最多同时处理 8 个未命中单元，可用环境变量 `VELO_CODEGEN_UNITS` 调节并行度，1 表示串行。单元合并和报告顺序保持稳定。
- 原生运行时对不超过 512 字节的非空字面量和 FSM 状态使用 4096 槽的进程内驻留表。按内容匹配，哈希冲突时替换缓存持有的引用。旧调用方持有的值保持有效。可变字符串构建器与 `@noarc` 函数中的字面量独立分配，保证独占所有权。跨目标的轻量运行时沿用普通字符串分配语义。

[阶段实测与复现方法](../benchmarks/V5_GAME.md) · [六场景跨语言报告](../benchmarks/V5_BENCHMARK_REPORT.md)
