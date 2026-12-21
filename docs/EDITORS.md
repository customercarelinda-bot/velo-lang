# 在编辑器中使用 Velo

安装发行包后，可以直接使用随包提供的 `velo-lsp`、`velo-dap` 和 `velo`。初次安装请看[工具链、通用编辑器设置与排错](INSTALL.md)。如果选择从源码构建，在仓库根目录执行以下命令。

```sh
cargo build --release -p velo-lsp -p velo-cli -p velo-dap -p velo-rt
```

让编辑器能在 `PATH` 中找到 `target/release`，或在下文配置中指定可执行文件的绝对路径。Windows 下可在 PowerShell 中运行以下命令，然后从同一终端启动编辑器。

```powershell
$env:PATH = "$(Resolve-Path target/release);$env:PATH"
Get-Command velo-lsp, velo-dap, velo
```

语言标识为 `velo`，文件扩展名为 `.vl` 和 `.vlh`。客户端以标准输入输出方式启动 `velo-lsp`，不需要端口或启动参数。它处理增量文档更新，提供诊断、补全、悬停、定义跳转、文档符号和全文格式化。格式化时，服务器将当前缓冲区传给 `velo fmt --stdin`，再把编辑结果交还客户端。未保存的修改也会参与排版。

| LSP 初始化选项 | 默认值 | 用途 |
| --- | --- | --- |
| `debounceMs` | `150` | 编辑暂停后等待多少毫秒再分析，上限为 5000 |
| `formatterPath` | 留空 | 指定 `velo` 可执行文件。默认先找语言服务器同目录，再查 `PATH`，未找到时使用内置的共享格式化库 |

下面各节可独立使用。示例中的 `C:/tools/velo/` 代表本机存放可执行文件的目录，请按实际位置替换。

## 头文件与行内提示

打开[示例入口](../examples/stage18/src/main.vl)，用以下操作检查编辑器是否连上新版 `velo-lsp`。

| 操作 | 预期结果 |
| --- | --- |
| 在第一行输入 `include <geo` 或 `include "../include/geo` | 补全 `geometry.vlh`。引号优先查当前目录，尖括号直接查搜索目录。项目通过 `velo.toml` 中的 `[build]` 和 `include_dirs = ["include"]` 增加目录。 |
| 对 `norm_squared` 执行 **转到声明** 和 **转到实现** | 分别打开 [geometry.vlh](../examples/stage18/include/geometry.vlh) 与 [geometry.vl](../examples/stage18/src/geometry.vl)。在声明与实现处也可互跳。签名不一致时查看诊断。 |
| 查看 `batch`、常量泛型 `N` 和 `comptime` 代码块 | 分别显示 `Batch[Int, 3]`、`3` 和 `9`。把 `square(3)` 改成 `square(7)`，结果更新为 `49`，撤销后恢复。长数组会折叠展示。 |
| 悬停 `point` 或 `Point` | 可查看 `sizeof(Point) = 16` 和 `alignof(Point) = 8`。栈上值类型和未逃逸的栈分配候选分别标注。 |
| 悬停 `twice` | 显示 `@inline(always)`。若当前翻译单元可降级且存在直接调用，还会显示默认 `-O3` 优化管线在内联步骤实际消除的调用数。启用 LTO 或 PGO 的构建可能不同。 |

支持 LSP 3.17 的客户端可请求 `textDocument/declaration`、`textDocument/implementation`、`textDocument/inlayHint`。提示采用编辑器的颜色主题，不会写入源码。客户端如支持 `workspace.inlayHint.refreshSupport`，修改已打开的头文件后，服务器也会请求刷新依赖文件的提示。建议监听 `**/*.vl`、`**/*.vlh` 和 `**/velo.toml`，将磁盘变动通过 `workspace/didChangeWatchedFiles` 发送给服务器。

## 源码调试

