# Velo 原生编译

## 运行与构建

从仓库根目录运行下列命令。第一条命令构建编译器和运行时，后面的命令直接使用生成的 CLI。

```powershell
cargo build --release -p velo-cli -p velo-rt
target/release/velo.exe check --ir -O2 examples/stage6/sort.vl
target/release/velo.exe run examples/stage6/fibonacci.vl
target/release/velo.exe build examples/stage6/sort.vl -O3 -o target/velo-sort.exe
target/velo-sort.exe
```

斐波那契程序输出三行 `0`、`1` 和 `6765`。插入排序生成的可执行程序可以单独运行。在 Windows MSVC 上同目录还会留下 `velo-sort.obj`，其他目标环境的目标文件扩展名为 `.o`。当前生成器面向运行编译器的 64 位本机，测试平台是 Windows x86-64 MSVC。

- **JIT** 在内存中编译同步入口，向 Cranelift 注册 [运行时符号表](../crates/velo-rt/src/symbols.rs)，完成重定位后调用 `velo_main`。执行完成时回收 JIT 模块的代码和数据。此过程无需外部链接器。
- **AOT** 用 Cranelift ObjectModule 生成本机目标文件。[链接驱动](../crates/velo-codegen/src/link.rs) 调用 `rustc` 编译[固定启动入口](../crates/velo-codegen/tests/fixtures/aot_driver.rs)，并交给系统链接器链接目标文件和 `velo-rt` 静态库。Velo 函数的机器码全部由 Cranelift 生成。构建机需有可用的 Rust 工具链和本机链接器。分发程序时无需附带编译器、Velo 源文件或目标文件。
- CLI 默认从自身所在的 Cargo 构建配置中选择运行时库。在别处使用编译器可通过 `VELO_RT_LIB` 指定同版本、同目标的 `velo_rt.lib` 或 `libvelo_rt.a` 的完整路径。

## 数据流和控制流

[语义分析器](../crates/velo-sema/src/lib.rs) 解析符号、推导类型、检查借用和控制流，产出具体函数实例。每个实例记录表达式类型、名称绑定、调用目标和异常类型。[lower_program](../crates/velo-ir/src/lower.rs) 从同步的 `main` 开始，跟踪直接调用和函数地址引用。每个可达实例只生成一次。递归调用、泛型函数与方法共享同一套符号解析规则。

[SSA](../crates/velo-ir/src/ssa.rs) 中每个函数含若干基本块。入口块参数为函数参数，其他块的参数承担 φ 节点的作用。分支和循环回边根据可变绑定的当前值传参。短路运算只在需要时计算右侧表达式。`match` 在键范围不超过 4096 且密度至少为一半等条件满足时使用跳转表，稀疏键、递归模式和守卫按源码顺序测试。

[验证器](../crates/velo-opt/src/verify.rs) 检查 SSA 定义、支配关系、分支参数和已知的调用签名。所有构建都会在优化前、优化后和进入后端时验证 SSA。Debug 构建和优化器单元测试还会在每轮变换后验证，发布模式可设置 `Options::verify_each` 开启逐轮检查。后端先声明所有函数，再逐个生成 Cranelift 指令。外部运行时符号须匹配[签名表](../crates/velo-codegen/src/native/abi.rs)。Rust 嵌入方调用 `run_jit` 时须保证指针、间接调用和引用的有效期，验证器无法证明手写 IR 的内存安全。

## 优化等级

`velo-ir` 生成块参数 SSA，[velo-opt](../crates/velo-opt/src/lib.rs) 在这套 IR 上优化，再交给 `velo-codegen`。`run`、`test` 和 `check --ir` 默认为 `-O0`，`build` 默认为 `-O2`。JIT 固定采用 Cranelift 的 `none`，优化等级控制中端。

| 参数 | 中端默认行为 | AOT 的 Cranelift 设置 |
| --- | --- | --- |
| `-O0` | 验证降级后的 SSA，保留检查和调用 | `none` |
| `-O1` | 删除不可达块，稀疏条件常量传播（SCCP）、代数化简、ARC 配对消除和死代码删除 | `speed` |
| `-O2` | 增加逃逸分析、SROA、GVN/CSE、内联、边界检查消除、循环不变量外提和归纳变量强度削弱、尾调用优化、循环展开和显式 SIMD 访问预检 | `speed` |
| `-O3` | 增加 SLP、循环向量化并提高展开和内联预算，再次传播常量、分析局部对象、消除冗余计算和外提循环不变量 | `speed` |

### 如何判断变换安全

