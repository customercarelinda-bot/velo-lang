# Velo 源码调试与火焰图

用[调试示例](../examples/stage23/debug.vl)复现一次条件断点，用[剖析示例](../examples/stage23/profile.vl)比较两种计时方式。以下命令在仓库根目录或包含这两个示例的发行目录运行。请确保 `velo`、`velo-dap` 与运行时静态库来自同一次构建。安装步骤见[安装指南](INSTALL.md)。

## 用 VS Code 调试一次循环

调试源码会在本机执行 AOT 链接。若启动时出现 `cannot start rustc`，请按[原生编译安装步骤](INSTALL.md#rust-与原生编译)配置 Rust 和系统链接器，再完全退出并重开 VS Code。可在编辑器的集成终端用 `rustc -vV` 检查路径。

1. 安装配套的 Velo 扩展，打开可信工作区中的 `examples/stage23/debug.vl`。若同时保留了多个版本，可把 `velo.cliPath` 和 `velo.debugAdapterPath` 设为新版可执行文件的绝对路径。默认从编译器所在目录查找调试适配器。
2. 在第 19 行 `let result = add_at(pos, values, i)` 左边栏右键添加条件断点，填写 `i == 1 and values.len() == 3`。按 **F5**，若提示选择调试器，选择 **Velo**。
3. 第二次迭代会停在调用前。此时 `total` 为 33，`ratio` 为 1.25。展开 `pos` 可见 `x = 20`、`y = 10`，展开 `values` 可见 3、5、7，展开 `scores` 可见两个键值对。在监视面板添加 `total + values[1] + pos.x`，结果为 58。
4. 按 **F11** 进入 `add_at` 第 6 行。在调用堆栈中可切换到 `main` 查看调用处的变量。按 **F10** 到第 7 行，`delta` 为 5。按 **Shift+F11** 返回 `main` 第 20 行，再按 **F5** 继续到程序退出。调试控制台会显示 `调试 Velo 1.25 105`。

单文件可直接使用默认配置。需要固定启动参数时，把下面的配置保存到项目的 `.vscode/launch.json`。

```json
{
  "version": "0.2.0",
  "configurations": [
    {
      "type": "velo",
      "request": "launch",
      "name": "Velo 当前文件",
      "program": "${file}",
      "cwd": "${fileDirname}",
      "args": [],
      "stopOnEntry": false
    }
  ]
}
```

`program` 可指向本地 `.vl`、项目目录或用 `-g` 构建的本机程序。源码和项目会自动编译到临时目录。用 `env` 对象指定子进程环境变量，用 `stdinFile` 指定输入文件，用 `veloPath` 为单次启动选择编译器。需要在终端逐行键入数据时，可使用编辑器右上角的运行按钮。

## 从其他 DAP 客户端启动

把 `velo-dap` 配置为 stdio 适配器，无需命令行参数。传输使用 `Content-Length` 按 UTF-8 字节计数的 JSON 消息。协议通道独占标准输入输出，程序的输出通过 `output` 事件返回。适配器与本机调试进程通过带会话令牌的回环连接交换暂停状态。只启动可信程序。

- 初始化后发送 `launch`，在收到 `initialized` 后按文件发送 `setBreakpoints`，最后发送 `configurationDone`。每次提交该文件的完整断点列表，传空数组可清除。其他编辑器请将上述配置中的 VS Code 变量替换为实际路径。
- 收到 `stopped` 后，用 `stackTrace`、`scopes`、`variables` 逐层查询。条件和 `evaluate` 支持变量、字段、下标、容器长度、算术、比较与短路逻辑。表达式不能修改程序状态或执行任意用户函数。
- 用 `continue`、`next`、`stepIn`、`stepOut` 恢复执行。每次暂停后重新请求帧与变量引用。运行中可发送 `pause`，结束时可用 `terminate` 或 `disconnect`。

当前支持本机启动，主线程到达下一处 Velo 语句时才响应暂停。阻塞在系统调用期间可能需要等待。调用栈只显示 Velo 源码帧，调用方变量取自进入调用时的快照。容器显示真实长度，单个容器最多展开 128 项。超长文本、过深的嵌套和单帧变量总量均有截断保护。此模式不支持附加任意运行中进程、逐个调试工作线程、Wasm 或 GPU 内核。

## 原生符号

```sh
velo build examples/stage23/debug.vl -O0
velo build examples/stage23/debug.vl -g --emit-object
velo build examples/stage23/debug.vl -O0 --no-debug
```

原生 `-O0` 自动开启调试，`--no-debug` 可关闭。普通 `velo build` 默认为 `-O2`，可用 `-g` 或 `--debug` 显式开启。开启时中端保留函数与语句边界，后端仍采用所选代码生成等级。调试插桩和局部变量保存有额外成本，测量发布性能时请关闭调试。

编译器用 Cranelift 最终指令位置生成行号表和函数范围，记录词法块、局部变量位置、结构体成员与偏移。ELF 和 Mach-O 对象包含 DWARF。Windows COFF 对象带有 CodeView 符号，使用 MSVC 系统链接器链接时再生成配套 PDB。仅生成对象时无需寻找单独的 PDB。调试构建会记录源码路径，分发前请检查是否含有本地目录信息。

## 生成和阅读火焰图

```sh
velo profile examples/stage23/profile.vl --mode sample -o sample.html
velo profile examples/stage23/profile.vl --mode instrument -o instrument.html
```

可将文件换成项目目录，用 `--` 透传程序参数。默认使用 `sample`、`-O0`，在当前目录生成 `flamegraph.html`。用 `-O3` 观察优化后的函数栈时，已内联的函数可能没有独立栈帧。计时在 JIT 编译完成后开始。报告包含内嵌 SVG、样式和脚本，可直接离线打开。VS Code 的 **Velo: 生成性能火焰图** 命令提供临时预览，保留文件请使用上面的 CLI 命令。

| 模式 | 数据来源 | 如何解读 |
| --- | --- | --- |
| `sample` | 独立采样线程约每毫秒读取活跃 Velo 调用栈 | 适合持续运行的热点。未等到定时采样就结束的短线程会采用实际返回时捕获的栈并标记，建议加大工作量后复测 |
| `instrument` | 每次函数进入和退出时读取单调时钟 | 适合短函数和递归分析。频繁调用会放大计时开销 |

横向宽度表示该调用路径的累计占比，纵向表示调用深度，同名函数在不同调用路径下分别统计。悬停查看自身耗时与累计耗时。自身耗时扣除了子调用，累计耗时包含子调用。点击某一帧放大该子树，使用返回或重置恢复视图。输入函数名可高亮匹配项。多线程的活动时间可以重叠，各线程合计可能超过实际经过的时间。
