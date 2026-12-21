# Velo 0.1.0 依赖与发行产物审计

2026-12-16，`x86_64-pc-windows-msvc`，Rust 1.100.1。

**结论**　所查编译器、运行时、标准库、LSP 和项目构建脚本均未发现需要 C++ 库、C++ 编译器、Python 解释器或 Python 库的项目依赖。Windows 发行包的两个程序及四个 AOT 基准程序均通过静态 CRT 检查。该结论限定于下文的依赖图、构建路径与产物。

## 阶段 24 包、文档及应用层 FFI 复验

2026-12-17 在 Windows 上执行 `scripts/audit.ps1`，检查普通 Release 版 CLI、LSP、DAP、VSIX 和[系统库调用示例](../examples/stage24/ffi.vl)的 AOT 产物，审计通过。主锁文件包含 311 个包和 57 个构建脚本，当前 Windows 目标选中 269 个包。检查覆盖项目内 528 份源码与构建配置文件，以及注册表中 318 个不同版本的依赖包。

`velo-pkg` 使用 Rust 的 `semver`、`toml_edit` 和 `sha2`，HTTP 客户端使用标准库，Git 来源仍需本机 Git。`velo-doc` 通过 `velo-db` 提取声明，生成静态 HTML、样式与前端脚本。查看站点无需外部 CDN。

应用执行 `unsafe` 内的原生调用时，运行时用 `libloading` 加载动态库。实测示例在 Windows 上调用系统 UCRT，混合位宽 ABI 测试使用 Rust 编写的临时动态库。没有新增 C++ 或 Python 构建或运行依赖。静态导入表不能证明用户自行加载的第三方库具有何种传递依赖。首次获取 HTTP 注册表包时也需要信任索引来源。见[应用层 FFI](FFI.md)和[包完整性校验](PACKAGES.md)。

## 阶段 23 调试工具复验

在 Windows 上使用 `scripts/audit.ps1` 检查本次普通 Release 构建的 CLI、LSP、DAP、VSIX 与[调试示例](../examples/stage23/debug.vl)的 AOT 产物，审计通过。主锁文件包含 309 个包和 57 个构建脚本，当前 Windows 目标选中 267 个包。VSIX 含 208 个文件。调试信息写入使用 Rust 的 `gimli` 与 `object`，Windows 链接阶段由系统链接器生成 PDB。本次检查未重新构建静态 CRT 发行包。

## 阶段 22 GPU 复验

在 Windows 上执行 `./scripts/audit.ps1 -AdditionalBinary target/stage22/compute.exe`，对普通 Release 版 CLI、LSP 和[矩阵示例](../examples/gpu_matmul.vl)的 PE 导入表及延迟导入表检查通过。普通 Release 版依赖系统 CRT。下文静态 CRT 结果来自之前的发行构建，不覆盖这次的 GPU 可执行文件。

GPU 编译器直接使用 Naga 26，运行时通过 wgpu 26 和 pollster 接入系统图形接口。构建不需要独立的着色器工具链。实际执行依赖操作系统的图形驱动。PE 静态检查无法覆盖驱动及其运行时动态加载的所有组件。

对新依赖中的六个文件逐个核验了 crates.io 来源、版本、路径和 SHA-256。升级版本或文件内容变化会触发重新审查。

- `wasm-bindgen-shared` 的 `links` 携带版本元数据。`wasm-bindgen` 的链接参数限于 Emscripten 目标，本工作区未构建该目标。
- `ash` 使用动态加载 Vulkan 的路径。审计拒绝 `linked` 特性。`portable-atomic` 的相关文本用于检查编译器版本。
- `libloading` 中两份 `nagisa` DLL 是依赖包自身测试目录的样本，不参与项目的构建和链接。

## 可选的跨语言对照