- [控制流分析](../crates/velo-opt/src/analysis.rs) 从入口建立逆后序，使用 Cooper–Harvey–Kennedy 算法计算直接支配者和支配边界。支配回边确定自然循环，同一循环头的回边合并。各项分析按需重建，不跨控制流改写复用。平行边的块实参分别参与 SCCP。
- [内存优化](../crates/velo-opt/src/memory.rs) 跟踪对象别名。无引用载荷、无析构且不逃逸的小记录和固定长度向量可以转到栈上。单个对象最多 64 个 64 位字，栈提升以每函数 32 KiB 为预算。SROA 按字段拆分可追踪的读写，在支配边界仅为活跃字段插入块参数。ARC 配对可以跨只有一个后继和一个前驱的直连块，遇到调用、存储或潜在陷阱就停止。
- [GVN](../crates/velo-opt/src/gvn.rs) 只复用支配当前使用点的计算，无法排除写入时不复用旧加载。即使结果未使用，可能溢出或除零的算术也须保留。
- [内联器](../crates/velo-opt/src/inline.rs) 按调用图自底向上处理，跳过递归环和 `@inline(never)`。普通候选的加权成本上限在 `-O2` 为 12，在 `-O3` 为 32。运算符方法和显式内联提示提高上限，`@inline(always)` 仍受调用方、全程序和栈空间预算约束。
- [循环优化](../crates/velo-opt/src/loops.rs) 利用归纳变量和稳定的长度上界消除已证明安全的下标检查。LICM 按需构造循环前置块，可能出错的计算须保持零次循环不执行。强度削弱把可证明安全的线性乘法改为块参数和步进加法。

### 循环与硬件指令

[尾调用消除](../crates/velo-opt/src/advanced.rs) 将自身尾调用的各个实参一起送到新循环头，保留原 ABI 入口。调用之后还有析构、`defer`、ARC 清理或其他工作时保持原调用。存在可能逃逸的帧内地址时也不复用栈帧。

[循环展开](../crates/velo-opt/src/advanced/unroll.rs) 处理单入口、单回边的直线计次循环。满足成本预算时，`-O2` 完全展开最多 8 次，较大或动态循环每组 4 次。`-O3` 对应为 16 次和每组 8 次。末尾不足一组时执行标量循环。带条件退出、栈分配或 SIMD 指令的循环会跳过展开。

[自动向量化](../crates/velo-opt/src/vector.rs) 在 `-O3` 识别零起点、单位步长的连续数组或向量访问。支持逐项运算、乘加组合以及含固定行偏移的点积。先验证批量访问范围和写入重叠情况，同址逐项更新可用，部分重叠、跨迭代读取或不明副作用会保留标量路径。若某组整数超出安全窄化范围，从这组首项起恢复原标量代码。[SLP](../crates/velo-opt/src/vector/slp.rs) 还能将直线代码中四组相同的独立双精度运算打包，遇到内存写入或调用就中止配对。

[显式向量循环预检](../crates/velo-opt/src/advanced/simd_licm.rs) 将只读 `Vec` 的地址、长度和整段访问证明移到循环前。证明失败时执行带原始检查的慢路径。无论显式还是自动向量化，后端都使用 [Cranelift SIMD](../crates/velo-codegen/src/native/simd.rs) 和原生寄存器。32 字节的逻辑向量拆成两组 128 位指令，16 字节向量用一组。未取地址的临时向量可直接跨回边传递寄存器值。

