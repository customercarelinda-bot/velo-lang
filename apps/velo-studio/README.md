# Velo Studio 5.0.0 · Windows x64

Velo Studio 使用 Tauri 2、系统 WebView2 和 CodeMirror 6。安装包和绿色版带有独立的 Velo 编译器、语言服务器、调试器、标准库及原生运行时。安装后不需要在 PATH 里添加工具，也不需要用户预装 Rust、Python 或 C++ 工具链。Studio 和编译器均为 5.0.0。安装目录、应用数据与 4.x 分离。卸载时若扩展名仍指向 Studio 5，会自动恢复之前的注册值。

## 选择安装方式

官网的下载按钮直连 [GitHub Releases v5.0.0](https://github.com/customercarelinda-bot/velo-lang/releases/tag/v5.0.0) 上的完整文件。请选择一个版本并下载同一发行版的 [CHECKSUMS-SHA256.txt](https://github.com/customercarelinda-bot/velo-lang/releases/download/v5.0.0/CHECKSUMS-SHA256.txt)。

- **[安装版](https://github.com/customercarelinda-bot/velo-lang/releases/download/v5.0.0/VeloStudio-Setup-5.0.0-x64.exe)** 核对后双击，按向导安装到当前用户目录。如果需要双击 `.vl` 和 `.vlh` 打开 Studio，勾选文件关联。安装器遇到缺少 WebView2 的情况会尝试联网获取引导程序。
- **[绿色版](https://github.com/customercarelinda-bot/velo-lang/releases/download/v5.0.0/VeloStudio-5.0.0-win64-portable.zip)** 核对后完整解压。双击 `VeloStudio\VeloStudio.exe`，始终保留旁边的 `resources` 目录。绿色版依赖机器上可用的 WebView2，不写入安装器文件关联。示例副本、草稿及界面偏好仍使用当前用户的应用数据目录。
- 如果已将某个扩展名明确指定给其他应用，Windows 可能保留原先的默认选择。在系统的“设置 → 应用 → 默认应用”里按扩展名搜索，再选择 Studio。也可以右键文件使用“打开方式”。
- 当前发布包未使用代码签名证书。请从可信来源下载，并将哈希与该版本公开的校验值进行核对。若系统策略阻止执行，请先咨询设备管理员。

在放有待核验文件和校验清单的目录中打开 PowerShell。校验绿色版时将第一行的文件名改成 `VeloStudio-5.0.0-win64-portable.zip`。

```powershell
$file = 'VeloStudio-Setup-5.0.0-x64.exe'
$records = @(Get-Content -LiteralPath CHECKSUMS-SHA256.txt -ErrorAction Stop |
    Where-Object { $_.EndsWith("  $file", [StringComparison]::Ordinal) })
if ($records.Count -ne 1) { throw 'Missing or duplicate checksum' }
$expected = ($records[0] -split '\s+')[0]
$actual = (Get-FileHash -LiteralPath $file -Algorithm SHA256 -ErrorAction Stop).Hash
if ($expected -notmatch '^[0-9a-f]{64}$' -or $actual -ne $expected) {
    throw 'SHA-256 mismatch'
}
$actual
```

## 第一次运行

1. 在“文件”中选择“新建算法竞赛模板”，用 `Ctrl+S` 保存到可写目录，后缀使用 `.vl`。
2. 选择“JIT 秒运行”，按 `F11`。在控制台下方输入 `11 31`，按回车，检查输出为 `42`。输入行也支持 `Ctrl+Z` 发送文件结束标志。
3. 点击左侧试管图标，添加输入 `-7 12` 和期望结果 `5`，点击“一键对拍”。可以更改期望结果来观察首处差异。
4. 若要调试，点击行号左侧设置断点。对需要输入的程序，在“运行 → 选择调试输入文件”中指定 `.txt` 或 `.in` 文件，再按 `F5`。调试时使用文件输入，普通运行时可以在控制台直接输入。

| 操作 | 快捷键 | 行为 |
|---|---|---|
| 新建、打开、保存 | `Ctrl+N`、`Ctrl+O`、`Ctrl+S` | 建议保存后再组织多文件工程 |
| 格式化 | `Ctrl+Shift+F` | 语言服务器调用内置的 `velo fmt` |
| 编译 | `F9` | JIT 模式执行静态检查，其他模式构建产物 |
| 运行 | `F10` | 原生模式可复用会话内当前文件最近一次成功构建的产物 |
| 编译并运行 | `F11` | JIT 直接运行，AOT 重新构建，Debug 进入调试，Wasm 导出文件 |
| 开始调试或继续 | `F5` | 支持断点、单步、栈帧和变量查看 |
| 停止 | `Shift+F5` | 停止本次任务 |
| 资源管理器、底部面板 | `Ctrl+B`、`Ctrl+J` | 展开或收起 |

## 从游戏模板到发布

「打开官方示例」提供《青苔哨塔》《柚子弹弓》和《琥珀空庭》。选择对应的 `tower_defense.vl`、`angry_slingshot.vl`、`voxel_arena_3d.vl` 后按 F11。详见 [游戏开发教程](../../docs/LEARN_GAME_DEV.md)。

点击「新建工程」或按 `Ctrl+Shift+N`。向导提供「2D 动作」「2D 塔防」「3D 探索」「常规脚本」和「算法题」五种模板。

1. 选择游戏模板后，输入英文工程名，选择父目录。Studio 会创建 `velo.toml`、`src/main.vl`、`assets/` 与 `app.ico`。目标目录必须尚未存在。
2. 选择「JIT 秒运行」，按 F11。[2D 动作模板](examples/game2d.vl) 用 WASD 移动，按空格冲刺、收集星星并避开巡逻球。[3D 模板](examples/game3d.vl) 中按住右键环视，WASD 漫游，Q 和 E 升降。按 Esc 退出。开启工具栏「热重载」后，可按 F11 启动游戏并用 Ctrl+S 保存刷新。
3. 将素材放入工程根目录的 `assets/`，单文件则放在脚本旁的 `assets/`。点左侧「资产预览」并刷新，按相对路径搜索。点击图片查看尺寸，选中音频后按播放试听，选择 TTF 或 OTF 字体后可直接修改试样文字。复制图标会复制含 `assets/` 的路径。PNG 与 SVG 使用隔离图片预览。CSV 和 XLSX 显示前 100 行、24 列，每格最多显示 256 个字符，支持放大，XLSX 读取首个工作表。CSV 与 SVG 上限为 4 MiB，其他文件为 32 MiB，单次最多扫描 4096 项。XLSX 展开后最多 24 MiB、512 个条目。隐藏文件和链接不列入预览。
4. 输入 `@` 可补全 `@game` 的窗口参数。在游戏代码中输入 `Color.`、`sfx.` 或模块名与点号查看可用成员。语言服务来自随 Studio 分发的 `velo-lsp.exe`。
5. 编写完成后打开对应的 `.vl` 文件。点击工具栏「打包游戏」，选择「桌面 .exe」或「网页 .zip」。打包与 F11 的编译模式相互独立，工程采用最近的 `velo.toml` 指定的入口。打包进度、错误与最终路径显示在控制台，停止键可取消任务。

| 工具栏操作 | 导出位置 | 分享方法 |
|---|---|---|
| 打包 .exe | `dist/desktop/<包名或脚本名>.exe` | 在根目录替换 `app.ico` 即可定制图标。将包含资源的 EXE 分享给 Windows x64 用户。 |
| 网页 .zip | `dist/<工程目录名或脚本名>.zip` | 三种游戏模板均使用单个 `Window.next_frame()` 循环。在 itch.io 的 HTML5 项目中上传整个 ZIP。若要本地测试，解压后用 HTTP 服务打开根目录的 `index.html`。 |

普通「导出 Wasm」编译模式面向脚本。需要游戏画布和 Web Audio 时选择「打包游戏 → 网页 .zip」。发布前请检查 `assets/` 中仅含可分发的内容，导出时会包含不在预览列表中的其他资源。

## 样例、产物与性能

- 样例面板按文件保存输入和期望值。它会先用 `--fast` 编译，再逐组运行。统一换行并忽略一个末尾换行，其余空格和内部空行参与比较。结果包括通过 AC、答案不符 WA、超时 TLE、运行错误 RE、编译失败 CE。时限作用于每组程序执行。
- `--fast` 使用本机 CPU 特性并省略部分下标检查，适合已验证的输入。不要把本地对拍器当成隔离沙箱，运行前务必确认代码可信。向其他电脑分发程序时需要考虑 CPU 指令集兼容性。
- 控制台结束时记录退出码、耗时与进程峰值工作集，按 1024 字节折合 1 KB。JIT 的执行时间含即时编译开销。单路输出超过 4 MiB 会停止程序。
- 产物位于源文件旁的 `target/velo-studio/`，按模式分别放入 `fast`、`debug`、`wasm`、`profiles`。修改头文件或其他模块后请按 `F11` 重新构建。原生 x64 可执行程序自带运行时，因此简单程序也可能超过 8 MB。Debug 可由内置 DAP 调试，不单独生成 PDB。Wasm 导出同时生成浏览器预览文件。
- 通过工具栏火焰图按钮执行插桩剖析，程序若需要输入，可在控制台提交。普通运行与插桩运行的耗时不能直接比较。

## 从仓库打包

`resources/tools/` 包含正式版 `velo.exe`、`velo-lsp.exe`、`velo-dap.exe`、完整标准库源码和文档、预编译镜像 `stdlib.vlib`、离线链接资源以及浏览器运行时。打包脚本按字节比对该镜像与编译器内置缓存，再通过 `velo check --timings` 验证一次导入全部模块时的命中数。工作目录产生的临时增量缓存不会进入发布包。

打包端使用 Windows x64、PowerShell 7、Node.js 和 npm、Rust MSVC 工具链及其本机链接环境。运行用户无需安装这些构建工具。推荐从仓库根目录执行以下命令。

```powershell
.\apps\velo-studio\scripts\package.ps1
```

[打包脚本](scripts/package.ps1)使用 `npm ci` 和已提交的锁文件构建前端，调用[工具链脚本](scripts/toolchain.ps1)准备静态 CRT 版本的工具链，随后调用 `tauri build` 和 NSIS，最后生成 ZIP 及两份 SHA-256。首次打包需要联网获取缺少的依赖、Tauri 的 NSIS 工具和插件。脚本会逐文件核对 ZIP，有 `7z.exe` 时还会解开 NSIS 安装包核对资源。

在 GitHub Actions 或其他设置了 `CI=true` 的环境中，`PATH` 必须包含 `7z.exe`。打包时会额外运行 Studio 独立 Cargo 工作区的测试。发布工作流在临时检出目录中同步版本后才运行打包脚本。若指定了 `VELO_RELEASE_VERSION`，它必须与 Tauri 和前端版本完全相同，格式为 `5.x.y` 或 `5.x.y-rc.N`。脚本还会核对编译器输出的版本和 Studio 可执行文件的产品版本。

- `-SkipNpmCi` 使用现有且匹配锁文件的前端依赖。
- `-OutputDirectory <路径>` 将安装包、绿色版和校验文件写到单独的预览目录，保留旧发行文件。
- 首次打包游戏版还需要 `rustup target add wasm32-unknown-unknown` 以及与根目录 `Cargo.lock` 中 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`。[Web 构建脚本](../../scripts/build-game-web.ps1)可直接使用系统 `PATH` 中的工具，版本不匹配时会给出安装命令。安装后的 Studio 已带有构建好的 Web 运行时。
- `-SkipTools` 使用现有 `target/studio/toolchain/x86_64-pc-windows-msvc/release/` 工具链及 `target/web-runtime/`，仍会执行隔离环境的编译自检。自检覆盖两份模板的桌面包、网页导出以及脱离外部素材目录读取 EXE 内的图片。
- `-SkipBuild` 只发布已有 Tauri 产物，需要 7-Zip 确认 NSIS 载荷和 Release 文件一致。修改源代码后应执行完整构建。

打包脚本将构建机上的 Rust 源码路径映射到 `/velo/` 下的虚拟目录，并对工具链和安装资源检查本地路径残留。安装版与绿色版均在 `resources/` 中附带项目的 MIT 许可证 `LICENSE` 和字体许可证 `OFL.txt`。

安装包、绿色包和校验文件输出到仓库根目录 `dist/`。Tauri 自身的 Cargo 工程独立于编译器工作区，前端和资源准备好后可单独运行下列测试。

```powershell
npm.cmd --prefix apps/velo-studio run test:game
cargo test --locked --release --manifest-path apps/velo-studio/src-tauri/Cargo.toml
```

## 安装与卸载验收

请在没有现存 Studio 5 配置的 Windows 测试账户中执行。安装阶段会临时关联 `.vl` 和 `.vlh`，保留 Studio 4 的快捷方式和原有默认值。脚本遇到现有 5.x 安装、正在运行的 Studio 或显式的 Windows 默认应用选择时会停止。

1. 在仓库根目录运行 `.\apps\velo-studio\scripts\check-install.ps1 -Phase Install`。脚本校验两份 SHA-256，解压绿色版，使用 `/S /NS /Associate` 将安装版装入唯一测试目录，比较两套工具链资源，并输出测试文件和工程父目录。静默安装默认不改文件关联，`/Associate` 用于明确选择关联。
2. 在资源管理器双击脚本给出的 `StudioVerify.vl`，按 `Ctrl+Shift+N` 创建「2D 动作」工程，选择脚本给出的 `Games` 目录。按 F11，游戏运行期间执行 `.\apps\velo-studio\scripts\check-install.ps1 -Phase Running`，确认进程使用安装版的工具链。
3. 退出游戏和测试用 Studio。执行 `.\apps\velo-studio\scripts\check-install.ps1 -Phase Uninstall`，移除本次测试安装和新建的测试配置。脚本会校验旧版程序、快捷方式和关联是否恢复，测试工程与绿色版留在 `target/studio/acceptance/` 中。
