# Velo 3.0.0 发布说明

2026 年 12 月 17 日 · Windows x86-64 · 本地发行包

这版提供日常使用的 Velo 工具链和能够重编自身的独立 Velo 编译器。工具链使用 Rust 和 Cranelift。独立编译器采用 Velo 编写的扫描、解析、降级、寄存器分配和机器码发射逻辑，原生程序直接调用 Windows 系统接口。实测范围与未通过的门禁见[验收报告](V3_ACCEPTANCE_REPORT.md)。

## 安装与验证

取得同一批次的 `velo-v3.0.zip` 和 `velo-v3.0.zip.sha256`。在存放这两个文件的目录执行以下命令。解压目标若已存在，请先保留现有版本，另选目录。

```powershell
$ErrorActionPreference = 'Stop'
$zip = (Resolve-Path -LiteralPath './velo-v3.0.zip').Path
$expected = ((Get-Content -LiteralPath "$zip.sha256" -Raw).Trim() -split '\s+')[0]
if ($expected -notmatch '^[0-9a-f]{64}$' -or (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) { throw 'Invalid SHA-256' }
$base = Join-Path $HOME 'Programs'
$install = Join-Path $base 'velo-v3.0'
if (Test-Path -LiteralPath $install) { throw "Already exists $install" }
Expand-Archive -LiteralPath $zip -DestinationPath $base
Set-Location -LiteralPath $install
$env:PATH = "$install;$env:PATH"
velo --version
velo run examples/stage26/matrix.vl
code --install-extension ./velo-lang-v3.vsix --force
```

矩阵示例依次输出 `240669` 和 `88500687`。终端里的 PATH 改动限当前会话。长期使用请把解压后的目录加到用户 PATH，完全退出再打开编辑器。详见[安装指南](INSTALL.md)。已有旧版本的用户请核对 `Get-Command velo,velo-lsp,velo-dap -All` 以及编辑器中的绝对路径。

本包的 Rust 宿主工具动态使用 Windows UCRT 和 VCRUNTIME140。缺少这些组件时请先补齐系统运行库。独立编译器仅导入 KERNEL32 和 SHELL32。

| 目录或文件 | 用途 |
| --- | --- |
| `velo.exe`、`velo_rt.lib`、`stdlib/` | 日常运行、检查、测试、原生和 Wasm 构建。常规原生 AOT 与调试还需要 Rust MSVC 工具链和系统链接环境 |
| `velo-lsp.exe`、`velo-dap.exe` | 语言服务和源码调试 |
| `velo-lang-v3.vsix`、`editors/vscode/templates/launch.json` | 本地安装的扩展与可选启动配置 |
| `stage2/velo_self.exe`、`compiler/velo_self/` | 独立 PE 编译器及其工程源码 |
| `tools/bootstrap.vl`、`MANIFEST.sha256` | 固定点验证程序和包内逐文件摘要 |

## 开发工具

- 在受信任的本地 `.vl` 文件设置断点后按 **F5**。单文件可以直接调试，已有调试配置时也可用右上角“调试当前文件”。支持条件断点、步入、步出、栈帧与变量查看。适配器路径由 `velo.debugAdapterPath` 指定。
- 命令面板增加“Velo: 剖析性能并打开火焰图”“Velo: 生成并预览 API 文档”和“Velo: 编译为 WebAssembly”。语法高亮覆盖 `@noarc`、`region`、`@kernel`、`extern "C"` 和 `@repr(C)`。
- v3 的日常工具链还包括增量缓存和 `--timings`、所有权检查、WASI 与原生多目标、GPU 计算内核、离线文档、包注册表及应用层 C ABI。GPU 执行需要适配器或软件后端，原生交叉链接按目标准备系统库。

## 在发行包内重编

从解压后的发行目录执行。重编独立编译器无需安装 Rust、Velo 宿主或外部链接器。

```powershell
./stage2/velo_self.exe build compiler/velo_self -O3 -o ./rebuilt.exe
if ($LASTEXITCODE -ne 0) { throw 'Rebuild failed' }
if ((Get-FileHash ./rebuilt.exe).Hash -ne (Get-FileHash ./stage2/velo_self.exe).Hash) { throw 'Rebuild differs' }
./rebuilt.exe build examples/stage26/hld.vl -O3 -o ./hld.exe
./hld.exe
./rebuilt.exe build examples/stage20/graph.vl --emit-obj -o ./graph.obj
./rebuilt.exe build examples/stage26/matrix.vl --target wasm32-wasi -o ./matrix.wasm
```

树链剖分输出 `84022` 和 `11292840096`。PE 可直接运行。COFF 对象可使用系统库 `kernel32.lib`、`shell32.lib` 和入口 `mainCRTStartup` 链接。Wasm 使用 WASI Preview 1 的标准输入输出接口。

## 自举边界

Stage 1 的 `--ssa` 将阶段 25 优化后的图翻译为 x64，Wasm 模式也可直接处理这类图。自举工程为 `freestanding` 配置选择精简扫描器、共享 Pratt 解析器和机器层降级，保留整数、布尔值、字节串、向量、固定布局记录、直接调用、标量分支和循环。普通局部变量有固定栈槽，临时值为单赋值形式。独立模式只提供一套优化策略，接受 `-O3`。相同配置下 Stage 2 和 Stage 3 的原始字节完全一致。

独立编译器尚未覆盖完整的类型与所有权检查、任意标准库、完整条件编译、泛型实例化、浮点、闭包、异步和 GPU 等特性。仅处理可信且通过宿主检查的输入。同名字段需要相同偏移，头文件原型核对参数数量，清单读取单行入口和搜索路径。向量和对象使用机器字句柄，独立配置下 `region` 内的对象随进程退出回收，长时间运行可能持续占用内存。完整的借用检查和区域释放请使用 `velo`。

## 从仓库复现

需要 PowerShell 7.3+、Rust MSVC、本机链接环境、Node.js 和 npm。命令在仓库根目录执行。

```powershell
./scripts/bootstrap.ps1
Push-Location editors/vscode
npm ci
npm run package:v3
Pop-Location
Copy-Item editors/vscode/velo-lang-v3.vsix dist/velo-lang-v3.vsix
./scripts/package-v3.ps1
```

打包脚本拒绝哈希不同的 Stage 2 和 Stage 3，保存旧的同名归档，并核对从新 ZIP 解压的数据。归档与哈希位于本地 `dist/`。未进行公开发布或代码签名。