支持 DAP 的编辑器可用 stdio 启动 `velo-dap`，选择 `launch` 并把 `program` 设为当前文件的绝对路径。语言服务由独立的 `velo-lsp` 进程提供。[调试与剖析指南](DEBUGGING.md)包含完整启动配置、条件断点练习和火焰图操作方法。

## VS Code

如果已经安装 Velo，在解压后的版本目录执行 `code --install-extension ./velo-vscode.vsix`。把工具目录加入用户 PATH 后，请完全退出并重新打开 VS Code，确保编辑器和集成终端都能找到工具。可在终端用 `code --list-extensions --show-versions` 确认 `velo-lang.velo-language` 已安装。

使用带调试支持的扩展时，打开已保存的本地 `.vl` 文件，按 **F5** 调试。适配器默认与 `velo` 同目录，可用 `velo.debugAdapterPath` 单独指定绝对路径。在编辑器右键菜单选择 **Velo: 生成性能火焰图** 可预览采样或插桩结果。

### 单文件

1. 按 `Ctrl+O` 打开已有的 `.vl` 文件。新建时，在扩展 0.1.1 及以上版本中按 `Ctrl+Shift+P` 搜索 `New Velo File`，或在 **文件 → 新建文件…** 中选择 **New Velo File (.vl)**。无需项目目录。
2. 编辑器会打开包含 `fn main()` 的未命名文档，右下角语言模式为 **Velo**。用 `Ctrl+S` 保存为 `hello.vl`。也可按 `Ctrl+N` 新建普通文本，再以 `.vl` 扩展名保存。
3. 从扩展 0.1.2 起，点击右上角的 **▶ Run Velo File** 即可保存当前文件并在集成终端运行。也可以按 `Ctrl+Shift+P` 搜索 `Run Velo File`。扩展会聚焦终端，输入数据后按回车。程序退出后输出保持可见。运行功能需要工作区信任。
4. 打开[交互示例](../examples/interactive.vl)，点击 **▶**，输入 `17 25` 后按回车，应看到 `17 + 25 = 42`。程序从源码目录读取相对路径。终端命令为 `velo run hello.vl`，生成独立程序可用 `velo build hello.vl -O3`。