[性能实验室](../benchmarks/suite/README.md) 的 6 份 `.cpp` 和 6 份 `.py` 仅供显式运行 `velo bench --compare-cpp` 时作为独立进程比较。项目的编译、链接、普通 `velo bench`、确定性数据生成器及工作区测试均无需安装这两个对照工具。审计只允许 `benchmarks/suite/` 下名称精确匹配这六个场景的对应文件，并单独统计数量。对[外部对照入口](../crates/velo-cli/src/bench/references.rs) 仅排除两个固定工具名常量及报告中的解释器标签，其他工具调用和外部绑定仍受扫描。输出目录的对照二进制不属于 Velo 发行产物。

## 复验

从仓库根目录使用 PowerShell 7.3 或更新版本。首次审计需下载两份锁文件涵盖的全部平台依赖。已有缓存和发行目录时可直接执行离线审计。

```powershell
cargo fetch --locked
cargo fetch --locked --manifest-path editors/zed/Cargo.toml
./scripts/release.ps1
$bundle = 'dist/velo-0.1.0-x86_64-pc-windows-msvc'
./scripts/audit.ps1 -BinaryDirectory $bundle -RequireStaticCrt
```

要同时检查四个基准的 PE 导入表，先用同一发行包重新编译。单独指定报告目录可保留仓库中的实测记录。

```powershell
./benchmarks/run.ps1 -Compiler "$bundle/velo.exe" -Runs 1 -ReportDirectory target/audit
$programs = 'fib','sort','matrix','hld' | ForEach-Object { "target/benchmarks/$_.exe" }
./scripts/audit.ps1 -BinaryDirectory $bundle -RequireStaticCrt -AdditionalBinary $programs
```

[审计脚本](../scripts/audit.ps1)使用只读的 `cargo metadata --locked --offline`。加 `-Verbose` 可查看特性和构建脚本路径。省略 `-BinaryDirectory` 会检查普通构建的 `target/release` 和 `editors/vscode/velo-language.vsix`，此时不应要求静态 CRT。未安装扩展开发依赖时脚本会说明已跳过 `node_modules`。其他操作系统可执行源码、依赖和 VSIX 检查，二进制导入表检查仅支持 Windows。

## 依赖与构建

| 清单 | 全平台锁定包数（含本地包） | 含构建脚本的包 | 按平台过滤后的包数 |
| --- | ---: | ---: | ---: |
| [根工作区](../Cargo.lock) | 308 | 57 | Windows MSVC 266 |
| [Zed 独立扩展](../editors/zed/Cargo.lock) | 89 | 17 | wasm32-wasip2 89 |

两份图按 Cargo 包 ID 去重，共 14 个本地包、318 个第三方包。脚本核对锁文件和解析图，检查启用的特性、原生链接声明、构建脚本、可疑文件类型，扫描了第三方包中的 12,033 个 Rust 源文件。仓库扫描包含 Rust、Velo、编辑器源码与配置、发布和基准脚本。文档中的语言比较、独立注释及审计规则文本不计作工具调用。工具链、构建缓存、发行目录、版本库、重解析点和生成的编辑器目录不参与源码统计。

锁文件包括其他平台和开发依赖。另用 `cargo tree --locked --offline -p velo-cli -e normal,build --prefix none --format '{p}'` 等命令按包去重，在本机得到 CLI 181 个包、代码生成器 145 个、运行时 94 个、GPU 编译器 39 个、LSP 133 个，均含入口包。未发现 `cxx`、`cc`、`bindgen`、`llvm-sys`、`pyo3` 等编译或绑定依赖。后端为 Cranelift 0.123.24，x86-64 目标上的汇编诊断使用纯 Rust 的 `iced-x86` 1.21.0 读取生成的机器码。`velo-rt` 直接使用 `regex`、`serde_json`、`sha2`、`base64`、`wgpu` 与 `pollster`。Velo 标准库的 `@extern` 通过 C ABI 调用 Rust 运行时。图标导出工具使用 `image`，压缩路径为 Rust 的 `miniz_oxide`。

