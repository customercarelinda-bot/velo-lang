# Velo 命令行指南

在仓库根目录执行 `cargo build --release -p velo-cli`。Windows 的 PowerShell 可用以下命令让当前终端找到编译器。

```powershell
$env:PATH = "$(Resolve-Path target/release);$env:PATH"
velo --version
velo --help
```

每个子命令都支持 `--help`。源码诊断默认使用中文，`--lang en` 切换为英文。可用 `--color auto|always|never` 控制颜色。自动模式遵循 `NO_COLOR`，输出重定向时会关闭颜色。命令成功返回 0，编译、执行、测试或格式检查失败时返回非零值。

## 调试与性能剖析

| 命令 | 作用 |
| --- | --- |
| `velo build main.vl -g` | 写入原生调试信息并保留源码单步位置。可用长选项 `--debug` |
| `velo build main.vl -O0 --no-debug` | 关闭原生 `-O0` 默认的调试信息与断点插桩 |
| `velo profile main.vl` | 采样调用栈，默认生成可离线打开的 `flamegraph.html` |
| `velo profile main.vl --mode instrument -O2 -o calls.html -- arg1` | 对优化后的函数逐次计时，传入程序参数 `arg1` |

普通构建默认 `-O2`，剖析默认 `-O0`。详见[调试与剖析指南](DEBUGGING.md)。

## 构建目标

| 命令 | 作用 |
| --- | --- |
| `velo target list` | 列出主机、可用目标、sysroot 路径和安装状态 |
| `velo target add linux-x86_64` | 离线生成并校验目标静态库 |
| `velo target add macos-arm64 --from path/to/libvelo_rt.a` | 导入已有的平台运行时静态库 |
| `velo build main.vl --target wasm32-wasi --emit-web-glue` | 构建 Preview 1 模块和可离线运行的网页 |
| `velo build main.vl --target wasm32-wasip2` | 生成导出 `wasi:cli/run` 的 Preview 2 命令组件 |
| `velo build main.vl --target wasm32-browser` | 生成无宿主导入的浏览器核心模块 |
| `velo build main.vl --target windows-x86_64 --emit-object` | 只生成目标物件，跳过链接 |

完整示例、链接器环境变量和各平台的运行时覆盖范围见[多目标构建指南](TARGETS.md)。省略目标时仍按本机模式构建。单独指定 `--emit-web-glue` 会选择 `wasm32-wasi`。

## GPU 着色器

| 命令 | 作用 |
| --- | --- |
| `velo check main.vl --sema` | 检查所有内核并显示工作组维度和绑定数量 |
| `velo check main.vl --ir` | 查看设备 IR，有宿主入口时一并显示优化后的宿主 IR |
| `velo build main.vl -O3 --emit-wgsl --emit-spirv -o target/app` | 构建程序并输出独立的 WGSL 文本与 SPIR-V 二进制 |

两个导出开关可分别使用。单内核写入 `target/app.wgsl`、`target/app.spv`，多个内核在后缀前增加内核名。仅含内核的文件可以省略 `main`，请求导出时直接写入着色器。检查和导出无需本机显卡。运行时选择见 [GPU 指南](GPU.md)。

## 头文件、条件开关和缓存

`run`、`build`、`check` 和 `test` 共享以下前端选项。将编译选项放在传递程序参数的 `--` 之前。

| 选项 | 用法 |
| --- | --- |
| `-I DIR` 或 `--include-dir DIR` | 可重复添加搜索目录。相对路径从当前工作目录解析 |
| `-D NAME` 或 `--define NAME` | 启用同名的 `@cfg(feature = "NAME")`。可重复传入多个开关，名称区分大小写 |
| `--pch-stats` | 将 `PCH hit`、`PCH miss`、`PCH skip` 和路径发往标准错误 |
| `--no-pch` | 本次只读取源码，不读写 `.vlh.pch` |

项目可以在 `velo.toml` 中固定搜索目录。以下路径以清单所在目录为基准。

```toml
[build]
include_dirs = ["include", "third_party/inc"]
```

