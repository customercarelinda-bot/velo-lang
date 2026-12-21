# Velo 5.0 LTS 文档、自举和依赖复验记录

2026-12-20 · Windows x64 · `velo 5.0.0`

**三本书和标准库注释共 81 个程序全部通过检查与运行。Stage 2 与 Stage 3 的完整可执行文件相同。** 根工作区运行 `cargo test --workspace`，1,513 项通过，0 失败，0 忽略，编译警告为 0。Studio 使用独立工作区，另计 16 项 Release 测试。

## 如何复验文档

| 来源 | 提取数 | 检查通过 | 运行通过 | 成功条件 |
| --- | ---: | ---: | ---: | --- |
| [语言规范](SPEC_V5_LTS.md) | 34 | 34 | 34 | 标准输出逐段匹配 |
| [入门、算法和工具库](LEARN_VELO_V5.md) | 34 | 34 | 34 | 提供输入并比对输出，HTTP 示例使用本机回环服务 |
| [游戏开发手册](GAME_DEV_MASTERCLASS_V5.md) | 6 | 6 | 6 | 按顺序复用资源，最后一段完成胜负两局 |
| [标准库](../stdlib/)的 `###` 注释 | 7 | 7 | 7 | 运行示例内的断言，另用 `velo test --doc stdlib` 复验 |
| **合计** | **81** | **81** | **81** | **100%** |

[逐段结果 JSON](verification-v5.json) 保留路径、代码起始行、输入、期望与实际输出，以及两条命令各自的结果。标准库断言由程序执行，因此相应条目的 `expected` 为空。49 个标准库源文件全部纳入扫描，有示例的模块包括 `ai`、`game`、`game.i18n`、`game.tilemap`、`img`、`math` 和 `num`。

[提取器](../tools/verify_all_docs/extract.rs) 识别 Markdown 的反引号与波浪线围栏。语言标记支持 `vl`、`.vl`、`velo`、`test`、`@test` 及空标记。语法产生式、命令和输出用其他语言标记区分。标准库用词法分析器识别文档注释，普通展示示例也会执行。带 `@test` 的示例复用 `velo doc` 的测试入口。

书中每段 Velo 代码前使用 `<!-- expect: 输出 -->`，可选 `<!-- stdin: 输入 -->` 和 `<!-- group: game -->`。换行用 `\n`，制表符用 `\t`，反斜杠用 `\\`。[运行器](../tools/verify_all_docs/main.rs) 统一 CRLF，移除末尾一个换行，其余内容精确比对。未闭合或空的示例、缺少预期输出、命令超时、运行失败及输出不符都会使复验失败。

运行器为每次验证新建工作目录，默认逐段隔离。同一本书的同名组共享工作目录。每段分别执行 `velo check` 和 `velo run`，每条命令限时 90 秒。游戏使用无窗口和静音模式，存档写入测试目录。[《天穹接力》工程](../examples/games/masterclass_v5/)另经桌面与网页预设打包。桌面版在独立目录跑出 `won 1125 lives 3` 和 `lost 0 lives 0`，网页版测试了浏览器启动及模拟触摸。该项未覆盖真实手机。

## 离线 API

直接打开[离线主页](../website/public/docs/index.html)，或将 `dist/Velo-5.0.0-API-offline.zip` 完整解压后打开根目录的 `index.html`。按 `Ctrl+K`，输入 `std.img.Image.split_grid`，按回车跳转到对应方法。复制站点时需要一起保留脚本、索引、样式和模块页。

- 49 个模块与源文件一一对应，另有 1,542 个 API 条目，共 1,591 条搜索记录。
- [离线测试](../website/scripts/test-api-v5.mjs) 校验每条记录指向的文件和锚点，并在断网的 Chromium 中对比内嵌索引与 JSON。10 组键盘搜索与跳转全部通过，无外部请求和脚本错误。
- 压缩包中 57 个文件的 SHA-256 与生成目录逐一相符。该次 ZIP 的 SHA-256 为 `37f58c76337fb19ef7c472a4463a336e95efa920c40ee4752443aee8de874da0`。重新打包时 ZIP 内时间戳可能变化。
- 网站保留已有的在线目录及 `/reference/` 链接。[网站构建脚本](../website/scripts/prepare.mjs) 同时生成离线目录。本次文档验证早于[官网发布](RELEASE_V5_LTS.md)。

## 自举固定点

[自举脚本](../scripts/bootstrap.ps1) 使用 `--no-pch -O3` 重新编译 [velo_self](../compiler/velo_self/)。生成 Stage 2 和 Stage 3 时，PATH 只保留 Windows 的 System32。每个阶段先写入本轮新建的目录，成功后再替换发布文件。

| 编译器 | 生成文件 | 文件字节数 |
| --- | --- | ---: |
| Stage 0，Rust Release 工具链 | `dist/stage1/velo_self.exe` | 1,679,872 |
| Stage 1 | `dist/stage2/velo_self.exe` | 477,184 |
| Stage 2 | `dist/stage3/velo_self.exe` | 477,184 |

