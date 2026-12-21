# Velo 自举编译器

在 Windows x64 上运行 `pwsh -File scripts/bootstrap.ps1`。Rust 宿主只负责首次编译与独立校验工具。脚本将 PATH 临时缩减为 Windows 系统目录，依次使用 Stage 1 和 Stage 2 的绝对路径重编同一工程，再用 [Velo 校验程序](../../tools/bootstrap.vl) 核对 PE 头、原始字节和 SHA-256。

```powershell
dist/stage2/velo_self.exe build compiler/velo_self -O3 -o target/rebuilt.exe
dist/stage2/velo_self.exe build examples/stage26/matrix.vl -o target/matrix.exe
dist/stage2/velo_self.exe build examples/stage26/matrix.vl --emit-obj -o target/matrix.obj
dist/stage2/velo_self.exe build examples/stage26/matrix.vl --target wasm32-wasi -o target/matrix.wasm
dist/stage1/velo_self.exe build examples/stage26/hld.vl --ssa -o target/hld.exe
dist/stage1/velo_self.exe --ir examples/stage25/pipeline.vl
```

## 两种构建配置

`src/main.vl` 根据 `freestanding` 选择入口。Stage 1 由 Rust 版 `velo build -O3` 生成，包含用于对拍的完整前端和两套降级路径。`--ssa` 使用 `sema.vl → ir.vl → opt.vl → backend/ssa.vl`，将每条边的 phi 并行赋值转换为机器操作。Stage 1 的 Wasm 输出也使用优化后的图。

Stage 1 的默认原生构建和 Stage 2、3 使用 `backend/driver.vl`。独立配置读取清单、头文件和配套实现，运行精简扫描器与共用的 `parser.vl`，用 `backend/lower.vl` 直接生成单赋值临时量和局部栈槽，执行常量折叠与代数化简。线性扫描按末次使用回收五个保留寄存器和溢出槽。函数按 UTF-8 字节排序，使用相对调用，PE 与 COFF 时间戳为零。Wasm 后端把同一组临时量分配到局部变量，控制流通过块编号分派。

独立配置支持编译自身使用的整数、布尔、向量、记录、静态调用、标量模式和控制流子集。它没有移植完整类型检查、自动释放、复杂装饰器、浮点、异步或 GPU。请先用 `velo check` 检查可信源文件。具体限制见[发布说明](../../docs/V3_RELEASE_NOTES.md)。

## Stage 1 诊断选项

| 选项 | 内容 |
| --- | --- |
| `--tokens` | 当前文件的词法种类、UTF-8 字节起止和已解码的字面值 |
| `--ast` | 当前文件的有序语法树，包含节点编号、区间和父节点的子链 |
| `--types` | 含头文件的类型、借用模式、常量求值和泛型实例 |
| `--raw-ir`、`--ir` | 优化前和优化后的函数、基本块、指令及控制流 |
| `--check` | 默认执行到优化后 SSA 验证。语法、类型或内部验证失败时返回非零状态 |
| `-I dir`、`--no-color` | 添加头文件搜索目录、关闭 ANSI 颜色 |
| `--dump` | 对拍协议。原文件 Token、展开头文件后的 AST、类型和优化后 IR |

## 数据流

- `span.vl`、`diag.vl` 使用半开字节范围，错误定位以 1 为行列起点。`loader.vl` 按引用链加载头文件，保留独立的源文本和偏移。引号路径先检查相对目录，尖括号搜索 `-I` 和清单的 `build.include_dirs`。
- `lexer.vl` 对缩进和括号分别维护栈，保留文档注释、插值边界和解码值。46 个保留字与上下文标识符分开编码。
- `ast.vl` 和 `parser.vl` 在 `@noarc` 解析期间向区域内的整数缓冲写入固定宽度记录。节点号是缓冲偏移，0 表示空链接。退出区域前一次性复制连续快照，供后续阶段使用。快照复制花费与树大小成正比。
- `sema.vl` 按节点编号保存作用域、声明引用、借用和类型信息。常量解释器有执行预算。调用点记录具体类型和常量参数，`ir.vl` 用这些替换生成实例。
- `ir.vl` 用独立的基本块编号和 SSA 值编号。分支和循环在合流处按前驱构造 phi。作用域退出时逆序展开清理，转移后的值失去原清理责任。`@noarc` 图禁止引用计数指令。
- `opt.vl` 对小型直线叶函数做内联，用可执行边和常量格折叠分支，对无副作用的标量执行循环不变量外提、支配范围内的值编号和死值消除。验证器检查操作数、存活性和支配关系。

## 复现和解释对拍

```powershell
pwsh -File scripts/bootstrap.ps1 -Differential
$env:VELO_TRACE_UNCOVERED = '1'
cargo run --release --locked -p velo-cli --example differential -- dist/stage1/velo_self.exe examples/stage25
```

不传样本路径时，Rust 驱动递归枚举 `examples/`、`stdlib/` 下的全部 `.vl` 文件。对拍在两个独立进程间进行，Stage 1 只接收路径。注册表示例在临时项目中发布并解析本地依赖。标准库模板按签名生成测试调用，请求 Stage 0 实际实例化。默认类型实参为 `Int`，常量实参为 `4`。

1. 比较每个 Token 的种类、源范围、解码值和结尾标记。
2. 将 Rust 的语法树和区域节点投影到同一规范形式，比较有序子节点、名称位置、操作符、表达式范围与声明标志。
3. 按源位置匹配 Stage 0 具体函数的返回类型、局部绑定和表达式。应用相同的泛型实参，解析 Stage 1 计算的维度，统一模块路径与范围类型的表示。
4. 独立校验 Stage 1 图的定义、边、phi 参数和支配关系。对能解释的优化后 IR 输入确定性探针，比较返回值、可变参数和可观测轨迹。系统调用使用符号结果，测试不会向外部系统发送请求。

脚本把每个文件的计数写入 `target/stage26/differential.tsv`。直接运行对拍器时可用 `--report=路径` 指定报告。设置 `VELO_TRACE_UNCOVERED=1` 可看到未覆盖的函数、解释器停止的位置和原因。

报告里的 `ir` 仅统计所有选定探针都完成的图。`unsupported` 包括缺少对应实例、解释器暂不支持的操作及耗尽执行预算的图。即使语法和类型完全一致，有未覆盖的 IR 时默认仍返回失败。显式传入 `-AllowPartialIR` 可运行部分覆盖检查，任何已发现的差异仍导致失败。抽样执行无法证明所有输入下的语义等价。

## 验收范围

详见[阶段 26 验收记录](../../docs/V3_ACCEPTANCE_REPORT.md)。固定点只证明独立配置能够重编自身。全仓语义对拍还有无法完整执行的图。