`include "local.vlh"` 优先查找包含方所在目录。`include <fast_algo.vlh>` 从搜索目录开始查找，命令行指定的目录优先于清单。预编译头随源码自动生成，建议在版本控制中忽略 `*.vlh.pch`。更改特性或优化等级无需清理缓存。遇到签名不符时，检查原型对应的同名实现、参数标签、借用方式及返回类型。详细规则见[语言规范](SPEC_V2.md#头文件与翻译单元)。

```sh
velo run examples/header_demo --pch-stats
velo check examples/header_demo/include/geometry.vlh
velo build examples/header_demo -I examples/header_demo/include -D simd -O3 --pch-stats
```

## 从项目到可执行程序

```sh
velo new my-app
cd my-app
velo check
velo run -- --name Ada
velo test -j 2
velo fmt --check
velo build -O3
```

`new` 使用目录名作为包名，在新目录中创建 `velo.toml`、`src/main.vl`、`tests/smoke.vl` 和 `.gitignore`。保留已有目录，避免覆盖文件。名称以英文字母或下划线开头，可含数字和连字符。模块名将连字符替换成下划线，例如 `my_app`。不要使用关键字、单个下划线或 `std`。

`run`、`build`、`check` 和 `test` 接受源码文件、项目目录或 `velo.toml`。在项目内省略路径时，工具向上查找最近的清单。指定文件时使用该文件作为入口，同时加载所属项目的依赖。独立文件可以直接编译。

| 命令 | 行为 |
| --- | --- |
| `velo run main.vl -- --name Ada` | Cranelift 在内存生成机器码。分隔符之后的参数原样交给 `std.cli.args()`，不包含编译器开关和程序名 |
| `velo check` | 检查项目入口、库、子模块和独立测试，成功时保持静默。不会执行程序或生成目标文件 |
| `velo check --timings` | 显示文件与函数检查的耗时、命中率及重新检查的函数。可预热后续构建的前端缓存 |
| `velo build --timings` | 在构建结果后列出各阶段命中率与重建函数，单独显示最终链接和发布耗时。详见[增量编译](INCREMENTAL.md) |
| `velo check main.vl --ast --sema` | 显示所选入口的语法树、类型、常量、函数实例和逃逸分析。显式传入 `--ir` 时才继续降级并显示 SSA |
| `velo build` | 以 `-O2` 构建项目并写入 `target/<包名>`。在 Windows 自动追加 `.exe` |
| `velo build src/main.vl -O3 -o bin/app` | 指定输出文件，自动创建父目录。单文件构建省略 `-o` 时默认与源码同目录、同名 |
| `velo build main.vl --emit-ir -o bin/app` | 输出 `bin/app.before.ir` 和 `bin/app.after.ir`，按基本块和 SSA 值号展示中端优化前后差异 |
| `velo build main.vl --emit-clif -o bin/app` | 在 `bin/app.clif` 中查看 Cranelift 指令选择前的函数、签名、块参数和操作 |
| `velo build main.vl --emit-asm -o bin/app` | 输出 `bin/app.s`，查看本机指令与相对函数起点的重定位前机器码区间。三种选项可组合，见[逐行对照](NATIVE.md#对照-ir-与机器码) |

构建完成后显示可执行文件路径、实际字节数、耗时和优化等级。同目录下保留 `.o` 或 `.obj`。支持 `-O0`、`-O1`、`-O2` 和 `-O3`。`run`、`test` 及 `check --ir` 默认为 `-O0`，`build` 默认为 `-O2`。当前 [AOT 链接流程](NATIVE.md) 需要本机 Rust 工具链、系统链接器和同一配置的 `velo-rt` 静态库。若单独复制编译器，可用 `VELO_RT_LIB` 指向该静态库。生成的独立程序无需这些构建工具。

### 全程序优化与性能画像

这三个选项仅用于 `velo build`。可以单独开启 `--lto`，也可以将它与任一 PGO 选项组合。训练和使用画像互斥。

| 选项 | 行为 |
| --- | --- |
| `--lto` | 统一优化入口、用户模块、头文件及实现和导入的 Velo 标准库，显示前后函数数目。即使显式选择 `-O0` 或 `-O1`，仍会运行全程序常量传播、内联和清理 |
| `--pgo-gen` | 对优化前的每个 SSA 基本块和每条控制流边插桩。训练程序正常退出时在**运行进程的工作目录**写入 `velo.profdata` |
| `--pgo-use=PATH` | 构建时读取画像，调整冷热布局，在启用内联的优化等级提高热点函数候选阈值。最终程序无需画像文件 |

以 [stage16](../examples/stage16/) 为例，在仓库根目录使用以下命令。Windows 上执行程序时可为文件名加上 `.exe`。

```sh
velo build examples/stage16 -O2 --lto --pgo-gen -o target/train
./target/train
velo build examples/stage16 -O2 --lto --pgo-use=velo.profdata --emit-asm -o target/scores
./target/scores
```

每次训练进程正常返回都会替换同名画像，多个进程不会累加。请选用有代表性的输入，在可写目录执行，需保留多份画像时分别改名。异常终止或强制结束可能没有写出新的画像。测量最终性能时请运行反馈版，训练版包含原子计数开销。

构建报告中的基本块、边及热点统计对应优化前的程序。两次构建建议使用相同的工具链、入口、源码、条件开关和优化等级。编译器发现版本、大小、内容校验或程序指纹不符时会拒绝读取。请重新训练并确认文件路径。参见[中端实现和边界](NATIVE.md#跨模块优化与性能画像)。

### 选择目标 CPU 和向量化策略

`run`、`test`、`check --ir` 和 `build` 均接受可重复的 `-C`。同一命令指定多次 `target-cpu` 时使用最后一项。CPU 选择作用于机器码生成，查看 SSA 不会显示最终指令集。测试子进程继承选项。

| 参数 | 行为 |
| --- | --- |
| `-C target-cpu=generic` | 默认使用目标架构的 Cranelift 基线，可生成便携 SIMD 指令 |
| `-C target-cpu=native` | 检测当前宿主和操作系统支持的扩展。构建产物在其他 CPU 上可能无法运行 |
| `-C no-vectorize` | 禁用自动 SLP 和循环向量化。保留循环展开、尾调用优化和显式 `std.simd` 运算 |

```sh
velo build -O3 -C target-cpu=native --emit-asm benchmarks/simd/dot.vl -o target/dot-auto
velo build -O3 -C target-cpu=native -C no-vectorize benchmarks/simd/dot.vl -o target/dot-scalar
velo build -O3 -C target-cpu=native -D explicit benchmarks/simd/dot.vl -o target/dot-explicit
```

在 `.s` 清单首行核对特性，在 `inner` 函数中比对指令。`-D explicit` 是这套[基准源码](../benchmarks/simd/dot.vl) 的条件编译开关。

### 检查边界优化

`velo build --fast` 在处理条件编译、缓存键和代码生成之前统一设置 `-O3 --lto -C target-cpu=native --unchecked-bounds`。与这些选项冲突的优化级别和 CPU 选项以预设为准。它只用于本机原生构建，不能与 Wasm 或不同架构的交叉目标组合。生成的程序可能需要当前 CPU 才有的指令。

**请先在保留检查的构建中验证输入范围。** 推荐先以 `-O3 --lto -C target-cpu=native` 测量，再用 `--fast` 和相同输入对照。预设不会允许浮点重排，也不保证每个程序都加速。见[实测和复现步骤](../benchmarks/STAGE28_REPORT.md)。

```sh
velo check --ir -O3 examples/stage14/optimizer.vl
velo check --ir -O3 --unchecked-bounds examples/stage14/optimizer.vl
```

第一条命令只消除能证明安全的下标检查，保留 `lookup` 的越界分支。第二条命令也会移除这个分支。

**仅限已验证输入的性能实验。** `run`、`build`、`test`、`check --ir` 均接受 `--unchecked-bounds`，在所有优化等级（含 `-O0`）生效。它跳过中端生成的单下标检查，越界可能读到错误数据、损坏内存或使程序崩溃。切片区间检查、整数溢出检查和运行时容器自身的防御性检查仍有效。

## 性能回归与跨语言对照

`velo bench` 使用当前运行的编译器比较 Velo 基线和优化版。可用 `--root <目录>` 指定含 `suite/` 的基准库。默认优先使用当前目录的 `benchmarks/suite/`，缺失时再查找可执行文件旁的 `benchmarks/suite/outputs.md5`。只有 `--compare-cpp` 会调用额外的本机对照工具。详细参数、算法和预期输出见[实验室手册](../benchmarks/suite/README.md)。

```sh
velo bench --generate-only
velo bench --compare-cpp --quick
velo bench --compare-cpp --case matrix
velo bench --compare-cpp
```

完整对照默认预热三次后实测十次，轮换版本顺序，按标准输出字节和已知 MD5 验证每次执行，写入 [V2_REPORT.md](../benchmarks/V2_REPORT.md)。小规模、单项或仅 Velo 的报告位于 `target/velo-bench/quick/report.md` 或 `target/velo-bench/full/report.md`。可指定 `--root` 选择含 `suite/` 的基准目录。请只运行可信的代码。

## 用项目库编写测试

[示例项目](../examples/cli_demo/) 通过本地包生成问候语，二进制和测试都从项目库导入 `welcome`。在仓库根目录运行以下命令。

```sh
velo pkg examples/cli_demo --offline
velo run examples/cli_demo -- --name Ada
velo test examples/cli_demo -j 2
velo test examples/cli_demo --exact unicode_name
```

`test` 递归发现项目内的 `@test` 零参数函数，包括主入口、库、子模块及独立测试文件。同一文件被多个入口加载时只执行一次。目录扫描跳过隐藏目录、构建目录 `target`、符号链接及含有独立清单的子项目。依赖包中的测试不会混入项目报告。

每项测试在独立进程中 JIT 执行。并行度默认采用可用逻辑处理器数，`-j 1` 可强制串行。其他测试会在某个用例触发 panic 后继续运行。汇总包含通过数、失败数、通过率、耗时和并行度。可以用 `--exact math.addition` 匹配模块限定名。不同文件有同名函数时，可再指定文件路径。

## 格式化

`velo fmt` 检查项目，`velo fmt src/main.vl` 只处理单个文件。格式化器根据 AST 和词法记号规范四空格缩进、运算符间距及声明间空行，保留注释和字面量。明确的缩进层级可自动修复。出现语法错误或无法确定的退格时，整批源码都不会写回。校验通过后逐文件原子替换。

在 CI 运行 `velo fmt --check` 可列出需要重排的文件并返回非零状态，所有源码保持原样。

`velo fmt --stdin` 从标准输入读取单个 UTF-8 文档，只把格式化结果写到标准输出。解析失败时通过标准错误返回诊断。语言服务器用这个接口格式化未保存的内容。

## 原生交互终端

运行 `velo repl` 后可输入表达式或函数。在缩进块之后输入空行提交，括号和三引号内可继续换行。

```text
>>> fn double(n: Int) -> Int:
...     return n * 2
...
>>> var n = 20
>>> n = n + 1
>>> double(n)
42
>>> let items = Vec.new()
... items.push(n)
>>> items[0]
21
>>> :quit
```

每轮只执行新输入。历史绑定、导入和闭包在会话内保留，标量与字符串直接回显，复合值以类型名显示。输入 `:cancel` 取消未完成内容，`:reset` 释放会话状态，`:help` 查看帮助。编译错误可就地修正，运行时的致命 panic 会退出进程。可用标准输入管道执行一段会话脚本，非终端模式不打印提示符。

## API 文档与示例测试

```sh
velo doc --open
velo doc std -o target/standard-library
velo test --doc
velo test --doc std --exact 'std.math.gcd#1'
```

生成器默认将项目和内置标准库写入 `target/doc/`。用 `--no-std` 限定为本地文档。查看[文档示例的写法与离线检索](DOCS.md)。本机程序的 `extern "C"` 声明、库选择和 `unsafe` 约束见[原生接口指南](FFI.md)。

## 清单、缓存与锁文件

`velo pkg add`、`remove`、`update` 会重新解析依赖图。`velo pkg pack` 生成可重复构建的源码包，`velo pkg publish --registry DIR` 发布到指定目录，注册表也可以是 HTTP 索引。首次拉取前请确认来源可信。完整格式和校验说明见[包管理指南](PACKAGES.md)。

```toml
[package]
name = "my-app"
version = "0.1.0"
entry = "src/main.vl"

[lib]
path = "src/lib.vl"

[dependencies]
greetings = { path = "packages/greetings" }
# 替换为实际仓库后启用
# codec = { git = "https://example.org/team/codec.git", tag = "v1.0.0" }
```

入口和库路径相对于声明它们的清单解析。`[lib]` 可省略，存在 `src/lib.vl` 时自动识别。库项目可只提供库入口。依赖表键是代码中的模块名，`from greetings import greet` 只能访问公开成员。所有直接、传递依赖共享一张模块表，同一别名必须指向同一入口，否则报告冲突。

- `velo pkg` 递归解析图，拒绝循环依赖，在成功后生成 `velo.lock`。项目编译也会自动解析已声明的依赖。请将锁文件纳入版本控制。
- Git 依赖需要系统 Git。可用 HTTPS、SSH、本地仓库路径或本机 `file://` URL。可选的 `rev`、`branch`、`tag` 三者互斥，省略时采用 HEAD。锁文件记录具体提交，缓存位于 `.velo/git/`。
- `velo pkg update` 或 `velo pkg --update` 重新解析 Git 引用和注册表中的兼容版本。固定的提交哈希仍指向原提交。
- `velo pkg --offline` 只用本地路径和已缓存的依赖。缺少所需缓存时终止并保留旧锁。路径依赖直接读取本地源码，修改后即可重新编译。
