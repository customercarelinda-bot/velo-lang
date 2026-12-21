# Velo 5.0 LTS · VS Code、Cursor 与 Trae

编辑 `.vl` 和 `.vlh` 文件时可使用语法高亮、代码片段、四空格缩进、括号补全和 `#` 注释切换。连接 Velo 语言服务器后，可使用诊断、补全、悬停类型与文档、跳转定义、符号大纲和文档格式化。

## 安装 5.0.0

1. 下载 `velo-lang-5.0.0.vsix`。在提供 VS Code 1.85 兼容扩展接口的桌面编辑器中，打开扩展面板的更多操作菜单，选择 **Install from VSIX…** 并选中该文件。若菜单名称不同，可在命令面板中搜索 `VSIX`。此包沿用扩展 ID `velo-lang.velo-language`。
2. 在 Windows x64 上，将 `velo-cli-5.0.0-x86_64-windows.zip` 完整解压到固定目录。保留工具链中的标准库和运行时。在编辑器用户设置中把 `velo.cliPath` 设为其中 `velo.exe` 的绝对路径。其他平台需要对应的本机工具链。
3. 打开受信任的工作区，打开或创建 `.vl` 文件，选择 **Velo: Restart Language Server**。输入 `main` 选取入口片段，保存后点击运行按钮，在终端检查输出。

5.0 的高亮支持 `@derive`、`@soa`、`?.`、`??`、Prelude 调用以及 `std.game.i18n` 等标准库模块路径。输入 `vsave` 可插入能保存和读取的进度记录，输入 `vsoa` 可插入适用于批量更新的粒子结构体。

## VeloPlay 游戏开发

在空白的 `.vl` 文件里输入 `vgame` 并选中代码片段，按 Tab 修改窗口设置。用右上角的运行按钮启动游戏，按空格播放音效。编写游戏入口时，输入 `@` 可补全 `@game`。输入 `Color.` 查看颜色常量，输入 `sfx.` 选择音效预设。输入 `std.game.` 可浏览绘图、物理、音频、3D 和联机模块。

语法高亮和片段随扩展提供。智能补全需要配套的新版 `velo-lsp`。若仍使用旧工具链，请将 `velo.serverPath` 和 `velo.cliPath` 指向同一次构建的语言服务器和编译器。

## F5 调试当前文件

将新版 Velo 编译器、运行时与 velo-dap 放在同一目录。在受信任工作区打开本地 .vl 文件，单击行号左侧设置断点，按 **F5** 启动原生调试。右键可编辑断点条件。在变量面板展开结构体、向量或映射，按 **F10** 单步、**F11** 步入，按 **Shift+F11** 步出。可用设置项 velo.debugAdapterPath 指定调试适配器的绝对路径。

单文件调试无需新建项目。按 **F5** 或点击编辑器右上角的调试按钮，扩展会保存当前源文件并启动 `velo-dap`。调试暂停后，**F5** 会继续执行。已有 Velo 调试配置的工作区沿用 VS Code 当前选择的启动配置，右上角按钮始终调试当前文件。

需要指定程序参数、工作目录或输入文件时，在「运行和调试」中创建 `launch.json`，选择 **Velo**。也可复制扩展中的 `templates/launch.json` 到项目的 `.vscode/launch.json`。例如在第一项配置中加入 `"args": ["--verbose"]` 或 `"stdinFile": "${workspaceFolder}/input.txt"`。原生调试时标准输入默认关闭，交互式输入请使用右上角的运行按钮。

## 性能、文档和 WebAssembly

在受信任的工作区打开 `.vl` 文件，按 **Ctrl+Shift+P** 或右键打开编辑器菜单。

| 命令 | 用途 |
| --- | --- |
| **Velo: 剖析性能并打开火焰图** | 选择采样或函数插桩模式。程序运行结束后在侧栏搜索函数或点击栈帧放大。要另存独立 HTML，可在终端运行 `velo profile main.vl -o flamegraph.html`。 |
| **Velo: 生成并预览 API 文档** | 从最近的 `velo.toml` 所在目录生成项目文档。单文件模式下生成当前 `.vl` 或 `.vlh` 文档。可在预览中搜索和切换模块，也可离线打开 `target/doc/index.html`。 |
| **Velo: 编译为 WebAssembly** | 执行 `velo build --target wasm32-wasi --emit-web-glue`，在 `target/wasm/` 下生成同名 `.wasm`、`.js` 和 `.html`。在通知中选择浏览器预览或定位文件。 |

以上命令会先保存当前文件。若生成失败，请在 **输出 → Velo** 检查编译诊断。TextMate 高亮覆盖 `@noarc`、`region`、`@kernel`、`extern "C"` 和 `@repr(C)`。

## 查看头文件、类型和性能

