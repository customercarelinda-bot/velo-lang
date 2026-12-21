# Velo 3.0.0 阶段 26 验收报告

2026 年 12 月 17 日在 Windows x86-64 上执行。Rust 1.100.1，Cargo 1.100.1，Node.js 24.18.0。对应[发布说明](V3_RELEASE_NOTES.md)与[逐文件对拍数据](V3_DIFFERENTIAL.tsv)。

**结论**　独立自举配置的三阶段固定点、七个原生程序、工作区测试、VS Code 宿主测试与打包验证均通过。阶段 25 的全仓严格 IR 对拍未通过。186 张图未完成全部探针，不能据此宣称全语言等价。

## 三阶段固定点

从仓库根目录执行 `./scripts/bootstrap.ps1`，脚本为每次构建指定新的输出路径，成功后才将其移动到最终位置。Stage 0 使用 `cargo build --release --locked` 构建。后三次编译均传入 `build compiler/velo_self --no-pch -O3`，包含同一入口和同一份工程源码。

| 产物 | 实际构建者 | 字节数 | SHA-256 |
| --- | --- | ---: | --- |
| `dist/stage1/velo_self.exe` | Rust 版 `target/release/velo.exe` | 1,544,192 | `22ce0e923e9b6d73afffe8aa1919cca6488afc706a183bedab37dda0e5386b5c` |
| `dist/stage2/velo_self.exe` | Stage 1 | 421,888 | `e5e686832be1f8070a15b7aedc3ff4c6d6baad826446e90e817f0507d679ae15` |
| `dist/stage3/velo_self.exe` | Stage 2 | 421,888 | `e5e686832be1f8070a15b7aedc3ff4c6d6baad826446e90e817f0507d679ae15` |

- Stage 1 保留对拍工具和阶段 25 的图降级路径。Stage 2 和 Stage 3 选择 `freestanding`。只有后两者要求一致。Stage 1 是本次记录，其宿主链接元信息可能变化。
- 构建后两级时 PATH 只含 Windows 系统目录。静态导入检查显示 Stage 2 只导入 `KERNEL32.dll` 和 `SHELL32.dll`。没有回调宿主编译器或外部链接器。
- `tools/bootstrap.vl` 校验 PE32+、AMD64、可执行入口与零时间戳，读取全文件比较每个字节及 SHA-256，PowerShell 独立复算。未屏蔽字节、未修改元数据。截断、非零时间戳、单字节变化等 14 个负测均返回非零。
- 改动测试程序中的数值，得到不同的机器码和正确结果。在临时源码副本改动编译器版本横幅，重编后产生不同的编译器，修改的横幅可见，再次自编得到相同字节。交换两个函数的源码顺序，生成的 PE 也逐字节一致。
- 解压发行包后逐项校验清单，运行 `velo run` 与 `velo build -O3`。在新路径用包内 Stage 2 和包内源码重编，产物哈希与包内 Stage 2 相同，重编产物也能编译运行树链剖分。

## Stage 2 原生执行

以下为实测标准输出，各行按顺序列出。每项均要求编译和运行退出码为零，输出与预期完全相同。前四项另用 Stage 1 的 `--ssa` 路径交叉验证。

| 源文件（位于 examples/） | 覆盖内容 | 实际输出 |
| --- | --- | --- |
| `stage26/hld.vl` | 1,024 个节点、4,096 次路径与子树加法和查询，独立朴素算法核对 | 84022、11292840096 |
| `stage26/matrix.vl` | 96 × 96 有符号整数矩阵乘法，核对迹与加权和 | 240669、88500687 |
| `stage20/graph.vl` | 模块级 `@noarc`、区域图与嵌套成员 | 42 |
| `stage20/ast.vl` | 区域 AST 与只读参数 | 42 |
| `stage6/fibonacci.vl` | 递归调用 | 0、1、6765 |
| `stage6/sort.vl` | 向量原地写入、短路条件和迭代 | -2、0、3、5、5、9 |
| `stage25/pipeline.vl` | 头文件、编译期种子、静态函数、标量匹配 | 42 |

