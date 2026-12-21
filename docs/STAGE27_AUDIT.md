# 阶段 27 核对记录

本次核对以 Rust 宿主编译器、随构建嵌入的 30 个 Velo 标准库模块、原生 JIT 与 AOT 为范围。入口、解包、箭头闭包和默认名称的规则已同步到[语言规范](SPEC.md)。下面的示例链接指向自动化测试直接读取的源码。

## 从两行代码开始

[两行 A+B](../examples/stage27/add.vl) 读取一行中的两个整数。输入 `17 25`，结果为 `42`。没有输入、整数格式不合法或本行数量与左侧不符时，程序报告错误。想接受任意数量时，把整行结果赋给单个变量，再用 `sum` 等函数处理。

[管道示例](../examples/stage27/pipeline.vl) 依次过滤正数、排序、打印，第一行输出 `[1, 4, 8]`。后续输出验证闭包可以捕获局部变量，`sorted` 和 `reversed` 保留原向量。右侧写函数名或带实参的调用都可以，管道的值放在首个实参位置。

## Prelude 约定

局部名字、模块声明和显式导入优先。编译器只按需加载默认函数所在模块。名称解析见 [velo-sema](../crates/velo-sema/src/prelude.rs)，按参数类型或数量选择签名的部分见[重载检查](../crates/velo-sema/src/prelude_calls.rs)，普通泛型函数见 [prelude.vl](../stdlib/prelude.vl)。

| 操作 | 行为 | 实跑源码 |
| --- | --- | --- |
| `print`、`println` | 沿用 Velo 的换行语义。多个值用单个空格隔开，零参数输出空行。不换行可用 `std.io.write`。 | [数字和输出](../examples/stage27/numbers.vl) |
| `input`、`input_ints` | 可选的 `prompt` 会在等待输入前输出。`input` 去掉行末 LF 或 CRLF。`input_ints` 将一行按空白拆成有符号 64 位整数，空白行得到空向量。 | [混合输入](../examples/stage27/io.vl) |
| `input_int`、`input_float`、`scan.i64`、`scan.f64`、`scan.str` | 按空白逐项读取，共用标准输入缓冲区。逐项读取后改为读行，若当前行只剩空白则从下一行开始。 | [行与单项切换](../examples/stage27/io.vl) |
| `scan.i64(n)` | 省略数量或编译期常量 1 得到整数。常量 2 至 32768 得到定长元组。运行时数量须为正，结果为 `Vec[Int]`。向量解包先检查长度，再写入目标。 | [动态数量](../examples/stage27/batch.vl) |
| `len`、`sum`、`min`、`max` | 字符串长度按 Unicode 标量计，字节数用 `std.text.byte_len`。向量、切片、定长数组可求和或极值。空序列求和为零，求极值报错。极值也接受多个同类型参数。 | [切片和局部遮蔽](../examples/stage27/compat.vl) |
| `abs`、`pow`、`gcd`、`lcm` | 整数幂要求非负指数，浮点幂使用浮点参数。数值运算遵循同型规则。 | [数值运算](../examples/stage27/numbers.vl) |
| `sort`、`sorted`、`reversed`、`swap` | `sort` 原地排序，另两个向量操作返回副本。`swap` 交换两个可写位置。 | [原地修改](../examples/stage27/numbers.vl) |
| `range`、`enumerate`、`zip`、`filter`、`map` | 返回向量。范围不含终点，步长可负且不能为零。枚举起点默认是零。双向量配对在较短一侧结束时停止。 | [配对与范围](../examples/stage27/iteration.vl) |

## 逐层核对

