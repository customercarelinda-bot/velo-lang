# Velo 5.0.0 LTS 发行与验收

[官方网站](https://velo-lang.netlify.app/) · [版本 v5.0.0](https://github.com/customercarelinda-bot/velo-lang/releases/tag/v5.0.0) · [更新日志](../CHANGELOG_V5.md) · [SHA-256 清单](https://github.com/customercarelinda-bot/velo-lang/releases/download/v5.0.0/CHECKSUMS-SHA256.txt)

## 获取发行包

Windows x64 用户可从[官网下载中心](https://velo-lang.netlify.app/#release)或 GitHub Releases 下载。两处使用同一版本的四份二进制包。GitHub 自动生成的源码压缩包另列，不包含预编译工具或安装包。

| 文件 | 内容与检查方式 |
| --- | --- |
| `VeloStudio-Setup-5.0.0-x64.exe` | 当前用户安装程序。查看文件版本并核对 SHA-256 后运行。 |
| `VeloStudio-5.0.0-win64-portable.zip` | 绿色版。解压整个文件夹，运行 VeloStudio.exe，保留 resources。 |
| `velo-cli-5.0.0-x86_64-windows.zip` | CLI、LSP、DAP、标准库、预编译缓存和双端运行库。与 Studio 的配套工具逐文件比对。 |
| `velo-lang-5.0.0.vsix` | 编辑器扩展。安装后设置 `velo.cliPath` 指向新版 velo.exe。 |
| `CHANGELOG_V5.md` | 新功能、兼容性说明和已知边界。 |
| `CHECKSUMS-SHA256.txt` | 覆盖四份软件包和更新日志，使用小写十六进制 SHA-256。 |

在下载目录运行以下 PowerShell 命令。仅需核对一个文件时，可单独运行 `Get-FileHash -Algorithm SHA256 文件名`。

```powershell
$ErrorActionPreference = 'Stop'
$lines = @(Get-Content -LiteralPath ./CHECKSUMS-SHA256.txt)
if ($lines.Count -ne 5) { throw 'Expected five checksums' }
foreach ($line in $lines) {
    if ($line -cnotmatch '^([0-9a-f]{64})  ([A-Za-z0-9][A-Za-z0-9._-]+)$') { throw 'Invalid checksum entry' }
    $expected, $file = $Matches[1], $Matches[2]
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw "Mismatch $file" }
    Write-Host "OK $file"
}
```

安装器及 Studio 主程序没有 Authenticode 签名。Windows 可能显示未知发布者提示。Studio 依赖 WebView2，缺少运行时时安装程序需要联网获取组件。文件校验不能代替发布者身份验证。

## 发版复验

1. 检查 Git 暂存区。安装官网锁定依赖后运行 `node website/scripts/check-public.mjs --index`，直接读取即将提交的 Git 对象，检查本机目录、常见密钥文件和凭据格式。自动检查无法识别所有敏感信息，仍需人工审阅变更。
2. 按 [Studio 构建说明](../apps/velo-studio/README.md)与[扩展打包脚本](../scripts/package-vsix.ps1)生成独立产物，再运行 `./scripts/release-v5.ps1`。它检查配套工具版本、许可和载荷，随后从独立目录运行检查、JIT 与 AOT，生成 `dist/release-v5.0.0/`。
3. 用本版 CLI 按[复现指南](../benchmarks/v4_arena/LTS.md)运行六组基准。查看[逐次计时](../benchmarks/v5_results.json)和[实测报告](../benchmarks/V5_ARENA_REPORT.md)。每组四个实现使用相同输入，逐次检查输出，预热 3 次、计时 10 次。
4. 按[官网构建说明](../website/README.md)导出游戏并构建站点，执行 `./scripts/check-release-v5.ps1 -NetlifyZip`。它核对六份文件、站点链接及版本，检查构建目录和 ZIP、VSIX 内的本机路径，逐项比对站点压缩包。仅将站点压缩包部署到 Netlify。
5. 从核对过的提交创建带注释的 `v5.0.0` 标签，推送分支及标签，将发行目录中的六份文件附在同一 GitHub Release。先在本地预览实际下载并核对六份 SHA-256，再部署、复测正式域名。复验期间需保持网络畅通。

## 验收范围

- [工作区和文档](VERIFICATION_V5_LTS.md)覆盖 1,513 项工作区测试、81 段文档与标准库程序。[五条执行路径](QA_BUGFIX_REPORT_V5.md)使用 160 个标准程序。公开版构建对开发机路径做映射，安装包、工具链和游戏运行库的摘要以本次 Release 为准。
- 首页验收包括 [六个标准库实例](https://velo-lang.netlify.app/#library)、[性能图表](https://velo-lang.netlify.app/#benchmarks)、四份软件下载和两个校验附件。测试视口为 1440×900 和 390×844。检查横向溢出、HTTP 错误与控制台异常。
- 逐章检查[入门教程](https://velo-lang.netlify.app/learn/)和[游戏专刊](https://velo-lang.netlify.app/gamedev/)。在 [API 站点](https://velo-lang.netlify.app/docs/)搜索 `std.img.Image.split_grid` 并核对[定义位置](https://velo-lang.netlify.app/docs/module-std.img.html#method-Image.split_grid)。
- 在[游戏展厅](https://velo-lang.netlify.app/play/#defender)切换语言、进入第一关、建塔、出兵。测试覆盖桌面 WebGPU、模拟触摸 WebGL2、音量控制后的 Web Audio 输出、源码与桌面包下载。物理扬声器和真实手机需另行测试。

## 常用命令

| 任务 | 命令 |
| --- | --- |
| 查询版本 | `velo --version` |
| 检查、运行 | `velo check main.vl`、`velo run main.vl` |
| 编译本机程序 | `velo build main.vl -o main.exe` |
| 游戏热重载 | `velo run --hot-reload` |
| 桌面与网页导出 | `velo bundle --preset desktop`、`velo bundle --preset itch-web` |
| 文档实跑 | `./tools/verify_all_docs.ps1` |
| 生成 API | `velo doc stdlib -o website/public/docs` |
| 汇总发行包 | `./scripts/release-v5.ps1` |
| 官网构建 | `npm.cmd --prefix website run build` |
| 复验布局与游戏 | `npm.cmd --prefix website run test:release`、`npm.cmd --prefix website run test:defender` |
| 校验并封装站点 | `./scripts/check-release-v5.ps1 -NetlifyZip` |
