# VeloPlay 游戏打包与验收

在 [Velo Studio 游戏版](../apps/velo-studio/README.md#从游戏模板到发布) 的「文件」菜单新建 2D 或 3D 游戏，按 F11 试玩。把图片、音效、字体和关卡放进工程根目录的 `assets/`，用侧栏「资产预览」检查素材。替换工程根目录的 `app.ico` 即可更换 Windows 图标。工具栏两个发布按钮分别生成独立 EXE 和可上传的静态站点。

## 先试一局《暮光航线》

[示例工程](../examples/games/07_star_ferry/src/main.vl) 使用两张像素画、一段 WAV 和中英文词表。按 W、S 或上下方向键升降，也可以按住鼠标或手指拖动。靠近金色信标得分，按空格或轻触游戏区释放带音效的脉冲，临时扩大收集范围。按 L 或点底部提示条切换语言。Esc 退出。

下列 PowerShell 命令从仓库根目录运行。源码版首次构建请先完成下一节。使用发行版时，把 `.\target\release\velo.exe` 换成该版编译器的路径。

```powershell
.\target\release\velo.exe bundle examples/games/07_star_ferry --preset desktop --icon assets/icons/velo-file-icon.ico -o dist/phase44/desktop
.\target\release\velo.exe bundle examples/games/07_star_ferry --preset itch-web -o dist/phase44/StarFerry.zip
```

### 选择预设

- `desktop` 默认输出项目的 `dist/desktop/`。在 Windows 构建 GUI 子系统的 EXE，在 Linux 上生成当前宿主的独立可执行文件。请分别在目标系统构建。两者都内嵌 VPAK。图标仅适用于 Windows，依次查找 `--icon`、工程根目录的 `app.ico` 和内置图标。输出目录中已有其他文件时会拒绝写入，避免误打包存档或日志。
- `itch-web` 默认输出项目的 `dist/<游戏名>.zip`。五个文件直接位于 ZIP 根目录。上传时选择 HTML 游戏并允许嵌入页面全屏。按 [itch.io 的 HTML5 上传要求](https://itch.io/docs/creators/html5)，导出器检查单个文件不超过 200 MB，解压后总量不超过 500 MB。资源集中在一个 `assets.vpak` 中，也受单文件限制。ZIP 导出不接受 `--icon`。

要直接指定可执行文件或本地静态站点目录，也可继续使用原命令。

```powershell
.\target\release\velo.exe bundle examples/games/07_star_ferry --assets examples/games/07_star_ferry/assets --icon assets/icons/velo-logo.ico -o dist/StarFerry.exe
.\target\release\velo.exe bundle examples/games/07_star_ferry --web -o dist/web
```

`bundle` 接受工程目录或单个 `.vl` 文件，省略时使用当前目录。显式传入的 `--assets`、`--icon` 和 `-o` 均相对执行命令的目录解析。省略 `--assets` 时会查找工程根目录下的 `assets/`，独立脚本则查找脚本旁的 `assets/`。输出目录要放在资源目录外。

## 从源码构建发布工具

Studio 游戏版已包含浏览器运行时。自行开发工具链时，使用同一套 Rust 工具链在仓库根目录构建。

```powershell
cargo build --release --locked -p velo-cli -p velo-rt -p velo-lsp
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
.\scripts\build-game-web.ps1
```

[构建脚本](../scripts/build-game-web.ps1) 把通用浏览器引擎放进 `target/web-runtime/`。也可以把整个 `web-runtime/` 放在 `velo.exe` 旁边。修改游戏源码只需重新执行 `bundle`。修改浏览器引擎或游戏 ABI 后请重建并同步这两个运行时文件。示例素材已随源码提供，需要重新生成时运行 `cargo run --locked -p velo-cli --no-default-features --example game_art`。

## 交付给玩家

**Windows x64**　分享 `dist/StarFerry.exe` 即可。程序使用 GUI 子系统，在启动时挂载内嵌的只读资源包。无需附带 Velo 编译器、Rust、项目源码或素材目录。目标机需要支持图形渲染的驱动。命令行省略 `--icon` 时使用内置 Velo 图标。

**Linux x64**　分享 `desktop` 目录中的 ELF 文件并保留可执行权限。发行时请在目标系统验证图形驱动、X11 或 XWayland、XKB、ALSA 和 udev。引擎启动窗口前会检查 `libxkbcommon.so.0`、`libxkbcommon-x11.so.0` 和 `libxcb-xkb.so.1`。如果键盘运行库缺失，错误原因会写入本地报告，此时依赖同一窗口系统的图形提示也不可用。无默认声卡时可继续静音运行。

**浏览器**　将整个 `dist/web/` 放到静态站点，或压缩目录里的五个文件，让 `index.html` 位于 ZIP 根目录。Netlify 可上传站点目录，itch.io 可上传 ZIP 并选择 HTML 游戏。允许嵌入页面全屏才能在 iframe 里使用全屏按钮。站点用相对路径加载所有文件，适合部署在子路径。

| 文件 | 用途 |
| --- | --- |
| `index.html` | 居中画布、加载进度、开始游戏、静音和全屏 |
| `game.wasm` | 由当前游戏的 Velo IR 编译而成的程序 |
| `assets.vpak` | 与桌面版使用相同格式的资源包 |
| `velo_play.js` | 浏览器接口与引擎绑定 |
| `velo_play_bg.wasm` | Rust 编译的窗口、渲染和音频引擎 |

请通过 HTTPS 或本机 HTTP 服务访问页面。直接双击 HTML 会受浏览器本地文件策略限制。服务器应把 `.wasm` 作为 `application/wasm` 返回。首次点击开始按钮会启用 Web Audio。默认优先使用 WebGPU，浏览器不支持时选择 WebGL2。若显卡初始化失败，可在网址末尾加 `?gl=1` 强制使用 WebGL2。

## 语言、输入与故障定位

把 UTF-8 词表放在 `assets/locales/`，表头为 `key,value`。参见[中文](../examples/games/07_star_ferry/assets/locales/zh.csv)与[英文](../examples/games/07_star_ferry/assets/locales/en.csv)。导入 [std.game.i18n](../stdlib/game/i18n.vl) 后，调用一次 `i18n.load` 即可切换整张表。路径可用 `locales/zh.csv` 或 `assets/locales/en.csv`。单表最多 8 MiB。缺列、空键、重复键和损坏的 CSV 都会使加载返回 false，并保留旧表。用 `i18n.last_error` 获取原因，`i18n.tr` 查不到时返回原键。

逻辑分辨率固定，窗口、DPI 和全屏变化会自动缩放居中。按 F11 切换桌面全屏，网页使用全屏按钮。窗口失焦会清除当前按键并暂停声音。原生版用 `VELOPLAY_RECORD` 和 `VELOPLAY_REPLAY` 指定输入录像路径，详见[输入与回放](VELOPLAY.md)。

桌面发布版遇到运行时 panic，会将游戏版本、系统信息、错误及可用的 Velo 和原生调用栈写入程序旁的 `crash_report.log`，并用对话框告知玩家文件位置。目录不可写时回退到用户状态目录的 `VeloPlay/<程序文件名>/`。没有调试符号时部分原生帧可能无法显示函数名。日志仅保存在本地。自动化时 `VELOPLAY_HEADLESS=1` 可关闭窗口和提示框。强制结束进程或系统断电无法保证生成报告。

## 资源规则与平台边界

- 打包时按相对路径排序。图片、字体、音频、地图等资源可用 `assets/skiff.png` 这样的路径读取，也可以使用包内短路径 `skiff.png`。保持文件名大小写一致。不要把机密文件放进素材目录。
- VPAK 按文件选择 zlib 压缩或原样保存。为便于桌面版流式定位，至少 1 MiB 的 WAV、OGG、MP3、FLAC 保持原样。索引和内容使用 CRC32 检查损坏，不提供加密。单文件最大 512 MiB，包最大 2 GiB，最多 100,000 个文件。拒绝符号链接和 Windows 目录联接。
- 网页版支持 `@game` 和 `main` 中单个 `Window.next_frame()` 主循环。每次让出控制权后，浏览器在下一帧恢复游戏。支持键盘、鼠标和触摸，暂未接入手柄与震动。Web Audio 在内存中缓存解码后的音频，单次合成时长上限为 120 秒。
- 浏览器游戏不能直接使用桌面文件系统、原生 TCP/UDP、系统进程或本机线程。导出器会报告缺失的宿主函数。可使用 `@cfg` 按 `wasm32` 区分平台。需要多窗口或原生联机的示例应使用桌面打包。
- Studio 的预览功能依赖 WebView2 解码器，单个文件预览上限 32 MiB，每次最多列出 4096 项。预览限制与 VPAK 打包限制独立。

## 复现验收

完成源码构建并安装下文的 Playwright 测试依赖后，运行 [`./scripts/test-game-presets.ps1`](../scripts/test-game-presets.ps1)。它重新打包两种预设，检查 ZIP 根目录，把游戏复制到空目录运行，并用浏览器从新解压的目录加载游戏。测试覆盖 WebGPU 自动选择、强制 WebGL2、双倍像素密度触屏模拟、语言双向切换和点击解锁音频。触屏模式直接轻触游戏触发脉冲。独立的 [10 万帧浸泡报告](VELOPLAY_SOAK_V5.md) 记录了显存、工作集和帧时间。

按前文生成两个版本后，在仓库根目录执行 `.\scripts\test-game-desktop.ps1`。脚本检查 Windows GUI 标志，对比 EXE 内嵌资源和网页资源的 SHA-256，并在空目录启动 EXE。仅《暮光航线》示例识别脚本设置的 `VELOPLAY_BUNDLE_TEST=1`，会在第 4 帧触发音效，在第 50 帧断言两张图片的尺寸并退出。

浏览器验收脚本使用本机 Chrome 或 Edge，启动临时回环 HTTP 服务，检查资源请求、画面颜色、连续帧、空格触发的非静音音频信号、静音切换与全屏。Node 和 Playwright 仅用于自动验收。可设置 `VELO_CHROMIUM` 指定浏览器路径。

```powershell
npm.cmd install --prefix target/phase38-test --no-save --ignore-scripts playwright-core@1.61.1
node scripts/test-game-web.mjs dist/web --controls --size=960x540
node scripts/test-game-web.mjs dist/web --gl --controls --size=960x540
node scripts/test-game-web.mjs dist/web --mobile --size=960x540
```

`--mobile` 在桌面浏览器模拟 390 × 844 触摸视口。对没有空格音效的 3D 模板加 `--graphics-only`。更多接口见 [VeloPlay 使用说明](VELOPLAY.md)。
