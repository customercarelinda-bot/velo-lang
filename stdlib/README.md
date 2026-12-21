# Velo 标准库

编译器按需加载随程序打包的 Velo 模块，不依赖当前工作目录。通过 `import std.math as m` 使用模块别名，通过 `from std.math import gcd` 选择成员，也可以直接调用 `std.math.gcd(84, 42)`。模块的公开类型和函数在对应的 `.vl` 文件中声明。[默认可用的输入、数字和集合操作](../docs/STAGE27_AUDIT.md#prelude-约定)由编译器与 `std.prelude` 协作提供。`Vec`、`Map` 和部分基础方法由编译器预置。

| 模块 | 主要接口 | 验证程序 |
| --- | --- | --- |
| [std.prelude](prelude.vl) | 免导入输入、`scan`、管道、排序、枚举、配对与范围 | [prelude.vl](../examples/stdlib_tests/prelude.vl) |
| [std.path](path.vl) | `Path`、`path`、`join` | [path.vl](../examples/stdlib_tests/path.vl) |
| [std.env](env.vl) | `get` 读取环境变量并区分缺失、空值和读取错误 | [env.vl](../examples/stdlib_tests/env.vl) |
| [std.process](process.vl) | `args` 按原顺序读取命令行参数，保留编码错误 | [process.vl](../examples/stdlib_tests/process.vl) |
| [std.error](error.vl) | `Error`、`ErrorKind`、`kind`、`message` | [error.vl](../examples/stdlib_tests/error.vl) |
| [std.iter](iter.vl) | `from_vec`、`next`、`remaining` | [iter.vl](../examples/stdlib_tests/iter.vl) |
| [std.text](text.vl) | `byte_len`、`chars` 按字节计长及按 Unicode 标量迭代 | [text.vl](../examples/stdlib_tests/text.vl) |
| [std.task](task.vl) | 异步 `sleep_ms` 与任务等待 | [task.vl](../examples/stdlib_tests/task.vl) |
| [std.ffi](ffi.vl) | 应用层动态库、`CStr`、`CString` 与指针 | [ffi.vl](../examples/stdlib_tests/ffi.vl) |
| [std.io](io.vl) | `print`、`println`、`write`、`FastScanner`、`FastWriter`、`BufferedReader`、`BufferedWriter` | [io.vl](../examples/stdlib_tests/io.vl) |
| [std.mem](MEM.md) | 按整数槽分配和批量重置的 `Arena` | [mem.vl](../examples/stdlib_tests/mem.vl) |
| [std.gpu](gpu.vl) | `available`、`GpuDevice.default`、`GpuBuffer.from_slice`、`dispatch`、`to_vec`，见[设备选择与工作组](../docs/GPU.md) | [gpu.vl](../examples/stdlib_tests/gpu.vl) |
| [std.algo](ALGO.md) | `SegTree`、`Fenwick`、`DSU`、`SparseTable`、`HLD`、二分与稳定混合排序 | [algo.vl](../examples/stdlib_tests/algo.vl) |
| [std.fmt](fmt.vl) | `format`、`display`、`fixed`、`hex`、`template`、`format_args` | [fmt.vl](../examples/stdlib_tests/fmt.vl) |
| [std.wasm](wasm.vl) | 线性内存分配、页数、标准输入和打印，见[浏览器与 WASI 示例](../docs/TARGETS.md) | [wasm.vl](../examples/stdlib_tests/wasm.vl) |
| [std.math](math.vl) | 常量、三角和对数函数、幂、整数算法、位运算、Xoshiro256++ | [math.vl](../examples/stdlib_tests/math.vl) |
| [std.simd](simd.vl) | [便携向量运算](SIMD.md)、成组加载与存储、乘加、规约 | [simd.vl](../examples/stdlib_tests/simd.vl) |
| [std.collections](collections.vl) | `Vec`、`Map`、`Set`、`Deque`、`PriorityQueue`、`Indexed` | [collections.vl](../examples/stdlib_tests/collections.vl) |
| [std.str](str.vl) | UTF-8 文本、切分、连接、查找、替换、大小写转换、`parse_int`、`parse_float` | [str.vl](../examples/stdlib_tests/str.vl) |
| [std.regex](regex.vl) | `Regex`、`compile`、匹配、捕获组、替换 | [regex.vl](../examples/stdlib_tests/regex.vl) |
| [std.fs](fs.vl) | 路径、文本、二进制、逐行读写、目录遍历 | [fs.vl](../examples/stdlib_tests/fs.vl) |
| [std.img](img.vl) | `Image`、SVG 光栅化、图像编辑、精灵图集与多尺寸 ICO | [img.vl](../examples/stdlib_tests/img.vl) |
| [std.csv](csv.vl) | `Table`、`read`、`write`、`read_as[T]` | [csv.vl](../examples/stdlib_tests/csv.vl) |
| [std.excel](excel.vl) | XLSX 工作表的 `read_sheet`、`write_sheet`、`read_sheet_as[T]` | [excel.vl](../examples/stdlib_tests/excel.vl) |
| [std.zip](zip.vl) | 目录压缩、解压、按名称读取文本与二进制条目 | [zip.vl](../examples/stdlib_tests/zip.vl) |
| [std.pdf](pdf.vl) | `PdfDoc`、`page_count`、`extract_text` | [pdf.vl](../examples/stdlib_tests/pdf.vl) |
| [std.http](http.vl) | HTTP(S)、流式下载、JSON 路由、WebSocket 文本消息 | [http.vl](../examples/stdlib_tests/http.vl) |
| [std.db](db.vl) | `LocalDb` 本地键值表、事务、JSON 字段筛选 | [db.vl](../examples/stdlib_tests/db.vl) |
| [std.save](save.vl) | `SaveFile` 类型化存档、校验与上一版恢复 | [save.vl](../examples/stdlib_tests/save.vl) |
| [std.num](num.vl) | `NDArray`、广播、矩阵乘与归约 | [num.vl](../examples/stdlib_tests/num.vl) |
| [std.ai](ai.vl) | 状态机、行为树、Q 学习、种子噪声和网格生成 | [ai.vl](../examples/stdlib_tests/ai.vl) |
| [std.os](os.vl) | 进程、平台、当前目录、临时目录、环境变量 | [os.vl](../examples/stdlib_tests/os.vl) |
| [std.cli](cli.vl) | `args`、`parse`、`parse_args`、选项和位置参数 | [cli.vl](../examples/stdlib_tests/cli.vl) |
| [std.json](json.vl) | `loads`、`dumps`、`Json`、`ToJson`、结构化读写 | [json.vl](../examples/stdlib_tests/json.vl) |
| [std.net](net.vl) | TCP、UDP、明文 HTTP/1.x 请求及单次服务 | [net.vl](../examples/stdlib_tests/net.vl) |
| [std.async](async.vl) | 线程池 `spawn`、`join`、`sleep_ms` | [async.vl](../examples/stdlib_tests/async.vl) |
| [std.sync](sync.vl) | `Channel[T]`、`Mutex[T]`、互斥更新 | [sync.vl](../examples/stdlib_tests/sync.vl) |
| [std.time](time.vl) | Unix 时间戳、单调时钟、纳秒计时与 `benchmark` | [time.vl](../examples/stdlib_tests/time.vl) |
| [std.crypto](crypto.vl) | SHA-256、Base64、文本和二进制接口 | [crypto.vl](../examples/stdlib_tests/crypto.vl) |
| [std.test](test.vl) | `assert`、`assert_eq`、`assert_ne`、`assert_near`、`@test` | [test.vl](../examples/stdlib_tests/test.vl) |

接口细节与错误处理见[输入输出与系统模块](IO.md)、[文本与数据](DATA.md)、[图像、表格、ZIP 与 PDF](FILES.md)、[HTTP、持久化、数值计算与游戏 AI](TOOLS.md)、[网络与并发](NET.md)。绝大多数可恢复的系统错误返回 `Result[T, String]`。可用 `?` 传播并在 `try` 块外捕获，或用 `match` 区分成功和失败。

## 集合

```velo
from std.collections import Vec, PriorityQueue

fn main():
    let nums = [5, 1, 4, 2]
    let doubled = nums.map(lambda (n: Int) => n * 2)
    let top = doubled.filter(lambda (n: Int) => n > 4)
    top.sort_by(lambda (a: Int, b: Int) => a > b)
    for item in top.enumerate():
        print(f"{item.index} = {item.value}")
```

- 向量的 `map`、`filter`、`enumerate` 生成新向量。`reverse`、`sort`、`sort_by` 原地修改。自然排序支持数字、布尔、字符和字符串。浮点排序按 IEEE 全序比较。自定义排序使用稳定归并，比较函数在左元素应排在右元素前时返回 `true`。
- `Map.keys()` 和 `Map.values()` 返回快照，顺序不固定。`contains(key)` 判断成员关系，`remove(key)` 返回 `Option[V]`。`Set[T]` 以哈希映射实现，`insert` 和 `add` 在首次加入时返回 `true`。
- `Deque[T]` 支持两端摊销常数时间插入和移除。`to_vec()` 按队首到队尾的顺序复制元素。值结构体独立复制，引用类型共享对象。
- `PriorityQueue[T].new()` 默认最小堆，`max_heap()` 创建最大堆。`with_order` 接受自定义比较函数。插入和弹出的复杂度为 O(log n)。`peek` 和 `pop` 在堆为空时返回 `none`。

## 数学与随机数

`PI`、`E`、`TAU`、`INF` 是编译期浮点常量。三角函数使用弧度。`log` 与 `ln` 使用自然对数，指定底数时使用 `log_base(x, base)`。`pow_mod` 要求指数非负且模数为正，采用二进制快速幂和 128 位中间乘积。`gcd` 与 `lcm` 返回非负值。结果超出 `Int` 范围时触发整数溢出诊断。

位运算使用 64 位整数，移位量在 0 至 63 之间，`shr` 为算术右移。`Xoshiro256.new(seed)` 和 `rng(seed)` 用 SplitMix64 初始化 Xoshiro256++。相同种子可复现序列，`random()` 返回 [0, 1) 内的值，`range(low, high)` 通过拒绝采样生成左闭右开的整数。该生成器用于模拟与测试。

## 测试

```velo
from std.math import gcd
from std.test import assert_eq

@test
fn common_factor():
    assert_eq(gcd(84, 42), 42)
```

`velo test file.vl` 自动发现包内标记的同步、无参、非泛型、返回 Unit 的函数。无需 `main`。各测试在单独进程内 JIT 执行，失败后继续运行其余测试，任何失败都会使总命令返回非零状态。`--exact common_factor` 可选择单个测试。`assert_near(a, b, tolerance)` 要求绝对误差不超过给定非负容差。

```sh
cargo run -p velo-cli -- test examples/stdlib_tests/test.vl
cargo test -p velo-cli --test stdlib
cargo test --workspace
```

## 扩展模块

[构建脚本](../crates/velo-sema/build.rs) 按文件名索引标准库。只有编译器内置模块能声明 `@extern("velo_std_…")`，声明的下一行是没有函数体的签名。注册流程与所有权见[运行时 ABI](../crates/velo-rt/RUNTIME.md)。添加模块时同时添加同名示例，集成测试会检查源码声明的原语、参数个数及 JIT 与 AOT 的执行结果。
