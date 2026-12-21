# Velo 5.0 LTS 官网

本项目生成静态站点。首页包含 Studio 安装版、绿色版、CLI 和 VSIX 下载、六个标准库实例、实测图表、语法对比、Wasm 演练和游戏入口。游戏展厅在浏览器内运行，不需要服务器编译接口。

| 路径 | 来源 |
| --- | --- |
| `/#release` | [GitHub Releases](https://github.com/customercarelinda-bot/velo-lang/releases/tag/v5.0.0) 的四个软件包、更新日志和 SHA-256 清单 |
| `/#library` | `website/lab/gallery/` 下的六个完整程序 |
| `/#benchmarks` | `benchmarks/v5_results.json` 及随附的计时器、源码与输入生成脚本 |
| `/play/#defender` | 《长夜守望》浏览器游戏、源码浏览与完整工程下载 |
| `/learn/` | [Velo 5.0 教程](../docs/LEARN_VELO_V5.md) |
| `/gamedev/` | [游戏开发手册](../docs/GAME_DEV_MASTERCLASS_V5.md)与《天穹接力》完整工程 |
| `/docs/` | 全量离线 API 站点，按 Ctrl+K 搜索。保留 `/reference/` 兼容已有链接 |

## 本地构建

在 Windows x64 仓库根目录使用 PowerShell 7.3 或更新版本、Node.js 22.12 或更新版本、Rust 和 Chrome 或 Edge。工具可使用仓库内的 `.tools`。站点默认读取 `target/release/velo.exe`，正式构建按第 3 步用 `VELO_BIN` 选择 Studio 工具链。只在可信工作树运行，构建会执行教程、游戏及基准的本地代码。

1. 按 [Studio 文档](../apps/velo-studio/README.md) 构建 5.0 安装包和绿色版。运行 `./scripts/package-vsix.ps1`，再运行 `./scripts/release-v5.ps1`。后者会检查版本、哈希及绿色版和 CLI 内的工具链，执行解压后的 JIT 与 AOT。
2. 按[实测指南](../benchmarks/v4_arena/LTS.md)准备与本次 CLI 一致的结果。站点构建会重新生成基准源码 ZIP，校验 CLI 内的工具链指纹和逐项样本。重新测量时应避免并行编译和其他高负载作业。
3. 在仓库根目录执行以下命令，打包《长夜守望》并运行无窗口战役和读档测试。脚本默认使用 Studio 发布目录中的 `velo.exe`、`velo_rt.lib` 和 `web-runtime/`。设置 `VELO_BIN` 后，后续整站构建中的三款示例游戏也会采用同一套工具。

   ```powershell
   $env:VELO_BIN = (Resolve-Path 'apps/velo-studio/src-tauri/resources/tools/velo.exe').Path
   $env:VELO_RT_LIB = $null
   ./scripts/package-defender-v5.ps1 -Out dist/defender
   ./scripts/test-defender.ps1 -Out dist/defender -SkipBuild -SkipWeb
   ```

   [打包脚本](../scripts/package-defender-v5.ps1)用相对入口 `src/main.vl` 导出，调用本机 Rust 链接器裁去未用代码，检查输入、桌面程序和解压后的网页文件是否残留用户目录或仓库路径，并验证 Wasm、运行时与双端资源一致性。通过后输出 `desktop/VeloDefender.exe`、`VeloDefender.zip`、`VeloDefender-source.zip` 和 `SHA256SUMS`。省略 `-Out` 时输出到 `target/defender-v5/`，适合试构建。网站截图优先取 `target/defender-title.png` 与 `target/defender-battle.png`，缺失时取 `website/media/` 留档。
4. 默认仓库为 `customercarelinda-bot/velo-lang`。如需改用其他仓库，请在构建和验收时将 `VELO_GITHUB_REPOSITORY` 设为 `所有者/仓库名`，不要附带网址或凭据。构建需要 `dist/release-v5.0.0/` 下的六个文件，`test:release` 还需要这六个文件均已发布到 GitHub 的 `v5.0.0` Release。
5. 运行以下命令。浏览器测试可通过 `VELO_CHROMIUM` 指定浏览器可执行文件，设置 `VELO_SCREENSHOTS=1` 可在 `website/.generated/` 保留验收截图。

```powershell
npm.cmd --prefix website ci --ignore-scripts
npm.cmd --prefix website run build
npm.cmd --prefix website run test:layout
npm.cmd --prefix website run test:release
npm.cmd --prefix website run test:defender
npm.cmd --prefix website run test:api
npm.cmd --prefix website run preview -- --host 127.0.0.1
```

构建先实跑三本书、标准库注释、画廊、示例游戏和在线演练。Vite 将 GitHub Releases 的 HTTPS 直链、文件大小和 SHA-256 写入静态 HTML。检查脚本逐个核对发布链接与本地文件，并验证模块索引、教程链接及游戏资源。若只同步游戏且上次整站构建的输入均未变更，可使用 `npm.cmd --prefix website run sync:defender`。正式部署前仍需完整构建。

`test:layout` 可在 GitHub 发版前用于本地预览，检查桌面和手机布局、全部下载网址及校验值，不联网下载。正式发布时还要执行 `test:release` 核对下载文件本身。设置了线上域名时仅允许完整验收。

## 正式部署与验收

运行 `./scripts/check-release-v5.ps1 -NetlifyZip` 可重新校验所有下载文件、输出 Git 状态，并从最终站点生成 `dist/velo-lang-5.0.0-netlify.zip`。脚本逐文件校验 ZIP，根目录包含站点入口。

[正式站点](https://velo-lang.netlify.app/)对应 Netlify 项目 [velo-lang 的 Deploys 页面](https://app.netlify.com/projects/velo-lang/deploys)。采用手动部署。只上传 `website/dist/` 中的静态产物，根目录直接包含 `index.html`、`_headers`、`_redirects`、`games/`、`play/`、`learn/`、`gamedev/`、`docs/` 和 `assets/`。仓库根目录的 `dist/` 中还有其他软件发行包，切勿整目录上传。

下载中心通过 GitHub Releases 分发 `VeloStudio-Setup-5.0.0-x64.exe`、`VeloStudio-5.0.0-win64-portable.zip`、`velo-cli-5.0.0-x86_64-windows.zip`、`velo-lang-5.0.0.vsix`、`CHANGELOG_V5.md` 和 `CHECKSUMS-SHA256.txt`。即使关闭 JavaScript 也能下载。运行 `test:release` 会在桌面浏览器下载全部六个文件，核对文件名和 SHA-256，并在桌面及移动视口核对链接、文件大小与校验值。

先核对最新生产部署的实际网址和版本，再在内置浏览器中确认导航、搜索、游戏与下载。可通过以下命令追加自动化验收。脚本会真实下载文件，在 WebGPU 和模拟触摸 WebGL2 模式下检测游戏输入和音频信号。设备扬声器和真实手机仍需另行试听或实测。

```powershell
$env:VELO_SITE_ORIGIN = 'https://velo-lang.netlify.app'
npm.cmd --prefix website run test:release
npm.cmd --prefix website run test:defender
Remove-Item Env:VELO_SITE_ORIGIN
```

Git 标签只在完整源码提交和核对通过后创建。先检查 `git status --short --branch`、`git log -1` 和 `git tag --list v5.0.0`，再对确认过的提交使用 `git tag -a v5.0.0 -m "Velo 5.0.0 LTS"`。上传站点、创建标签、向远端推送各自独立。