[校验程序](../tools/bootstrap.vl) 检查 PE32+ 结构、时间戳和文件内容。Stage 2 与 Stage 3 连同填充字节一致。PowerShell 的 `Get-FileHash` 独立复核两个完整文件，得到相同的 SHA-256。

```text
8fa330adb76d9afd7f913ab668f251f6c6389cb0b7bc5b2eb83ea4ff3e83aea3
```

自举编译器的 23 项测试全部通过。Stage 2 另行编译并运行 7 个程序，覆盖树链剖分、矩阵、图、语法树、递归、排序和编译流程。两次改写同一路径的输入后，生成的二进制文件不同，输出依次为 39 和 61。本次固定点结论适用于 Windows x64。

## 依赖审计

[审计程序](../scripts/audit-v5.ps1) 在源码树中找到 4 份 Cargo.lock。根工作区 649 条，Studio 402 条，Zed 扩展 89 条，v4 基准项目 13 条，共 1,153 条，跨锁文件的相同版本重复计数。工具缓存、依赖安装目录与生成产物不参与锁文件盘点。

**结果**　在以下发布配置的编译器、运行时与标准库依赖图中，未发现 C++、Python、OpenSSL、native-tls 或 C 版 SQLite 依赖。TLS 使用 rustls 与 RustCrypto，本地数据库使用 redb。

| Cargo 查询范围 | 去重包数 | 启用 cc | 启用 ring |
| --- | ---: | ---: | ---: |
| 根工作区 Windows x64 MSVC | 490 | 0 | 0 |
| 根工作区 Linux x64 GNU | 487 | 0 | 0 |
| 根工作区 macOS ARM64 | 486 | 0 | 0 |
| velo-game 浏览器 wasm32-unknown-unknown | 171 | 0 | 0 |
| 根工作区合并所有平台的依赖图 | 632 | 1 | 0 |

本轮扫描了 651 个核心与 SDK 定位器源文件、96 个根工作区及其依赖的构建脚本入口，并检查了 CLI、LSP、DAP 和三个自举阶段的 Windows 普通及延迟导入表。Stage 2 和 Stage 3 只导入 KERNEL32.dll 与 SHELL32.dll。

**审计发现与修复**

- Studio 构建原经 `tauri-build → tauri-winres → embed-resource → vswhom → vswhom-sys` 编译 `vswhom.cpp`。现用 [Studio 私有的纯 Rust SDK 定位器](../apps/velo-studio/src-tauri/build-support/windows-sdk/src/lib.rs) 读取环境与注册表，检查 `kernel32.lib` 和 `rc.exe`。本机找到 SDK 10.0.28000.0，Studio Release 构建和测试通过。此前生成的 Studio 安装包及绿色版未重打包。
- 根锁文件仍有 `ring` 和 `cc`。前者未出现在普通及构建依赖图中。后者在全平台图中来自 `winit → android-activity`，编译 C++ 的 `game-activity` 特性关闭。另查明 `objc-sys` 的 `unstable-exception` 分支关闭。两份脚本的散列与对应特性都纳入复验。
- Studio 的独立构建仍通过 `embed-resource` 使用 `cc` 辅助定位工具，Windows 资源处理使用 SDK 的 `rc.exe`。系统 API、系统 C 运行库和设备驱动仍然存在。基准对照程序独立于工具链构建。
- 审计依据是锁文件、默认特性下的普通及构建依赖图、源码规则和本机 PE 导入表。Linux、macOS 和浏览器行反映 Cargo 解析结果，未对这些平台的所有二进制做原生实机复验。变更目标、特性或依赖版本后需要重新运行审计。

## 从仓库根目录复验

在 Windows x64 上使用 PowerShell 7.3 或更高版本，安装 Rust、Node.js 和 Chrome 或 Edge。可用 `VELO_CHROMIUM` 指定浏览器路径。以下命令会执行仓库内的示例程序，只在可信的工作树中运行。首次准备其他平台的依赖以及网站开发依赖时需要网络。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (Test-Path .tools/cargo/bin/cargo.exe) {
    $env:CARGO_HOME = Join-Path $PWD '.tools/cargo'
    $env:RUSTUP_HOME = Join-Path $PWD '.tools/rustup'
    $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
}
cargo fetch --locked
cargo fetch --locked --manifest-path apps/velo-studio/src-tauri/Cargo.toml --target x86_64-pc-windows-msvc
./tools/verify_all_docs.ps1
./target/release/velo.exe test --doc stdlib
./target/release/velo.exe doc stdlib -o website/public/docs
npm.cmd --prefix website ci --ignore-scripts
npm.cmd --prefix website run test:api
./scripts/bootstrap.ps1 -FixedPoint
./scripts/audit-v5.ps1
cargo test --workspace
```

在其他宿主上，先执行 `cargo build --release --locked -p velo-cli -p velo-rt -p velo-lsp -p velo-dap`，然后执行 `cargo run --locked -p velo-doc --example verify_all_docs` 即可单独复验三本书及注释。新报告写入 `target/verify_all_docs/report.json`，各目标的依赖清单写入 `target/audit-v5/`。