`-C target-cpu=native` 使用 Cranelift 的本机特性检测，x86-64 可启用 AVX2、FMA、BMI2、POPCNT 等，AArch64 基线已包含 NEON。具体选用的指令以 `--emit-asm` 为准。无硬件 FMA 时显式浮点乘加调用 Rust 的 `mul_add`，整数除法逐通道检查并执行。详见[选项](CLI.md#选择目标-cpu-和向量化策略)和[实测](../benchmarks/simd/REPORT.md)。

`-O3` 可识别有固定偏移的相邻访问、连续数组规约、原地前缀和以及带行偏移和标量广播的矩阵内层循环。向量入口检查长度、偏移和别名条件，保留标量收尾。浮点点积按原顺序相加，整数规约保留溢出诊断。短小定长的局部向量优先尝试栈分配。对未逃逸的动态数值向量，本机管线可按函数或循环迭代建立区域。存在引用载荷、未知调用或无法证明所有出口都能回收时保留 ARC。

本机目标通过 `velo_error_code_words_abi_v4` 在链接时检查向量布局版本。出现该符号未解析时，请一并重建 `velo-cli` 和 `velo-rt`，检查 `VELO_RT_LIB` 是否仍指向旧目录。外部 sysroot 使用运行时访问接口，自包含 Linux 目标使用独立布局。详见[本机实测](../benchmarks/STAGE28_REPORT.md)。

### 跨模块优化与性能画像

常规构建会保留用户模块之间的普通调用，方便[增量编译](INCREMENTAL.md)复用调用方对象。编译器按声明所在模块判断边界，方法、泛型实例和闭包沿用其声明归属。模块内的自动内联策略保持不变。显式内联提示、随工具链编译的标准库以及 `--lto` 允许跨模块内联。已经展开的调用点会记录对实际内联函数体的依赖。

包加载器解析导入、头文件实现与标准库模块，降级时以限定符号名将它们放到一个 `velo_ir::Program`。用 `--lto` 时，[`velo-opt`](../crates/velo-opt/src/lto.rs) 在这个单元内沿调用图传播实参和返回值，在内联前后结合局部 SCCP 清理死分支。以 `main` 为根跟踪直接调用和取址函数。间接回调、运行时原语和已发布的地址按保守规则处理。跨参数、返回值和块参数追踪同一对象的别名，只压缩布局受控且无引用字段或析构要求的局部对象，同时更新分配大小、加载、存储与副本。Rust 运行时仍通过 C ABI 链接。

[`--pgo-gen`](../crates/velo-opt/src/pgo.rs) 在首次优化前按函数名、块号和出边顺序分配 64 位槽。每次进入块和选择跳转边时，Cranelift 直接对该程序的私有数据段做一次原子加法。跳转表按原始 64 位索引检查，保留重复目标的独立槽和一个默认槽。内联后的副本沿用原槽号。正常退出时由 [运行时](../crates/velo-rt/src/profile.rs) 写临时文件，再替换当前目录下的 `velo.profdata`。

画像依次保存 8 字节 `VELOPGO1`、优化前 SSA 的 32 字节 SHA-256 摘要、小端 u64 槽数、各槽的小端 u64 计数，末尾为前述数据的 SHA-256 校验。读取大小基于本次程序的预期槽数。格式为 Velo 内部格式，编译器或 IR 改动后应重新训练。

反馈仅提供启发信息。入口命中至少 16 次且无冷标记的函数可获得 4 倍内联候选成本上限，`--lto` 本身将常规上限放宽到 2 倍。递归、`@inline(never)`、调用方增长和栈空间限制仍生效。未访问的非入口函数靠后生成。非入口块命中率至多为函数入口的 1/32，或单一前驱执行至少 8 次且通往该块的边合计至多占 1/4 时，标为冷块。后端优先生成热后继，并通过 Cranelift 冷块标记安排布局。参见 [CLI 复现步骤](CLI.md#全程序优化与性能画像)。

### 对照 IR 与机器码

在仓库根目录用同一次构建检查[平方和循环](../examples/stage17/hot_loop.vl)。独立程序应输出 `10416`。

```sh
velo build examples/stage17/hot_loop.vl -O3 --lto --emit-ir --emit-clif --emit-asm -o target/sum
```

| 选项 | 示例产物 | 观察内容 |
| --- | --- | --- |
| `--emit-ir` | `target/sum.before.ir`、`target/sum.after.ir` | 进入和离开 `velo-opt` 的 Velo SSA，块参数表示 φ 汇合，入口块参数表示形参。若启用 PGO，输入快照已经包含插桩或反馈标记 |
| `--emit-clif` | `target/sum.clif` | 提交给 Cranelift 进行指令选择前的函数、调用签名、基本块和 CLIF 指令，含宿主入口 `velo_main` |
| `--emit-asm` | `target/sum.s` | 目标架构及 CPU 特性、寄存器分配后的 Cranelift 本机指令清单，以及关联到 SSA 的重定位前机器码字节 |

三个开关可单独或组合使用，清单与目标文件均在成功链接后发布。它们与 `-o` 指定的程序位于同一目录，替换文件名最后一个扩展名得到各清单名称。汇编清单保留 Cranelift 的 VCode 诊断语法、符号引用和展开信息，适合查看生成结果，不能直接送入系统汇编器。只改选项再次构建时，旧的未请求清单会保留，请以本次命令列出的路径为准。

1. 在四份文件中查找 `Velo function sum_squares`。紧随的 `source` 行标出原文件、函数定义行和列。不同阶段的块号和寄存器号可能不同。
2. 在优化前找到 `call square`，再在优化后找到内联后的 `Mul`。每条 SSA 指令前的 `@xxxx` 是本函数内结果值号的十六进制形式，例如 `%12` 对应 `@000c`。
3. 在同一函数的 CLIF 和汇编中搜索**优化后**的标记。带溢出检查的整数乘法可能对应 `smul_overflow.i64` 和一条分支。汇编段末的 `# @000c  +008e..+009c` 表示相对函数首字节的十六进制偏移区间，左闭右开，后面列出该段机器码。实际编号与偏移随目标平台和优化而变。后端可折叠、合并或拆分指令，部分值没有独立机器码，另一些值会有多段。标记只表示 SSA 指令来源，不代表源码行号。

在 x86-64 上，每个函数还附带 `x86-64 disassembly`。纯 Rust 的 iced-x86 直接解码同次编译的机器码，按行显示相对函数入口的字节偏移、十六进制字节、SSA 标记和 Intel 语法指令。序言等缺少 SSA 标记的行显示 `-`。引用其他函数或数据的指令可能包含尚待链接的占位字节，行末的 `# reloc` 给出重定位种类、目标符号和加数。

解码从入口及 Cranelift 给出的机器基本块起点出发，沿直接跳转和顺序执行路径继续，遇到间接跳转、返回或陷阱即停止该路径。标有 `not decoded` 的空隙可能包含跳转表、常量池、对齐填充或不可达字节。其他架构保留 VCode 和 SSA 机器码区间。

只想在终端查看优化等级差异时可继续使用 `check --ir`，无须 AOT 链接。

```sh
velo check --ir -O0 examples/stage14/optimizer.vl
velo check --ir -O3 examples/stage14/optimizer.vl
velo build -O3 --emit-asm examples/stage14/optimizer.vl -o target/optimizer
```

[示例](../examples/stage14/optimizer.vl) 逐行输出 `80`、`6`。在 `-O3` 的 `checksum[4]` 中，`Totals` 字段拆成标量，四次迭代完全展开，`scale` 调用和循环内的下标检查消失。`lookup` 的下标来自未知参数，仍有越界分支。仅在已独立验证所有下标的压测中考虑 [`--unchecked-bounds`](CLI.md)，它允许移除后一类检查。

## 内存与调用约定

- 内部参数和结果使用 64 位槽。浮点数保留 IEEE 754 位模式，浮点运算时使用 Cranelift 的浮点指令。运行时导入按目标平台 C ABI 传递指针、整数和浮点值。
- [结构体布局](../crates/velo-ir/src/layout.rs) 依声明顺序对齐。布尔字段占 1 字节，字符占 4 字节，64 位数字与引用占 8 字节。嵌套值字段直接内联，末尾补齐至最大对齐值。[records.vl](../examples/stage6/records.vl) 中 `Table` 的字段偏移依次是 0、8、32，载荷共 40 字节，其中字符串引用在偏移 24 处。
- 结构体赋值、传值、返回和捕获时逐字段复制，引用字段增加强引用。无法提升到栈或拆分为 SSA 值的独立记录保留 ARC 存储。`ref var` 通过可写槽传递，嵌套字段和数组位置在调用前求值，返回时写回。
- 类实例共享身份。类的首字段指向实例附带的方法表，类上的 trait 方法从表中取函数地址间接调用。普通函数、固有方法和已解析的结构体方法直接调用。闭包记录保存代码地址和自由变量副本，调用时以环境为隐藏首参。
- 枚举记录包含标签和当前分支的载荷。传播 `Result` 错误时先跳到当前 `catch`，没有匹配边界时返回 `Err`。`Option` 的 `none` 沿函数出口传播。正常离开作用域、`return`、`break`、`continue`、`raise` 和 `?` 的提前退出均逆序执行对应作用域的 `defer`，再释放局部所有权。程序级致命陷阱打印 Velo 源码栈后终止进程，不做异常展开。

## 验证与范围

```sh
cargo test -p velo-ir -p velo-opt -p velo-codegen
cargo test -p velo-rt --test leaks
cargo test --workspace
```

[端到端测试](../crates/velo-codegen/tests/e2e.rs) 从 [Velo 示例](../examples/stage6/) 解析到机器码，检查 JIT 的标准输出、目标文件中的入口符号，并删除目标文件后启动独立程序比较输出。异常测试还覆盖清理顺序。[所有权测试](../crates/velo-codegen/tests/ownership.rs) 在 JIT 代码中读取实际强引用计数，检查循环中的闭包捕获、容器、异常载荷和临时值都已释放。运行时记录和泛型容器的所有权约定见 [运行时 ABI](../crates/velo-rt/RUNTIME.md)。

原生 JIT 和 AOT 支持同步函数、闭包、结构体和类、枚举、向量、切片、标量或字符串键映射、插值和[标准库](../stdlib/README.md)。`std.async.spawn` 将同步函数或可验证的闭包提交到线程池。`async fn` 在调用时计算实参，首次等待或调度后执行函数体。生成器第一次取值时启动工作线程，`yield` 与消费者同步，提前丢弃时执行已注册的清理。详见[执行边界与回归用例](STAGE27_AUDIT.md)。