Windows 桌面图标与 VS Code 内部的文件图标主题相互独立。需要更换双击打开的程序或恢复 Velo 图标时，见[文件关联与图标](INSTALL.md#文件关联与图标)。

### 预览汇编和运行基准

VS Code 扩展 2.0.0 沿用 `velo-lang.velo-language` 标识。升级时请同时更新 `velo`、`velo-lsp` 和 VSIX，随后执行 **Developer: Reload Window**。在受信任的窗口中打开本地文件，右键单击代码。

- **Velo: 预览当前函数原生汇编（--emit-asm）** 会保存当前 `.vl` 文件并运行 `velo build -O3 -C target-cpu=native --emit-asm`。需要本地 AOT 工具链。将光标放在函数体内，侧边只读视图按源文件和函数位置筛选各个单态化实例。构建产物写入临时目录。如果当前入口没有使用该函数，可能没有独立汇编。
- **Velo: 运行性能基准对比** 在集成终端运行 `velo bench --compare-cpp`。它测量仓库的六组基准，使用 g++ 和 Python 执行独立对照程序。默认在项目中查找 `benchmarks/suite/outputs.md5`，也可将 `velo.benchmarkRoot` 指向含 `suite/` 的 `benchmarks` 目录。正式运行会更新该目录下的 `V2_REPORT.md`。启用 `velo.benchmarkQuick` 后使用小输入，报告写入基准目录上一级的 `target/velo-bench/quick/report.md`。

选择 **Velo File Icons** 主题后，`.vlh` 图标右下角带有 **H**。要隐藏行内提示，可在 `[velo]` 中设置 `"editor.inlayHints.enabled": "off"`。

### 从源码安装

使用 Node.js 22.13 或更高版本，在源码仓库的 `editors/vscode/` 目录执行以下命令。生成的 VSIX 本身包含语言客户端、语法、代码片段和图标，语言服务器使用前面构建的本机程序。

```sh
npm install
npm run compile
npm run package:v3
code --install-extension ./velo-lang-v3.vsix --force
```

也可以在 VS Code 的扩展视图选择 **Install from VSIX**。在可信工作区打开 `.vl` 文件即可启动服务。在受限模式下仍可使用语法高亮、代码片段和图标。

若工具目录已在 `PATH` 中，可省略下面的路径项。按需将设置合并进用户 `settings.json`。

```json
{
  "velo.cliPath": "C:/tools/velo/velo.exe",
  "velo.debugAdapterPath": "C:/tools/velo/velo-dap.exe",
  "velo.serverPath": "C:/tools/velo/velo-lsp.exe",
  "velo.formatterPath": "C:/tools/velo/velo.exe",
  "velo.debounceMs": 150,
  "[velo]": {
    "editor.defaultFormatter": "velo-lang.velo-language",
    "editor.formatOnSave": true
  }
}
```

在命令面板执行 **Preferences: File Icon Theme**，选择 **Velo File Icons**。切换文件图标主题会影响整个工作台。如果保留原主题，是否采用语言提供的 SVG 由[该主题的图标规则](https://code.visualstudio.com/api/extension-guides/file-icon-theme#language-default-icons)决定。更新程序后可执行 **Velo: Restart Language Server** 重启服务。

## Neovim 与 nvim-lspconfig

将以下代码加入 `init.lua`。Neovim 0.11 及以上使用内置的配置接口，兼容新版 [nvim-lspconfig](https://github.com/neovim/nvim-lspconfig)。若仍在使用 Neovim 0.10，需先加载支持该版本的旧版 nvim-lspconfig，代码会使用对应的注册接口。

```lua
vim.filetype.add({ extension = { vl = "velo", vlh = "velo" } })

local server = {
  cmd = { "velo-lsp" },
  filetypes = { "velo" },
  init_options = { debounceMs = 150 },
  on_attach = function(client, buf)
    local opts = { buffer = buf }
    vim.bo[buf].expandtab = true
    vim.bo[buf].shiftwidth = 4
    vim.bo[buf].tabstop = 4
    vim.bo[buf].commentstring = "# %s"
    vim.bo[buf].omnifunc = "v:lua.vim.lsp.omnifunc"
    if vim.lsp.completion and vim.lsp.completion.enable then
      vim.lsp.completion.enable(true, client.id, buf, { autotrigger = true })
    end
    vim.keymap.set("n", "gd", vim.lsp.buf.definition, opts)
    vim.keymap.set("n", "gD", vim.lsp.buf.declaration, opts)
    vim.keymap.set("n", "gi", vim.lsp.buf.implementation, opts)
    if vim.lsp.inlay_hint and vim.lsp.inlay_hint.enable then
      vim.lsp.inlay_hint.enable(true, { bufnr = buf })
    end
    vim.keymap.set("n", "K", vim.lsp.buf.hover, opts)
    vim.keymap.set("n", "<leader>vs", vim.lsp.buf.document_symbol, opts)
    vim.keymap.set("n", "<leader>vf", function()
      vim.lsp.buf.format({ bufnr = buf, async = true })
    end, opts)
  end,
}

if vim.fn.has("nvim-0.11") == 1 then
  server.root_markers = { "velo.toml", ".git" }
  vim.lsp.config("velo_lsp", server)
  vim.lsp.enable("velo_lsp")
else
  local lspconfig = require("lspconfig")
  local configs = require("lspconfig.configs")
  server.root_dir = require("lspconfig.util").root_pattern("velo.toml", ".git")
  server.single_file_support = true
  if not configs.velo_lsp then
    configs.velo_lsp = { default_config = server }
  end
  lspconfig.velo_lsp.setup(server)
end
```

打开 `.vl` 文件后，`:set filetype?` 应显示 `velo`。在插入模式按 `Ctrl-X Ctrl-O` 请求补全。在普通模式按 `K` 悬停，`gd` 跳转定义，`<leader>vs` 查看符号，`<leader>vf` 格式化。新版可用 `:checkhealth vim.lsp` 检查客户端连接。详见 [Neovim 的 LSP 配置与补全](https://neovim.io/doc/user/lsp/)。

## Zed

先安装源码仓库 `editors/zed/` 中的 Zed 开发扩展。它向 Zed 注册 Velo、`.vl`、`.vlh` 和 `velo-lsp`，再将启动参数与初始化选项传给本机进程。这个适配器专注于 LSP，未提供 Tree-sitter 高亮语法。

1. 使用 rustup 安装 Rust。在命令面板中执行 **zed: install dev extension**，选择本仓库的 `editors/zed` 目录。Zed 会编译扩展。参见 [安装本地开发扩展](https://zed.dev/docs/extensions/developing-extensions)。
2. 将以下片段合并到 Zed 用户 `settings.json`。若已通过 `PATH` 启动服务器，可删除整个 `binary` 项。配置项格式参见 [Zed 语言设置](https://zed.dev/docs/configuring-languages)。
3. 打开 `.vl` 文件，确认右下角语言为 **Velo**。执行 **editor: format** 可手动格式化。

```json
{
  "languages": {
    "Velo": {
      "language_servers": ["velo-lsp"],
      "formatter": "language_server",
      "format_on_save": "on",
      "tab_size": 4,
      "hard_tabs": false
    }
  },
  "lsp": {
    "velo-lsp": {
      "binary": { "path": "C:/tools/velo/velo-lsp.exe" },
      "initialization_options": { "debounceMs": 150 }
    }
  }
}
```

如需单独验证扩展能否编译，在仓库根目录执行以下命令。WASM 只负责启动与配置，本机 `velo-lsp` 负责分析源码。

```sh
rustup target add wasm32-wasip2
cargo build --manifest-path editors/zed/Cargo.toml --release --target wasm32-wasip2 --locked
```

## Helix

将以下内容加入用户配置目录中的 `languages.toml`，或放在项目根目录的 `.helix/languages.toml`。配置字段参见 [Helix 语言与服务器配置](https://docs.helix-editor.com/languages.html)。

```toml
[language-server.velo-lsp]
command = "velo-lsp"
config = { debounceMs = 150 }

[[language]]
name = "velo"
language-id = "velo"
scope = "source.velo"
file-types = ["vl", "vlh"]
roots = ["velo.toml", ".git"]
comment-tokens = "#"
indent = { tab-width = 4, unit = "    " }
language-servers = ["velo-lsp"]
auto-format = true
```

用 `hx --health velo` 检查是否能找到服务器。该配置通过 LSP 提供格式化，未安装 Tree-sitter 语法时可能显示缺少语法高亮查询。打开文件后可用 `gd` 跳转到定义，`Space k` 查看悬停，`:format` 格式化全文。

## 快速验证

打开 [编辑器示例](../examples/editor.vl)。在 `main` 中依次尝试以下操作。

1. 悬停 `result` 查看推导出的整数类型，悬停 `pair.divisor()` 中的方法名查看 `###` 文档。
2. 从 `divisor` 跳转到 `impl Pair` 内的方法定义，再打开文档大纲查看 `Pair` 和 `main`。
3. 在构造 `pair` 的下一行临时输入 `pair.`，确认补全列表包含 `left`、`right` 和 `divisor`。改成 `std.math.` 查看标准库成员，然后撤销临时输入。

在函数体插入 `let count: Int = "oops"`，暂停输入后应出现类型诊断。改为 `let count=42`，确认类型错误消失，再执行全文格式化，检查赋值两侧的空格。最后撤销更改即可保留原示例。

如果没有诊断，先确认编辑器识别的是 Velo 文件、能找到可执行程序且语言服务器已连接。手动运行 `velo-lsp` 后没有欢迎文字属于正常现象，它会等待客户端协议消息。要检查磁盘上的源码，请运行 [`velo check`](CLI.md)。