这些算法用例验证正确性。未对独立后端运行十万节点或双精度矩阵性能基准。`@noarc` 独立执行验证计算结果，完整生命周期检查与 ARC 指令断言另由宿主工作区测试覆盖。

## 构建、后端与编辑器

| 验收项 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` 和 `cargo check --workspace --all-targets` | 通过，无警告 |
| `cargo test --workspace --locked` | 1,107 通过，0 失败，0 忽略 |
| `velo test compiler/velo_self` | 23 通过，含多级 elif 与 else 的回归用例 |
| `crates/velo-cli/tests/stage26.rs` | 检查 PE 和 COFF 结构、重定位、符号、非法源码、Stage 2/3 字节、递归八参数溢出槽、重复初始化、WASI 和导出函数 |
| 独立 COFF 链接 | 验收时用系统链接器与 kernel32、shell32 验证入口和 I/O。生成 .obj 和 PE 本身不需要该链接器 |
| Wasm | 纯 Rust wasmi 执行 Stage 1 与 Stage 2 输出。输入 `4 10 -3 7 8` 得到 22，导出 add(18, -7) 得到 11。Stage 2、3 的 sum.wasm 相同。另验证短读短写、HLD、矩阵乘法与区域图 |
| `npm test` | 29 通过，0 失败，0 跳过。VSIX 版本 3.0.0，SHA-256 为 `100abb7db7fd6d9345cfc63974de9ea6bdf69cfb40c6ec9f6ed1c4d5d6f7945e` |
| 隔离 VS Code 实例 | 用发行目录分别执行 `scripts/test-vscode.ps1 -ReleaseDirectory dist/velo-v3.0` 和附加 `-SingleFile` 的测试，两次通过。覆盖真实终端输入输出、条件断点、监视、步入与继续、头文件导航、文档和火焰图 Webview、WASI 输出及浏览器胶水 |
| 依赖与导入表 | `scripts/audit.ps1` 通过。检查两份锁文件、318 个不同注册表包、12,033 份 Rust 源文件、VSIX 和四个程序的 PE 导入表。未发现 C++ 或 Python 工具链依赖。宿主使用 Windows 动态 CRT |
| 发布归档 | 逐文件清单、解压后摘要和归档 SHA-256 校验通过。归档摘要见 ZIP 旁的 `.sha256` 文件 |

工作区按 crate 统计如下。

| crate | 通过 | crate | 通过 |
| --- | ---: | --- | ---: |
| velo-ast | 7 | velo-cli | 137 |
| velo-codegen | 87 | velo-dap | 6 |
| velo-db | 11 | velo-doc | 6 |
| velo-gpu | 11 | velo-ir | 58 |
| velo-lexer | 45 | velo-lsp | 61 |
| velo-opt | 115 | velo-parser | 110 |
| velo-pkg | 11 | velo-rt | 131 |
| velo-sema | 292 | velo-wasm | 19 |

## 前端对拍与未通过项

| 目录 | 文件 | Token | AST 节点 | 类型位置 | 已完整执行的图 | 未完整执行的图 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| examples | 89 | 20,243 | 11,010 | 6,333 | 119 | 125 |
| stdlib | 22 | 19,999 | 8,404 | 4,013 | 230 | 61 |
| 全部 | 111 | 40,242 | 19,414 | 10,346 | 349 | 186 |

新增树链剖分用例曾暴露阶段 25 的 `ir_branch` 遗漏末尾 else 分支。修复后全仓对拍的类型缺失、类型差异、宿主错误和已探测差异均为 0。严格模式仍返回 1，原因是 535 张图中有 186 张未完成全部执行探针。涉及缺少可比实例、解释器未支持的操作以及执行预算。单独运行 `./scripts/bootstrap.ps1 -AllowPartialIR` 可以生成包含这些缺口的统计，仍会拒绝已观察到的差异。

以下命令可在仓库中复验严格模式。

```powershell
./scripts/bootstrap.ps1 -Differential
```

测试只在 Windows x64 运行。独立编译器尚未覆盖完整宿主语言、区域回收及其他原生目标，也未验证 Linux 或 macOS 上的发布包。
