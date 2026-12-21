# Velo 5.0.0 LTS 更新日志

本版将编译器、标准库、Studio 和编辑器扩展统一到 5.0.0。Windows x64 用户可以安装 Studio，或解压独立命令行工具。语言语法和公开标准库 API 从本版起进入 LTS 兼容维护期。

## 获取与升级

[GitHub Release](https://github.com/customercarelinda-bot/velo-lang/releases/tag/v5.0.0) 提供下列文件及本更新日志。[官网下载中心](https://velo-lang.netlify.app/#release)使用同一组链接。源码采用 MIT 许可证，随附字体按 SIL Open Font License 1.1 分发。

| 文件 | 用途 |
| --- | --- |
| `VeloStudio-Setup-5.0.0-x64.exe` | 当前用户安装，内含 Velo Studio、编译器、语言服务、调试适配器与标准库 |
| `VeloStudio-5.0.0-win64-portable.zip` | 解压整个目录，启动 VeloStudio.exe |
| `velo-cli-5.0.0-x86_64-windows.zip` | 独立 CLI、LSP、DAP、标准库源码与预编译缓存、桌面运行库和网页游戏宿主 |
| `velo-lang-5.0.0.vsix` | VS Code、Cursor、Trae 等兼容编辑器的本地扩展 |
| `CHECKSUMS-SHA256.txt` | 四份软件包与本文件的 SHA-256 |

先将项目与存档备份到独立目录。用 PowerShell 的 `Get-FileHash -Algorithm SHA256 文件名` 核对下载文件，再安装或解压。请保留 CLI 目录结构，单独复制可执行文件会丢失链接和打包依赖。设置 `velo.cliPath` 指向新版 `velo.exe` 后重载编辑器。用 `velo --version` 核对当前路径，重新构建项目，避免混用旧版预编译缓存和游戏宿主。

## 语言与编译器

- 新增链式比较与空值安全链，支持按需派生 Debug、Clone、Eq、Json 和 Save。结构体数组可用 `@soa` 表达列式存储。
- 保留缩进语法和内置 Prelude。支持 JIT、原生 AOT、WASI、浏览器 WebAssembly 和 GPU 内核校验。
- 收紧无效 Wasm 导出与 GPU 工作组参数检查。改进未闭合字符串、括号与宏、头文件循环、递归泛型、借用冲突和编译期步数超限诊断。
- 强化优化后 SSA 支配关系、Phi 入边和控制流校验。增加提前返回、异常处理和闭包捕获下的析构与内存回归覆盖。

## 标准库与运行时

- `std.img` 支持打开、裁切、缩放、图集拆分和精灵图集制作。`std.csv` 与 `std.excel` 支持结构化读写，另有 ZIP 和 PDF 工具。
- `std.http` 提供 HTTP 客户端与本地服务，TLS 采用 rustls 和 RustCrypto。`std.db` 使用 redb，支持事务。`std.save` 支持存档与恢复。
- `std.num` 提供数组与矩阵计算。`std.ai` 提供有限状态机、行为树和强化学习工具。
- 加强截断或缺字段的图像、表格、ZIP、JSON 与存档检查。增加 ARC 分配审计、并发通道、互斥锁与增量查询压力测试。

## VeloPlay 与 Studio

- 增加固定逻辑分辨率、等比黑边适配、失焦输入清理、音频暂停、CSV 本地化、输入记录与回放。桌面崩溃报告可记录版本、调用栈和系统信息。
- 提供 `velo run --hot-reload` 与 `velo bundle --preset desktop`、`velo bundle --preset itch-web` 两种分发流程。桌面游戏可嵌入资源与图标，网页游戏支持触摸和首次交互解锁音频。
- Studio 提供五种项目模板、热重载开关、桌面与网页打包向导、图片、表格与音频预览。Windows SDK 定位逻辑已改用纯 Rust 实现。
- 新增完整塔防工程《长夜守望》和教程配套工程《天穹接力》。游戏展厅可以直接试玩并下载工程。

## 文档、性能与质量

- 发布 5.0 LTS 语言规范、入门与工具库教程、游戏开发手册。三个文档和标准库注释合计 81 个程序通过本机检查与实跑。API 站点覆盖 49 个模块。
- 以相同输入和输出校验比较整数排序、哈希表、图搜索、矩阵乘法、素数筛与文本聚合。官网提供逐次样本、运行参数和复现源码。结果仅代表当次测试环境。
- Windows x64 的 160 个标准程序分别经过 JIT、两种 AOT、Wasm 和自举编译器，核对标准输出和退出状态。游戏引擎分别完成桌面和 CPU 模式 100,000 帧测试。
- 三阶段自举通过，Windows x64 Stage 2 与 Stage 3 逐字节相同。完整散列和审计范围见源码仓库的 `docs/VERIFICATION_V5_LTS.md`。

## 已知边界

Windows 下载包面向 x64。Studio 使用 WebView2，缺少运行时的机器可能需要联网。安装包未进行发布者代码签名，SHA-256 用于核对文件内容。网页游戏需要通过 HTTP 或 HTTPS 提供资源，浏览器首次播放音频需要玩家交互。不同浏览器的全屏、图形与存储能力存在差异。使用 `--fast` 前请确认输入有效并完成常规构建的回归测试。
