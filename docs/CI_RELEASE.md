# Velo 5 持续集成与标签发布

## 提交和合并

每次推送分支和创建或更新拉取请求都会触发 [Velo CI](../.github/workflows/ci.yml)。在 Actions 页面也可手动启动一次只读检查。两台 Windows x64 运行器并行工作。

- 第一台先运行发布保护测试，构建运行库，再执行 `cargo test --workspace --locked --no-fail-fast`。日志必须包含 [五后端测试](../tests/stability/consistency.rs) 的成功记录，不能出现编译警告或忽略的测试。固定种子 43 生成 160 个程序，分别核对 JIT、AOT -O0、AOT --fast、Wasm、velo_self 的输出和退出码。
- 第二台运行 [三阶段自举](../scripts/bootstrap.ps1)，比较 Stage 2 与 Stage 3 可执行文件的 SHA-256，执行手册、标准库示例并运行十万帧 CPU 资源浸泡测试。发布前如需核验物理 GPU 和窗口行为，在带显示器的 Windows 机器上另外运行 `./scripts/soak-game.ps1 -Mode desktop`。

## 首次配置

GitHub 自动提供本仓库的短期令牌。只有创建发行版的作业有 `contents: write` 权限。部署需在 [Actions secrets](https://github.com/customercarelinda-bot/velo-lang/settings/secrets/actions/new) 中将可部署目标站点的 [Netlify 令牌](https://app.netlify.com/user/applications#personal-access-tokens) 保存为 `NETLIFY_AUTH_TOKEN`。建议使用只管理该站点的账户并设置有效期。勿将令牌写入仓库、工作流参数或日志。限制有权推送版本标签和修改工作流的账户。

## 发布

先将代码和变更说明合入 `main`。从确认无误的提交推送一个全新标签。下面以候选版为例，先把示例编号改成尚未使用的版本。

```powershell
git switch main
git pull --ff-only
git status --short
$tag = 'v5.0.1-rc.2'
git tag -a $tag -m "Velo $tag"
git push origin "refs/tags/$tag"
```

[发布工作流](../.github/workflows/release.yml) 只处理本仓库新建的 Velo 5 标签，要求提交已在远端 main 历史中，版本高于当前稳定版，且不存在同名发行版。`v5.0.0`、强制更新和删除标签均不发布。仓库中已有的版本清单保持原样，运行器在临时检出目录中同步 Rust、Studio、VSIX、网站及锁文件的版本。

| 标签 | GitHub Releases | Netlify |
| --- | --- | --- |
| `v5.x.y-rc.N` | 公开预发布，保留 Latest | 只创建独立预览，核对原生产部署 ID |
| `v5.x.y` | 新的稳定版和 Latest | 先验收预览，确认文件摘要、生产部署和 GitHub Latest 后发布同一批文件，再验收正式网站 |

标签会重跑 CI，并在独立的 Windows 运行器构建 Studio 安装包、绿色版、命令行工具 ZIP、VSIX、更新日志和 SHA-256 清单。核对安装包内容和独立 CLI 后，打包游戏，实测六组性能数据，生成官网并执行浏览器测试。C++ 和 Python 仅用于性能对照。构建依赖的 wasm-bindgen CLI 版本和归档摘要需要与 Cargo.lock 同步更新。

只有 CI 和构建均通过才创建 GitHub Release。工作流通过匿名 HTTPS 对六个文件逐字节回读，再用 [Netlify 文件摘要 API](https://docs.netlify.com/api-and-cli-guides/api-guides/get-started-with-api/#file-digest-method) 部署至 `velo-lang.netlify.app`。预览链接在运行摘要中。网页验收包括桌面与手机布局、API 搜索、性能数据和文件下载。

## 恢复失败任务

- 在 [发布记录](https://github.com/customercarelinda-bot/velo-lang/actions/workflows/release.yml) 打开失败作业，查看第一个错误。临时网络问题或部署授权问题修复后选择 **Re-run failed jobs**。构建归档默认保留 14 天。
- 如果 GitHub 发布成功而下载或部署失败，只重跑失败作业。全量重跑会被同名发行版检查拦截。生产网站有独立修改时先核对当前部署再处理。
- 如果旧标签中的部署脚本需要修复，合入修复后可在 [Retry Netlify RC preview](https://github.com/customercarelinda-bot/velo-lang/actions/workflows/preview.yml) 选择从 `main` 运行。填写原发布记录 URL 末尾的运行编号，以及构建日志中 `Verified … site files` 后打印的 Netlify ZIP 的 SHA-256。请勿填写整个 Actions 归档的摘要。此入口只接受已完成公开下载核对的候选版，复用原有归档，只创建预览和执行浏览器验收，不会更新正式站、标签或 GitHub Release。
- 如果上传中断，先检查 GitHub 是否已创建草稿或公开版本。需要改动源码时，提交修复并使用下一个新标签。不要移动标签或替换已发布文件。
- 本地用 `node --test scripts/ci/release.test.mjs` 检查标签、清单和模拟部署行为。模拟测试不会访问 Netlify。
