<p align="center"><img src="assets/icons/png/velo-logo-128.png" width="88" alt="Velo"></p>

# Velo 5.0 LTS

[![Velo CI](https://github.com/customercarelinda-bot/velo-lang/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/customercarelinda-bot/velo-lang/actions/workflows/ci.yml) · [自动测试与版本发布指南](docs/CI_RELEASE.md)

Velo 是一门使用缩进划分代码块的静态类型语言，适合从单文件算法题一路写到有存档、音效和多语言界面的游戏。你可以用 JIT 直接运行程序，用 Cranelift 编译原生可执行文件，或把 VeloPlay 游戏打包到浏览器。

**[下载 Velo 5.0.0](https://velo-lang.netlify.app/#release)** · [在线运行](https://velo-lang.netlify.app/#play) · [入门教程](https://velo-lang.netlify.app/learn/) · [API 搜索](https://velo-lang.netlify.app/docs/) · [试玩《长夜守望》](https://velo-lang.netlify.app/play/#defender) · [更新日志](CHANGELOG_V5.md)

## 选择安装方式

[官网下载中心](https://velo-lang.netlify.app/#release)和 [GitHub Releases](https://github.com/customercarelinda-bot/velo-lang/releases/tag/v5.0.0) 提供 Windows x64 工具链和编辑器扩展。第一次写 Velo，推荐使用自带编译器、调试器和标准库的 Velo Studio。

| 使用场景 | 5.0.0 文件 | 安装与启动 |
| --- | --- | --- |
| Windows 桌面开发 | `VeloStudio-Setup-5.0.0-x64.exe` | 运行安装器，可选关联 `.vl` 和 `.vlh` 文件 |
| 免安装使用 | `VeloStudio-5.0.0-win64-portable.zip` | 完整解压，打开 `VeloStudio\VeloStudio.exe`，保留旁边的 `resources` 目录 |
| 终端、脚本和 CI | `velo-cli-5.0.0-x86_64-windows.zip` | 完整解压，将包含 `velo.exe` 的目录加入 `PATH`，新开终端运行 `velo --version` |
| VS Code、Cursor、Trae | `velo-lang-5.0.0.vsix` | 安装 CLI 后选择“从 VSIX 安装”，按[扩展指南](editors/vscode/README.md)设置 `velo.cliPath` |

本版 Windows 安装包未签名。下载同一版本的 [CHECKSUMS-SHA256.txt](https://github.com/customercarelinda-bot/velo-lang/releases/download/v5.0.0/CHECKSUMS-SHA256.txt)，在下载目录用 PowerShell 计算文件摘要，核对清单中同名文件的 SHA-256 后再安装。

```powershell
Get-FileHash -Algorithm SHA256 .\VeloStudio-Setup-5.0.0-x64.exe
```

Studio 需要 WebView2。安装版可在缺少组件时联网下载，绿色版使用系统已有的运行环境。详见 [Studio 安装与快捷键](apps/velo-studio/README.md)。

## 第一个程序

把下面两行保存为 [`add.vl`](examples/stage27/add.vl)。在 Studio 中按 **F11** 运行，输入 `17 25` 并回车，输出应为 `42`。

```vl
a, b = input_ints()
println(a + b)
```

使用命令行时，在文件所在目录打开 PowerShell。`check` 只做检查，`run` 会执行程序。

```powershell
velo check .\add.vl
'17 25' | velo run .\add.vl
```

再试试[管道与闭包](examples/stage27/pipeline.vl)。`|>` 把左边的结果传给下一步。第一条管道取出正数并排序，第二条管道用外部变量 `factor` 将每个数翻倍再求和。

```vl
nums = [4, -3, 8, 0, 1]
nums |> filter(x => x > 0) |> sorted |> println
factor = 2
nums |> map(x => x * factor) |> sum |> println
println(nums)
println(reversed(nums))
```

前两行输出分别是 `[1, 4, 8]` 和 `20`。最后两行可以用来对照原列表和逆序结果。

## 从一局游戏读懂工程

[![《长夜守望》战斗画面，点击在浏览器试玩](website/media/defender-battle.png)](https://velo-lang.netlify.app/play/#defender)

[《长夜守望》](examples/games/velo_defender_5/README.md)有三张地图、十八波敌人和三种防御塔。在风铃草原按 **1** 选择游侠塔，点弯道旁的 **+** 放置，按**空格**迎战。

想改第一波的难度，可以先读[波次表](examples/games/velo_defender_5/assets/waves.csv)，再到[游戏入口](examples/games/velo_defender_5/src/main.vl)跟踪数据如何影响出兵。关卡由 `std.csv` 读取，`std.game` 处理渲染和输入，子弹与粒子使用 `@soa` 布局。

安装命令行版后，在源码仓库根目录执行以下命令。退出游戏后可继续打包。

```powershell
Set-Location examples/games/velo_defender_5
velo run .
velo bundle --preset desktop
velo bundle --preset itch-web
```

桌面版写到工程的 `dist/desktop/`，Windows 和 Linux 需要分别在目标系统上构建。网页版 ZIP 写到 `dist/`，可上传到 itch.io。自行编译工具链时请先按[打包指南](docs/GAME_BUNDLE.md)准备 Web 运行时。

[从空目录做出《天穹接力》](docs/GAME_DEV_MASTERCLASS_V5.md) · [游戏开发在线手册](https://velo-lang.netlify.app/gamedev/) · [VeloPlay 引擎指南](docs/VELOPLAY.md) · [热重载示例](examples/phase42/hot/README.md) · [全部游戏示例](examples/games/)

## 文档与源码导航

| 想解决的问题 | 从这里开始 |
| --- | --- |
| 学语法、刷算法题、处理图片与表格 | [Velo 5 学习指南](docs/LEARN_VELO_V5.md) · [标准库示例](https://velo-lang.netlify.app/#library) · [标准库源码](stdlib/) |
| 查类型、内存管理和兼容性约定 | [5.0 LTS 语言规范](docs/SPEC_V5_LTS.md) · [链式比较、可选访问与派生](docs/STAGE42.md) |
| 管理包、编译和调试 | [命令行](docs/CLI.md) · [包管理](docs/PACKAGES.md) · [调试](docs/DEBUGGING.md) · [编辑器](docs/EDITORS.md) · [文档生成](docs/DOCS.md) |
| 选择平台与后端 | [目标与链接条件](docs/TARGETS.md) · [原生后端](docs/NATIVE.md) · [GPU 计算](docs/GPU.md) · [外部函数](docs/FFI.md) |
| 研究编译器 | [Rust 工作区](crates/) · [增量编译](docs/INCREMENTAL.md) · [Velo 自举编译器](compiler/velo_self/) · [回归测试](tests/stability/) |

## 从源码构建与贡献

准备支持 Rust 2024 的近期稳定版 Rust、Cargo 和宿主平台链接环境。Windows x64 建议使用 MSVC 工具链与 Windows SDK。在仓库根目录运行以下 PowerShell 命令。

```powershell
cargo build --release --locked -p velo-cli -p velo-rt -p velo-lsp -p velo-dap
.\target\release\velo.exe run examples/stage27/pipeline.vl
cargo test --workspace
```

发行包中的 `velo.exe` 和运行时使用 Rust 实现。请用它运行本页示例和游戏。[自举编译器](compiler/velo_self/README.md)使用 Velo 编写，Stage 2 和 Stage 3 支持编译自身所需的语言子集，尚不支持本页第一个示例中的顶层输入解包。

IDE、编辑器扩展与官网各有独立构建步骤，见 [Studio](apps/velo-studio/README.md)、[VS Code 扩展](editors/vscode/README.md)和[官网](website/README.md)。

提交修改前请阅读[项目开发规范](AGENTS.md)。报告问题时请附上系统、`velo --version`、最小可运行示例、执行命令、预期结果和实际输出。修复缺陷时请加入回归测试，运行 `cargo test --workspace`，并在拉取请求中说明验证结果。5.0 LTS 冻结核心语法和公开标准库 API。

## 复现发布测试

以下为 5.0.0 在 Windows x64 上的发布记录。各报告列出了运行条件、命令及覆盖范围。

| 检查 | 本次记录 | 复现入口 |
| --- | --- | --- |
| 工作区与文档 | 1,513 项工作区测试通过，81 段文档与标准库程序通过检查和运行 | [验证记录](docs/VERIFICATION_V5_LTS.md) · [文档校验脚本](tools/verify_all_docs.ps1) |
| 五条执行路径 | 160 个程序在 JIT、AOT 两种模式、Wasm 和自举版间比对，800 次运行全部吻合 | [测试语料与修复记录](docs/QA_BUGFIX_REPORT_V5.md) |
| 游戏引擎 | 100,000 帧浸泡测试 | [采样与环境限制](docs/VELOPLAY_SOAK_V5.md) · [游戏双端测试](scripts/test-defender.ps1) |
| 自举 | Stage 2 和 Stage 3 可执行文件逐字节一致 | [自举脚本](scripts/bootstrap.ps1) · [依赖审计](scripts/audit-v5.ps1) |

[性能实验室](https://velo-lang.netlify.app/#benchmarks)提供六组端到端计时。Velo 在其中五组的中位耗时低于常规 C++ 实现，在一组中低于手调 C++ 实现。结果包含进程启动与输入输出，受硬件、输入规模和具体写法影响。测试使用 `--fast`，该模式会跳过部分下标检查，请仅用于可信输入。

复测可在独立源码副本中按[复现指南](benchmarks/v4_arena/LTS.md)操作，避免覆盖发布时的[原始样本](benchmarks/v5_results.json)。g++ 与 Python 3 仅用于对应的对照程序。另见[完整计时报告](benchmarks/V5_ARENA_REPORT.md)与[增量构建和实体布局实测](benchmarks/V5_GAME.md)。

<details>
<summary>历史版本、审计与基准资料</summary>

- 4.x · [学习指南](docs/LEARN_VELO_V4.md) · [游戏开发入门](docs/LEARN_GAME_DEV.md) · [性能报告](benchmarks/V4_BENCHMARK_REPORT.md) · [调优记录](benchmarks/v4_arena/TUNING.md)
- 3.x · [语言规范](docs/SPEC_V3.md) · [发布说明](docs/V3_RELEASE_NOTES.md) · [验收记录](docs/V3_ACCEPTANCE_REPORT.md)
- 早期版本 · [初版规范](docs/SPEC.md) · [2.0 规范](docs/SPEC_V2.md) · [编译器审计](docs/AUDIT.md) · [后续审计](docs/STAGE27_AUDIT.md) · [性能报告](benchmarks/STAGE28_REPORT.md)

</details>

## 许可证

Velo 采用 [MIT 许可证](LICENSE)。分发源码或其重要部分时请保留版权声明及许可声明。第三方组件保留各自的许可证。VeloPlay 内置的[得意黑字体](crates/velo-game/assets/fonts/README.md)使用 [SIL Open Font License 1.1](crates/velo-game/assets/fonts/OFL.txt)，随游戏分发时请一并保留字体版权与许可声明。