输入 `include "` 或 `include <` 可补全路径。引号会优先搜索当前目录，项目搜索目录在 `velo.toml` 的 `[build].include_dirs` 中设置。右键函数名，选择 **转到声明** 查看头文件，或选择 **转到实现** 查看函数体。在 **Velo File Icons** 主题下，头文件有独立的 H 角标。

行内提示展示推导类型、常量泛型和编译期结果。可在 Velo 专用设置里将 `editor.inlayHints.enabled` 设为 `off`。悬停可查看具体类型的布局、栈分配信息、内联属性和当前源码的优化预览。

在受信任的工作区右键单击编辑器，可使用以下命令。

- **Velo: 预览当前函数原生汇编（--emit-asm）** 保存当前 `.vl`，以 `-O3 -C target-cpu=native` 构建，在侧栏显示只读汇编。需要可用的本地 AOT 工具链。
- **Velo: 运行性能基准对比** 在集成终端运行 `velo bench --compare-cpp`。需要仓库内的基准套件及独立对照工具 g++ 和 Python。可把 `velo.benchmarkRoot` 设为含有 `suite/outputs.md5` 的目录。启用 `velo.benchmarkQuick` 可用小数据验证六组结果，保留正式报告。

## 新建或打开单个文件

选择 **文件 → 新建文件… → New Velo File (.vl)**，或按 `Ctrl+Shift+P` 搜索 `Velo: New Velo File (.vl)`。编辑器会打开带有 `fn main()` 示例的未命名 Velo 文档，无需打开文件夹或创建项目。按 `Ctrl+S` 保存为 `hello.vl`。已有的 `.vl` 文件可通过 `Ctrl+O` 直接打开。

## 在终端运行

点击编辑器右上角的 **▶ Run Velo File**，或从命令面板选择 **Velo: Run Velo File**。扩展会保存当前文件，用 `velo run` 启动程序并聚焦集成终端。第一次运行未命名文档时，请先选定 `.vl` 文件名。取消保存会中止运行。程序按源码所在目录解析相对路径。

在终端中输入数据后按回车。程序退出后，输出仍在终端内可见。按 `Ctrl+C` 可以中断正在等待输入的程序。需要独立程序时，在已配置 Rust 和本机链接器的终端执行 `velo build hello.vl -O3`。

运行按钮仅在受信任的窗口中可用。如果扩展找不到 `velo`，请在设置中搜索 `velo.cliPath`，填写可执行文件的绝对路径。自定义路径时无需在路径值内添加引号。

## 连接语言服务器

在 Velo 源码仓库根目录构建语言服务器、编译器、调试适配器和运行时。调试源码需要 VS Code 能找到 Rust 工具链与系统链接器。

```sh
cargo build --release -p velo-lsp -p velo-cli -p velo-dap -p velo-rt
```

将 `target/release` 加入 VS Code 所用的 PATH，或者在设置中填写可执行文件的绝对路径。Windows 上可使用以下格式。

```json
{
    "velo.cliPath": "C:/tools/velo/velo.exe",
    "velo.debugAdapterPath": "C:/tools/velo/velo-dap.exe",
    "velo.serverPath": "C:/tools/velo/velo-lsp.exe",
    "velo.formatterPath": "C:/tools/velo/velo.exe",
    "[velo]": {
        "editor.defaultFormatter": "velo-lang.velo-language",
        "editor.formatOnSave": true
    }
}
```

使用同一套发布工具链时只需指定绝对路径 `velo.cliPath`，扩展会优先使用同目录的 `velo-lsp` 和 `velo-dap`。省略 `velo.formatterPath` 时，服务器会在自身目录和 PATH 中查找 `velo`。VSIX 不含平台相关的可执行程序。可通过命令面板里的 **Velo: Restart Language Server** 手动重启服务，或查看 **输出 → Velo** 排查启动错误。

## 文件图标与代码片段

从命令面板打开 **Preferences: File Icon Theme**，选择 **Velo File Icons**。也可以在设置中使用 `"workbench.iconTheme": "velo-icons"`。切换图标主题会影响整个编辑器。扩展还单独注册了 Velo 语言图标，支持语言图标回退的主题可以直接显示它。

在空白的 `.vl` 文件输入 `main` 后选择代码片段。其他触发词包括 `fn`、`asyncfn`、`struct`、`impl`、`match`、`pf` 和 `test`。

## 开发和本地安装

使用 Node.js 22.13 或更高版本，在 `editors/vscode` 下执行以下命令。

```sh
npm ci
npm test
npm run package
code --install-extension velo-lang-5.0.0.vsix
```

测试在仓库内运行，使用 VS Code 的 TextMate 引擎核对词法器关键字和嵌套插值，并比较扩展图标与原始资源。打包时包含运行所需的语言客户端及其依赖。可选原生模块默认关闭。

准备正式包时，先构建本机 Release 编译器，在仓库根目录运行 `./scripts/package-vsix.ps1`。脚本会重新测试和打包，核对包内清单和资源，并检查片段的默认展开内容。通过后将 VSIX 复制到 `dist/`。