- [语义分析构建脚本](../crates/velo-sema/build.rs) 对标准库文件排序、验证模块名并生成 Rust 嵌入索引。[查询数据库构建脚本](../crates/velo-db/build.rs) 对包括设备后端在内的编译输入计算缓存版本指纹。依赖的构建脚本还会探测 Rust 版本、目标与 Git 修订号。`libc` 含 FreeBSD 和 Emscripten 的条件探测，后者涉及 `emcc`，本次 Windows 构建未进入这些分支。
- [发布脚本](../scripts/release.ps1)调用 Cargo、扩展打包工具及系统归档工具，支持用 `-VsixPath` 提供已打好的扩展。[基准脚本](../benchmarks/run.ps1)调用编译器和本机程序。CLI 解析 Git 依赖时需要 Git，LSP 格式化调用 `velo fmt`。
- `unicode-width 0.1.14` 的上游源码包带有 `scripts/unicode.py`。该包使用已生成的 Rust 表，没有构建脚本，当前依赖图无需运行该文件。`windows_*_gnullvm` 包名标记目标平台，内含系统导入库。
- Zed 扩展单独解析。`prettyplease` 的 `links = "prettyplease02"` 用于发布版本元数据。`wit-bindgen-rt` 带有 WebAssembly C ABI 适配代码及预编译归档，构建脚本按目标选择归档。`wit-component` 内的 `libdl.so` 经检查文件头为 WebAssembly。这些文件不进入 Velo 主工作区的本机产物。

## VS Code 扩展

[package-lock.json](../editors/vscode/package-lock.json) 除根项目外含 307 项，其中 44 项可选。安装树复核得到 263 项，生产依赖 8 项。[.npmrc](../editors/vscode/.npmrc) 和发布命令省略可选项并禁用安装钩子。因此打包工具可选的 `keytar`、`node-addon-api` 与 `prebuild-install` 未安装，`@vscode/vsce-sign` 的安装脚本也未执行。`argparse` 的 `Python-2.0` 是许可证名称。检查安装目录和发行版 VSIX 的 204 个文件后，未发现 Python 脚本、解释器或原生 Node 插件。Node.js、npm 和 VS Code 属于扩展开发或宿主环境，它们自身的引擎实现不在 Velo 核心依赖图内。

## 机器码、链接与范围

JIT 由 Cranelift 在内存中生成机器码。AOT 由 Cranelift 输出目标文件，[链接步骤](../crates/velo-codegen/src/link.rs)调用 `rustc` 编译固定的 [Rust 启动入口](../crates/velo-codegen/tests/fixtures/aot_driver.rs)，并通过平台链接器链接目标文件和 `velo_rt.lib`。因此构建 Velo 和执行 `velo build` 仍需 Rust 工具链及本机链接环境。本机 `rustc -vV` 报告内部 LLVM 23.1.5。Velo 没有直接调用 LLVM 生成用户代码。工具链内部组件与操作系统自身的实现不在零依赖承诺内。

| 实测文件 | 直接导入与延迟导入 |
| --- | --- |
| 普通 Cargo release 及对应 AOT 程序 | 含 `VCRUNTIME140.dll` 与 UCRT 接口，依赖系统和 MSVC 运行库 |
| 发行包 `velo.exe`、`velo-lsp.exe` | 两者均导入 `api-ms-win-core-synch-l1-2-0.dll`、`bcryptprimitives.dll`、`kernel32.dll`、`ntdll.dll`，CLI 还导入 `ws2_32.dll` |
| 发行版生成的 `fib.exe`、`sort.exe`、`matrix.exe`、`hld.exe` | 仅 `api-ms-win-core-synch-l1-2-0.dll`、`kernel32.dll`、`ntdll.dll` |

Windows MSVC 发布时启用 `+crt-static`，AOT 启动入口保持一致。未见 MSVCP、libstdc++、libc++、Python 或 LLVM 动态库导入。静态检查依赖已知命名和调用模式，PE 导入表无法覆盖所有间接加载、运行时动态加载或静态归档内部实现。本次未实测 Linux、macOS 或其他架构的最终二进制。