| 层次 | 发现与处理 | 验证依据 |
| --- | --- | --- |
| 词法 | 已有 `=>` 和 `\|>` 记号，保留缩进、插值和关键字划分。新增默认函数均可作普通标识符。 | [词法测试](../crates/velo-lexer/src)、[脚本解析测试](../crates/velo-parser/src/script_tests.rs) |
| 解析与 AST | 原入口只能显式声明。现在按源码顺序收集顶层语句，保留字节位置和模块声明。声明文件不产生入口。支持箭头闭包和命名实参，条件编译后检查重复入口。 | [脚本解析测试](../crates/velo-parser/src/script_tests.rs) |
| 类型与工具 | 原有默认名称有限，向量不支持定长目标解包。补齐按需加载、类型检查、卫生宏查找、动态长度保护、编辑器提示，更新头文件缓存版本。文档测试区分显式与合成入口。 | [输入类型](../crates/velo-sema/tests/prelude_input.rs)、[宏](../crates/velo-sema/tests/macros.rs)、[缓存](../crates/velo-cli/tests/headers.rs)、[文档](../crates/velo-doc/tests/site.rs) |
| IR 与运行时 | 原生后端过去拒绝可达的异步函数和生成器。现在支持惰性执行、任务调度、按需取项和提前退出清理。为输入、聚合显示和归约补齐原生执行路径。 | [异步](../examples/stage27/async.vl)、[生成器](../examples/stage27/generator.vl)、[资源释放](../crates/velo-codegen/tests/ownership.rs) |
| 标准库 | 为原有接口补齐 `std.path`、`std.env`、`std.process`、`std.error`、`std.iter`、`std.text`、`std.task` 的执行路径，增加 `std.str` 的整数和浮点解析。验证外部函数符号与实参数量。 | [逐模块索引](../stdlib/README.md)、[声明和运行时对照](../crates/velo-cli/tests/stdlib.rs) |
| 基础程序 | 同一程序实际创建临时目录、写入和追加 UTF-8 文件、逐行读取、处理错误、统计频次、遍历队列与堆并清理文件。覆盖条件分支、循环、`match`、`continue`、`break`、`?` 和 `defer`。 | [文件、容器与控制流](../examples/stage27/basics.vl) |
| 算法 | 复用 `std.algo` 已实现的数据结构。依次执行区间加与求和、单点加与前缀和、合并与连通性查询，结果为 `29`、`14`、`true`。 | [三组短用例](../examples/stage27/algo.vl)、[完整算法用例](../examples/stdlib_tests/algo.vl) |

## 验收与实现边界

在仓库根目录运行以下命令。构建运行时可确保本机静态库与 CLI 同步。阶段测试在隔离工作目录中启动真实 CLI，检查退出码、标准输出和错误信息。

```sh
cargo build --locked -p velo-cli -p velo-rt
cargo test --locked -p velo-cli --test stage27
cargo test --workspace --locked --no-fail-fast
```

- [阶段测试](../crates/velo-cli/tests/stage27.rs) 的 14 项用例在 Windows x64 通过。11 份示例使用同一份输入分别运行 `velo run` 和 `velo build -O3` 的产物，另外检查非法调用、入口冲突、解包项数、整数溢出、意外 EOF 与非法批量读取数量。
- [标准库测试](../crates/velo-cli/tests/stdlib.rs) 在工作区回归中验证 JIT 和 `-O2`。本次另对 [30 份模块样例](../examples/stdlib_tests) 运行 JIT 和 `-O3`，逐一核对退出码和每个模块的成功输出，全部通过。
- `async fn` 创建一次性 Future。直接 `await` 在调用栈上恢复执行，`spawn` 交给线程池。不能捕获栈借用或返回依赖栈地址的结果。跨线程传递可变向量或映射要求独占所有权且元素可安全传递。
- 原生生成器首次取项才启动一个工作线程，每次 `yield` 等待消费者再次请求。使用者应考虑大量同时挂起的迭代器带来的线程开销。异步与生成器当前要求 ARC，验收范围为原生后端。
- 静态扫描覆盖词法、AST、解析、语义、IR、运行时和标准库源码中的占位标记与未实现分支。[早期常量输出示例](../crates/velo-sema/src/execution.rs) 仍只接受常量打印，实际 CLI 使用 `velo-ir`。GPU 空缓冲的占位分配用于维持合法缓冲区。模块级用例覆盖公开接口的代表路径，不能证明规范中每种类型和控制流组合都已穷尽。
