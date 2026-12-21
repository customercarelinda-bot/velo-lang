# Velo v3.0 安装、升级与编辑器配置

第一次安装，先选[发行包](#选择发行包)，再按 [Windows](#windows) 或 [Linux 和 macOS](#linux-和-macos) 的步骤安装。已有旧版，先做[升级与备份](#升级与备份)。如果只需要恢复旧版，直接看[回滚到旧版](#回滚到旧版)。

| 目标 | 最少需要什么 | 如何确认 |
| --- | --- | --- |
| 运行一个 `.vl` 文件 | 发行目录和终端 | [输入 `17 25` 得到 `42`](#第一个单文件) |
| 编译原生程序或按 F5 调试 | 同版运行时、Rust 和本机链接环境 | [新终端直接执行 `velo build hello.vl -O3`](#rust-与原生编译) |
| 在编辑器里编写与调试 | [VS Code 扩展](#vs-code-扩展与运行按钮)或[其他编辑器配置](#按编辑器安装) | [验证补全、跳转和断点](#安装后验收) |
| 处理旧路径、图标或输入问题 | [文件关联与图标](#文件关联与图标) · [按症状排查](#按症状排查) | 终端和编辑器使用同一套工具 |

## 选择发行包

| 包 | 归档名 | 解压目录里的 VS Code 扩展 |
| --- | --- | --- |
| Windows x64 自举发行包，本次安装使用此包 | `velo-v3.0.zip` | `velo-lang-v3.vsix` |
| 按宿主平台构建的常规包 | `velo-3.0.0-<平台三元组>.zip` 或 `.tar.gz` | `velo-vscode.vsix` |

两类包都要保留整个版本目录。`velo` 是日常编译器，`velo-lsp` 提供语言服务，`velo-dap` 提供调试，`stdlib/` 存放标准库源码，`velo_rt.lib` 或 `libvelo_rt.a` 用于原生链接。Windows 可执行文件带 `.exe` 后缀。**只把包含这些程序的目录加入 PATH**。自举包另附 `stage2/velo_self.exe` 与 `compiler/velo_self/`，用于复现自举，支持的语言范围较小。

- **拿到归档**时，从可信来源取得同批次的校验文件，例如 `velo-v3.0.zip.sha256`，和 ZIP 放在同一目录。已解压并验证过的版本可直接[配置 PATH](#永久配置用户-path)。
- **只有源码**时，常规包从仓库根目录执行 `pwsh -File scripts/release.ps1`。需要 PowerShell 7.3+、Rust 1.86+、本机链接器和系统库。构建扩展还需 Node.js 22.13+ 与 npm，已有 VSIX 可传 `-VsixPath`。Windows 自举包的生成步骤见源码仓库的 `docs/V3_RELEASE_NOTES.md`。只编译四个宿主组件可用 `cargo build --release --locked -p velo-cli -p velo-lsp -p velo-dap -p velo-rt`，输出在 `target/release/`。
- 本次 Windows x64 自举包的宿主工具动态使用 UCRT 和 VCRUNTIME140。`scripts/release.ps1` 构建的常规 Windows 包使用静态 CRT。Windows 上不要把两个包解压到同一目录。

## 升级与备份

### 记录当前版本

以下路径里的 `$HOME` 代表当前用户的主目录。换电脑时先查实际位置和版本，目录名可能沿用更早的版本号。

| 本次实测 | 升级前 | 升级后 |
| --- | --- | --- |
| 安装目录 | `$HOME\Programs\velo-0.1.0-x86_64-pc-windows-msvc` | `$HOME\Programs\velo-v3.0` |
| `velo --version` | `velo 0.1.0` | `velo 3.0.0` |
| `velo-lang.velo-language` | `2.0.0` | `3.0.0` |
| 工具 | CLI、LSP、静态库、标准库 | 同步升级以上各项，新增 DAP 和独立自举编译器 |

在 PowerShell 中核对实际命中的程序。旧包可能没有 `velo-dap`。不用 VS Code 时跳过 `code` 命令，备份自己编辑器的用户设置、工作区配置和插件。

```powershell
Get-Command velo, velo-lsp, velo-dap, rustc -All -ErrorAction SilentlyContinue |
    Select-Object Name, Source
velo --version
code --list-extensions --show-versions | Select-String '^velo-lang\.velo-language@'
[Environment]::GetEnvironmentVariable('Path', 'User') -split ';' |
    Where-Object { $_ -match 'velo|cargo' }
```

### 复制旧版

**本次升级前的备份**位于 `$HOME\Programs\Velo\backups\before-v3-20261217-114539`。要回到旧版，可直接按[回滚步骤](#回滚到旧版)操作。

| 备份中的内容 | 用途 |
| --- | --- |
| `velo-0.1.0-x86_64-pc-windows-msvc` | 完整旧工具链，目录内有旧扩展安装包 `velo-vscode.vsix` |
| `user-path.txt` | 查找升级前的用户 PATH 条目 |
| `settings.json`、`settings-before-replace.json` | 本次保存的两份 VS Code 用户设置，已核对内容相同 |
| `velo-lang.velo-language-2.0.0`、`extensions.json` | 核对旧扩展文件和版本，用 VSIX 重新安装 |

**下次升级前**，保存工作并退出编辑器及调试会话。以下脚本以本次升级前的目录为例，适用于 Windows 独立安装和 VS Code 默认配置。若要备份现在的 v3.0，把首行目录改为 `Programs\velo-v3.0`，第二行的备份前缀可改为 `before-upgrade-`。先确认 `$old` 是 Velo 专用目录。便携版、自定义扩展目录或命名配置文件需另存对应设置和 VSIX。此脚本只保存一份 `settings.json`。

```powershell
$old = Join-Path $HOME 'Programs\velo-0.1.0-x86_64-pc-windows-msvc'
$backup = Join-Path "$HOME\Programs\Velo\backups" ("before-v3-" + (Get-Date -Format yyyyMMdd-HHmmss))
& {
    $ErrorActionPreference = 'Stop'
    foreach ($item in 'velo.exe','velo-lsp.exe','velo_rt.lib','stdlib') {
        if (!(Test-Path -LiteralPath (Join-Path $old $item))) { throw "Check old installation $old" }
    }
    if (Test-Path -LiteralPath $backup) { throw "Backup exists $backup" }
    New-Item -ItemType Directory -Path $backup -Force | Out-Null
    [IO.File]::WriteAllText("$backup\user-path.txt", [Environment]::GetEnvironmentVariable('Path','User'))
    Copy-Item -LiteralPath $old -Destination $backup -Recurse -Force
    $ext = Join-Path $HOME '.vscode\extensions'
    foreach ($file in "$env:APPDATA\Code\User\settings.json","$ext\extensions.json") {
        if (Test-Path -LiteralPath $file) { Copy-Item -LiteralPath $file -Destination $backup }
    }
    if (Test-Path -LiteralPath $ext) {
        Get-ChildItem -LiteralPath $ext -Directory -Filter 'velo-lang.velo-language-*' |
            ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $backup -Recurse -Force }
    }
    $copy = Join-Path $backup (Split-Path -Leaf $old)
    foreach ($file in Get-ChildItem -LiteralPath $old -File -Recurse -Force) {
        $relative = $file.FullName.Substring($old.Length + 1)
        $dest = Join-Path $copy $relative
        if ((Get-FileHash -LiteralPath $file.FullName).Hash -ne (Get-FileHash -LiteralPath $dest).Hash) {
            throw "Backup differs $relative"
        }
    }
    Write-Output "Verified $backup"
}
```

看到 `Verified` 后，确认备份中有与已安装扩展版本匹配的 VSIX。如果后来单独更新过扩展，请另存对应的 VSIX。备份可能包含私有设置，请妥善保管。仓库里的 `dist/previous-v3-*` 只保存上次打包的产物。

### 并排切换

1. [校验并解压](#校验并解压)到新目录。先用绝对路径检查新版，再改用户 PATH。保留原安装和备份，直到[验收](#安装后验收)完成。
2. 在用户 Path 中**原位替换**旧版目录。对照下面的[永久配置步骤](#永久配置用户-path)重开终端，检查三条命令路径。若机器级 Path 仍命中旧版，先排查系统配置，或在编辑器中指定绝对路径。
3. 重新安装[新版 VSIX](#vs-code-扩展与运行按钮)。同步检查编译器、LSP、格式化器、DAP、基准目录及 `launch.json`。其他编辑器也要更新其任务、LSP 和调试配置。
4. 检查旧的环境覆盖。`RUSTC` 指定编译器，`VELO_RT_LIB` 指定静态库，两者都优先于默认查找。`VELO_HOME`、`VELO_SYSROOT` 影响跨目标运行时查找。仅在确认过期后调整相应用户变量。若 `velo target list` 显示旧的已安装目标，先备份对应 sysroot，再按 `velo target add --help` 选择匹配的运行时。

```powershell
foreach ($key in 'RUSTC','VELO_RT_LIB','VELO_HOME','VELO_SYSROOT') {
    foreach ($scope in 'Process','User','Machine') {
        $value = [Environment]::GetEnvironmentVariable($key, $scope)
        if ($value) { "$scope $key=$value" }
    }
}
```

## 回滚到旧版

以下以本次 Windows 备份为例。回滚前先记录当前设置并退出编辑器。只想临时对照旧 CLI 时，直接用旧版绝对路径运行，不必改 PATH。

### 第一步，恢复并校验旧目录

本次升级保留了原目录。若原目录已移走，下面的命令会从备份复制到空位置。若同名目录已损坏，先保留它并选择其他空位置恢复，不要混合两个版本。

```powershell
$backup = Join-Path $HOME 'Programs\Velo\backups\before-v3-20261217-114539'
$folder = 'velo-0.1.0-x86_64-pc-windows-msvc'
$old = Join-Path "$HOME\Programs" $folder
$saved = Join-Path $backup $folder
& {
    $ErrorActionPreference = 'Stop'
    if (!(Test-Path -LiteralPath $old)) {
        Copy-Item -LiteralPath $saved -Destination $old -Recurse -Force
    }
    foreach ($file in Get-ChildItem -LiteralPath $saved -Recurse -File -Force) {
        $rel = $file.FullName.Substring($saved.Length + 1)
        if ($rel -like 'target\*') { continue }
        $restored = Join-Path $old $rel
        if ((Get-FileHash -LiteralPath $file.FullName).Hash -ne (Get-FileHash -LiteralPath $restored).Hash) {
            throw "Check restored file $rel"
        }
    }
    & "$old\velo.exe" --version
    if ($LASTEXITCODE) { throw 'Old compiler failed' }
}
```

### 第二步，切回 PATH

在用户 Path 中把 `velo-v3.0` 那一项改回 `$old` 的实际完整路径。参照 `user-path.txt` 只恢复 Velo 条目，保留后来新增的 Rust 和其他工具路径。若升级时改过环境覆盖或 sysroot，一并撤销相应改动。

### 第三步，还原扩展与设置

在上面的 PowerShell 会话用旧 VSIX 安装。若提示已安装更新版本，先在扩展面板卸载 Velo，再从旧 VSIX 安装。按需关闭该扩展的自动更新。

```powershell
code --install-extension "$saved\velo-vscode.vsix" --force
code --list-extensions --show-versions | Select-String '^velo-lang\.velo-language@'
```

对照备份的 `settings.json`，逐项恢复 `velo.cliPath`、`velo.serverPath`、`velo.formatterPath` 和 `velo.benchmarkRoot`。本次旧版没有 DAP，移除新增的 `velo.debugAdapterPath` 和仅供 v3 使用的调试配置。保留其他设置，**不要整份覆盖**当前的 `settings.json`、`extensions.json` 或 Path。其他编辑器同样只还原 Velo 相关设置。

### 第四步，验证回滚

完全重开终端和编辑器。用 `Get-Command velo,velo-lsp -All` 核对旧目录，确认 CLI 为 `0.1.0`、扩展为 `2.0.0`，运行[第一个单文件](#第一个单文件)并检查补全。旧版不提供 v3 的 F5 调试功能。要再次切换到 v3，保留现有新目录，从[并排切换](#并排切换)的第二步继续。

## Windows

### 校验并解压

在 PowerShell 整段执行。若仓库位于桌面 `velo-lang`，ZIP 应在 `桌面\velo-lang\dist`，直接在桌面运行相对路径命令会找不到文件。下载到别处时改第一行，例如 `$source = Join-Path $HOME 'Downloads'`。常规包还要把 `$name` 换成实际归档名去掉 `.zip` 后的部分。

```powershell
$source = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'velo-lang\dist'
$name = 'velo-v3.0'
$veloHome = Join-Path "$HOME\Programs" $name
& {
    $ErrorActionPreference = 'Stop'
    $zip = Join-Path $source "$name.zip"
    foreach ($file in @($zip, "$zip.sha256")) {
        if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing file $file" }
    }
    $expected = (([IO.File]::ReadAllText("$zip.sha256")).Trim() -split '\s+')[0]
    if ($expected -notmatch '^[0-9a-f]{64}$' -or
        (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) {
        throw 'SHA-256 mismatch'
    }
    if (Test-Path -LiteralPath $veloHome) { throw "Already exists $veloHome" }
    Expand-Archive -LiteralPath $zip -DestinationPath "$HOME\Programs"
    foreach ($line in Get-Content -LiteralPath "$veloHome\MANIFEST.sha256" -Encoding UTF8) {
        if ($line -notmatch '^([a-fA-F0-9]{64})  (.+)$') { throw 'Invalid manifest' }
        $expectedFile = $Matches[1]
        $path = Join-Path $veloHome $Matches[2]
        if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $expectedFile) {
            throw "File mismatch $path"
        }
    }
    & "$veloHome\velo.exe" --version
    if ($LASTEXITCODE) { throw 'Cannot start Velo' }
    Write-Output $veloHome
}
```

应显示 `velo 3.0.0` 和安装目录。任何一步报错都先停下排查，不要继续切换 PATH。遇到 `Already exists` 时，先用 `& "$veloHome\velo.exe" --version` 检查。要验证同名新包，可解压到另一个空的父目录，校验后再切换。

### 永久配置用户 PATH

1. 开始菜单搜索“编辑账户的环境变量”。在**用户变量**中选择 **Path → 编辑**。首次安装点“新建”，升级则选中原来的 Velo 项点“编辑”。
2. 粘贴上一步打印的目录，例如 `C:\Users\你的用户名\Programs\velo-v3.0`。不要填 ZIP、`velo.exe`、`stdlib` 或 `stage2`。使用 rustup 时也保留用户的 `.cargo\bin` 目录。
3. 保存后完全退出终端、IDE 和它们的后台窗口，再从开始菜单打开新的 PowerShell。

```powershell
Get-Command velo, velo-lsp, velo-dap -All | Select-Object Name, Source
velo --version
```

三条命令应首先命中同一个 v3.0 目录。`$env:Path = "$veloHome;$env:Path"` 仅供当前 PowerShell 临时试用。不要把整条 `$env:Path` 写回用户 Path，它还包含系统级路径。旧终端中重复打开标签页也可能继承旧环境。

## Linux 和 macOS

在归档所在目录执行。以下使用 Linux x64 GNU 包。先改成实际归档名，去掉 `.tar.gz` 后缀。Apple Silicon、Intel Mac 的目标分别为 `aarch64-apple-darwin`、`x86_64-apple-darwin`。Linux arm64 GNU 对应 `aarch64-unknown-linux-gnu`，musl 系统请选择匹配的 musl 包。

```sh
name=velo-3.0.0-x86_64-unknown-linux-gnu
(
    set -e
    if [ "$(uname -s)" = Darwin ]; then
        shasum -a 256 -c "$name.tar.gz.sha256"
    else
        sha256sum -c "$name.tar.gz.sha256"
    fi
    mkdir -p "$HOME/.local/opt"
    test ! -e "$HOME/.local/opt/$name" || { echo "Already installed: $name"; exit 1; }
    tar -xzf "$name.tar.gz" -C "$HOME/.local/opt"
    "$HOME/.local/opt/$name/velo" --version
)
```

确认成功后，按实际目录名把下面一行写入所用 Shell 的启动文件，例如 Bash 的 `~/.bashrc` 或 Zsh 的 `~/.zshrc`。重新打开终端，用 `command -v velo`、`command -v velo-lsp` 及 `command -v velo-dap` 检查路径。桌面启动的编辑器如果没有继承这些设置，可在编辑器中填写程序绝对路径。

```sh
export PATH="$HOME/.local/opt/velo-3.0.0-x86_64-unknown-linux-gnu:$PATH"
```

升级前记录 `command -v velo` 和扩展版本，备份当前 Shell 启动文件、编辑器设置和旧 VSIX。保留旧安装，解压到新的版本目录，只切换 PATH 和编辑器中的 Velo 路径。回滚时把这些路径改回旧目录并安装旧 VSIX，再开新终端检查。没有配置自定义 sysroot 时，无需设置 `VELO_HOME`。

## 第一个单文件

在可写目录新建 `hello.vl`，保存为 UTF-8。每级缩进使用四个空格。在 Windows 资源管理器中打开“显示文件扩展名”，确认文件名没有附加 `.txt`。

```velo
from std.io import FastScanner, write

fn main():
    let input = FastScanner.stdin()
    write("请输入两个整数 > ")
    let a = input.next_int()
    let b = input.next_int()
    print(a + b)
```

在文件所在目录执行以下命令。检查成功时通常没有输出。运行后输入 `17 25` 并按回车，应看到 `42`。

```sh
velo check hello.vl
velo run hello.vl
```

在其他目录运行时传入带引号的完整路径。终端中的相对数据路径以当前工作目录为准。也可在新版发行目录或源码根目录运行 `velo run examples/interactive.vl`，该[交互示例](../examples/interactive.vl)会输出完整算式 `17 + 25 = 42`。

## Rust 与原生编译

`velo check`、`velo run`、`velo test` 和 `velo repl` 可以直接使用发行包。本机原生 `velo build` 和源码调试还会调用 `rustc` 和系统链接器。

1. 按 [Rust 官方安装指南](https://rust-lang.org/tools/install/) 使用 rustup 安装稳定工具链。Windows x64 选择 MSVC 目标，按 [MSVC 前置条件](https://rust-lang.github.io/rustup/installation/windows-msvc.html) 配齐 `link.exe` 和 Windows SDK。其他平台需本机链接器及系统开发库。
2. 重新打开终端，执行 `rustup show active-toolchain`、`rustc -vV` 和 `cargo --version`。检查 `host` 与发行包目标一致。Windows 可用 `Get-Command rustc, cargo -All` 确认路径，默认用户安装的命令位于 `$HOME\.cargo\bin`。
3. 让系统通过 PATH 找到 Rust。仓库的 `.tools` 只用于本地开发。若先前手动指定过 `RUSTC`，先检查它是否仍指向旧目录。确认已无需该覆盖后，可从用户环境变量中移除旧的 `RUSTC` 并重开终端。`Remove-Item Env:RUSTC -ErrorAction SilentlyContinue` 只清除当前会话的值。不要把仓库临时工具链的路径写入永久设置。

| 操作 | 单文件，在源码所在目录 | 项目，在含 `velo.toml` 的目录 |
| --- | --- | --- |
| 运行 | `velo run hello.vl` | `velo run` |
| 构建 | `velo build hello.vl -O3` | `velo build -O3` |
| Windows 执行 | `.\hello.exe` | `.\target\hello.exe` |
| Linux 或 macOS 执行 | `./hello` | `./target/hello` |

项目示例假设包名为 `hello`。在另一个可写目录执行 `velo new hello`，再执行 `cd hello` 即可创建。生成的可执行程序可以独立运行。更多选项见[命令行指南](CLI.md)。

## 安装后验收

用**全新终端**从仓库外验证。下例使用 Windows 自举包。常规包请更换 `$install`，Linux 和 macOS 使用相同的 `velo` 参数和实际路径。第二次构建不修改源码，查看 `--timings` 中 `codegen_unit` 的命中情况。

```powershell
$install = Join-Path $HOME 'Programs\velo-v3.0'
$work = Join-Path $env:TEMP ("Velo 验收 " + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
Copy-Item -LiteralPath "$install\examples\release.vl" -Destination $work
Push-Location -LiteralPath $work
try {
    velo --version
    velo check release.vl
    velo run release.vl -- --name Ada
    velo test release.vl
    velo build release.vl -O3 --timings -o demo.exe
    velo build release.vl -O3 --timings -o demo.exe
    .\demo.exe --name Ada
} finally {
    Pop-Location
}
```

- `check` 应成功，`test` 应有一项通过。JIT 和独立程序都应输出 `Hello, Ada! gcd = 42`。要验证交互输入，运行[第一个单文件](#第一个单文件)。
- 在编辑器中打开[语言服务示例](../examples/editor.vl)，从 `pair.divisor()` 跳到方法定义，再从 `gcd` 跳到**新版目录**下的 `stdlib/math.vl`。临时插入错误类型、撤销并执行格式化，可同时验证诊断和格式化器。
- 在[调试示例](../examples/stage23/debug.vl)第 19 行设置条件断点 `i == 1 and values.len() == 3`，启动调试，预期 `total` 为 `33`。详见[调试与剖析](DEBUGGING.md)。
- 如需验证 Wasm，在可写目录把下方程序保存为 `web.vl`，执行 `velo build web.vl --target wasm32-wasi --emit-web-glue -o demo.wasm`。应生成 `demo.wasm`、`demo.html` 和 `demo.js`。更多操作见[命令行指南](CLI.md)。

```velo
fn main():
    print(42)
```

## 通用编辑器设置

按编辑器提供的功能选择下面的步骤。**能保存纯文本就能写 Velo**。运行程序和编辑时的语言提示由不同的进程负责，可分别配置和验证。

### 保存与运行

| 编辑器支持的功能 | 推荐做法 |
| --- | --- |
| 只有文本编辑 | 保存为 `.vl`，在系统终端运行 `velo run hello.vl` |
| 有集成终端 | 在源码目录打开终端，运行同一条命令，键盘输入会传给程序 |
| 有任务、外部工具或快捷键 | 新建“运行当前 Velo 文件”任务，按下表填写，再绑定按钮或快捷键 |
| 有 LSP 客户端或相应插件 | 在运行任务之外配置 `velo-lsp`，得到诊断、补全、悬停、跳转和格式化 |
| 有 DAP 客户端或相应插件 | 将与新版编译器配套的 `velo-dap` 设为 stdio 适配器，按[调试指南](DEBUGGING.md)配置断点与单步 |

| 运行任务的字段 | 填写内容 |
| --- | --- |
| 程序 | `velo`，或者 `velo.exe` / `velo` 的绝对路径 |
| 参数列表 | 第一个参数填 `run`，第二个选编辑器的“当前文件绝对路径”变量 |
| 工作目录 | 选择“当前文件所在目录”变量，方便使用相对路径 |
| 运行前 | 保存当前文档。首次保存时选择 `.vl`，取消保存就中止运行 |
| 运行窗口 | 选择集成终端或外部终端，允许标准输入并在结束后保留输出 |

各编辑器的变量名不同，请用其变量选择器。若有参数列表，把路径作为单个参数传入。若只有一行 Shell 命令，用该编辑器的路径转义规则。用含中文、空格和 `&` 的文件名测试一次。仅能显示日志的输出面板无法输入数字。

### 补全与格式化

1. 为 `*.vl` 和 `*.vlh` 注册语言标识 `velo`，设置 UTF-8、四空格缩进和行注释符 `#`。仅源文件使用运行任务。头文件补全、声明与实现跳转、行内提示见[编辑器指南](EDITORS.md#头文件与行内提示)。
2. 用内置或第三方 LSP 客户端启动 `velo-lsp`，参数列表留空，通信方式选 **stdio**。客户端负责启动与关闭进程，无需手动开端口。没有自定义 LSP 入口时，先查找该编辑器的语言适配插件。
3. 以最近的 `velo.toml` 或 `.git` 定位项目。找不到根标记时启用单文件模式，或将当前文件的父目录作为根目录。使用 Git 依赖的项目先在项目目录执行 `velo pkg`。
4. 优先使用 LSP 的文档格式化。如果编辑器只有外部格式化器，可将缓冲区经标准输入送入 `velo fmt --stdin`，仅在退出码为 0 时用标准输出替换原文。
5. 支持 DAP 时，用独立的 `velo-dap` 进程和 stdio，参数留空。启动请求选 `launch`，`program` 填当前源文件的绝对路径，`cwd` 填所在目录。具体字段见[调试指南](DEBUGGING.md)。

远程开发时，把 Velo 装在实际运行终端命令和语言服务器的环境中。分别在普通终端和编辑器终端检查程序路径，尤其要留意本机、WSL、容器和 SSH 主机之间的差异。

## 按编辑器安装

[VS Code](#vs-code-扩展与运行按钮) · [Neovim](#neovim) · [Helix](#helix) · [Zed](#zed) · [JetBrains 和 Sublime Text](#jetbrainssublime-text-和其他编辑器) · [通用配置](#通用编辑器设置)

已安装编辑器时直接看“接入 Velo”一栏。Windows 示例中的 `winget` 命令只需选用一条。其他系统可从对应官方安装页选择适合本机的方式。

| 编辑器 | 安装编辑器 | 接入 Velo 与验证 |
| --- | --- | --- |
| [VS Code](https://code.visualstudio.com/docs/setup/windows) | 下载并运行 User Installer，安装后重开终端 | 安装[下文的 VSIX](#vs-code-扩展与运行按钮)，打开 `.vl` 后右下角应显示 **Velo** |
| [Neovim](https://neovim.io/doc/install/) | `winget install Neovim.Neovim` | 将 [Lua 配置](#neovim) 合并到 `init.lua`。0.11+ 使用内置 LSP，旧版示例使用 nvim-lspconfig。用 `:set filetype?` 检查文件类型 |
| [Helix](https://docs.helix-editor.com/package-managers.html) | `winget install Helix.Helix` | 将 [Helix 配置](#helix) 合并到用户的 `languages.toml`。执行 `hx --health velo`，确认能发现服务器 |
| [Zed](https://zed.dev/docs/installation) | `winget install -e --id ZedIndustries.Zed` | 准备 rustup 和 **Velo 源码仓库**，按 [Zed 开发扩展说明](https://zed.dev/docs/extensions/developing-extensions) 执行 `zed: install dev extension`，选 `editors/zed`，再合并 [Zed 设置](#zed)，打开文件试用格式化 |

其他编辑器可按[通用设置](#通用编辑器设置)接入。VSIX 只适用于兼容该扩展格式及 API 的编辑器。LSP 提供语义分析，语法高亮和文件图标还需编辑器支持对应的语法与主题。

### VS Code 扩展与运行按钮

使用 VS Code 1.85 或更新版本。自举包在 PowerShell 执行下列命令。常规包请改用对应目录的 `velo-vscode.vsix`。升级不需要先卸载旧扩展。

```powershell
$install = Join-Path $HOME 'Programs\velo-v3.0'
code --install-extension "$install\velo-lang-v3.vsix" --force
code --list-extensions --show-versions | Select-String '^velo-lang\.velo-language@'
```

预期为 `velo-lang.velo-language@3.0.0`。若找不到 `code`，打开扩展视图，选择 **… → Install from VSIX…**，选取同一文件。使用命名配置文件时，在两条 [VS Code 命令](https://code.visualstudio.com/docs/configure/command-line)末尾都指定同一个 `--profile "配置文件名"`，列举命令的参数要放在管道前。兼容 VSIX 的其他编辑器请在各自的扩展视图安装，并检查其版本和 API 兼容性。

**设置工具路径。** 只有一套安装且 PATH 正确时可以使用默认值。保留多个版本时，可清除旧的路径覆盖，只把 `velo.cliPath` 指向新版绝对路径，扩展会查找同目录的 LSP 和 DAP。也可以像本次升级一样，在 **Preferences: Open User Settings (JSON)** 中合并下面的设置。替换用户名，保留其他键，避免重复定义。JSON 路径使用正斜杠或双反斜杠。

```json
{
  "velo.cliPath": "C:/Users/你的用户名/Programs/velo-v3.0/velo.exe",
  "velo.serverPath": "C:/Users/你的用户名/Programs/velo-v3.0/velo-lsp.exe",
  "velo.debugAdapterPath": "C:/Users/你的用户名/Programs/velo-v3.0/velo-dap.exe",
  "velo.formatterPath": "C:/Users/你的用户名/Programs/velo-v3.0/velo.exe",
  "[velo]": {
    "editor.defaultFormatter": "velo-lang.velo-language",
    "editor.formatOnSave": true
  }
}
```

`velo.formatterPath` 指向 CLI。`velo.debugAdapterPath` 如显式填写，必须是绝对路径。还要核对工作区 `.vscode/settings.json`、远程设置和 `.vscode/launch.json` 中可能写死的 `veloPath`。改完执行 **Developer: Reload Window**，仅需重启 LSP 时可执行 **Velo: Restart Language Server**。改过系统 PATH 时完全退出并重启 VS Code。

**新建、运行和调试。**

1. 在可信窗口按 `Ctrl+Shift+P` 搜索 **New Velo File (.vl)**，用 `Ctrl+S` 保存为 `hello.vl`。也能用 `Ctrl+O` 打开已有文件，无需先打开文件夹。右下角应显示 **Velo**。
2. 点击右上角 **▶ Run Velo File**。扩展会保存文件，在源文件目录启动集成终端。输入数字并回车，`Ctrl+C` 可中断。`.vlh` 用作头文件，从调用它的 `.vl` 入口运行。
3. 在行号旁设置断点，按 **F5** 或点右上角“调试当前文件”。已有启动配置时 F5 可能沿用当前选项。单文件不需要 `launch.json`，自举包附带 `editors/vscode/templates/launch.json`，已有项目只需合并配置项。按 F10 单步、F11 步入、Shift+F11 步出。调试时预置输入用 `stdinFile`，逐行输入请用 ▶。本机调试需要[原生链接环境](#rust-与原生编译)，不需要另装 GDB。
4. 在命令面板搜索 **Velo: 剖析性能并打开火焰图**、**Velo: 生成并预览 API 文档** 或 **Velo: 编译为 WebAssembly**。受限模式下可用语法高亮、片段与图标，只有信任源码后再启用语言服务、运行和调试。

**可选的性能对比。** 两类归档默认都不含 `benchmarks/suite/`。本次安装另外从仓库复制了该目录。可直接将 `velo.benchmarkRoot` 设为源码仓库的 `benchmarks` 绝对路径，或将 `suite` 完整复制到安装目录下的 `benchmarks`，再指向新位置。检查该路径下存在 `suite/outputs.md5`。只有主动运行跨语言对比才需要对应参考程序的工具，日常编译不依赖它们。内置火焰图不需要基准套件。

### Neovim

在 `:echo stdpath('config')` 指向的目录编辑 `init.lua`。Neovim 0.11+ 可直接使用以下配置，0.10 使用[兼容的 nvim-lspconfig 配置](EDITORS.md#neovim-与-nvim-lspconfig)。同一个服务器只注册一次。

```lua
vim.filetype.add({ extension = { vl = "velo", vlh = "velo" } })
vim.lsp.config("velo_lsp", {
  cmd = { "velo-lsp" },
  filetypes = { "velo" },
  root_markers = { "velo.toml", ".git" },
})
vim.lsp.enable("velo_lsp")
```

重新打开 `.vl`，`:set filetype?` 应显示 `velo`，`:checkhealth vim.lsp` 检查客户端。需要交互输入时在源码目录用 `:terminal velo run hello.vl`。若终端能找到服务器而 Neovim 找不到，把 `cmd` 中的程序名换成完整路径。

### Helix

在用户配置目录的 `languages.toml` 或项目的 `.helix/languages.toml` 合并以下两段。已有同名项时编辑原项。

```toml
[language-server.velo-lsp]
command = "velo-lsp"

[[language]]
name = "velo"
language-id = "velo"
scope = "source.velo"
file-types = ["vl", "vlh"]
roots = ["velo.toml", ".git"]
comment-tokens = "#"
indent = { tab-width = 4, unit = "    " }
language-servers = ["velo-lsp"]
```

执行 `hx --health velo`，打开文件后用 `gd` 跳转、`Space k` 悬停、`:format` 格式化。详见[Helix 设置](EDITORS.md#helix)。

### Zed

需要 rustup 和源码仓库的 `editors/zed/`，该目录未附在 Windows ZIP 中。在命令面板执行 **zed: install dev extension**，选择 `editors/zed`，等扩展编译完成。将下面的片段合并到 Zed 用户 `settings.json`。如果 Zed 已能通过 PATH 找到 `velo-lsp`，可省略 `lsp` 项。

```json
{
  "languages": {
    "Velo": { "language_servers": ["velo-lsp"], "formatter": "language_server", "tab_size": 4 }
  },
  "lsp": {
    "velo-lsp": { "binary": { "path": "C:/Users/你的用户名/Programs/velo-v3.0/velo-lsp.exe" } }
  }
}
```

打开 `.vl` 后确认语言为 **Velo**，执行 **editor: format**。适配器构建和初始化选项见[Zed 设置](EDITORS.md#zed)。Zed 和 Helix 即使 LSP 已连接，也可能因缺少 Tree-sitter 语法而没有高亮。

### JetBrains、Sublime Text 和其他编辑器

- **IntelliJ IDEA 等带 External Tools 的 IDE**。在 [Settings → Tools → External Tools](https://www.jetbrains.com/help/idea/configuring-third-party-tools.html) 添加工具。Program 填 `velo` 的绝对路径，Arguments 填 `run "$FilePath$"`，Working directory 填 `$FileDir$`。保存当前文件后从 Tools 菜单调用，可在 Keymap 绑定快捷键。
- **Sublime Text**。选择 [Tools → Build System → New Build System](https://www.sublimetext.com/docs/build_systems.html)，保存为 `Velo.sublime-build`。选中该构建系统后对已保存的 `.vl` 执行 Build。以下配置把整个文件路径作为一个参数传递。

```json
{
  "cmd": ["velo", "run", "$file"],
  "working_dir": "$file_path"
}
```

这两种配置只负责运行。若输出面板不能输入，改用终端执行 `velo run hello.vl`。其他编辑器可按[通用设置](#通用编辑器设置)配置任务、LSP 和 DAP。只有纯文本功能的编辑器也可以保存 UTF-8 源码，在外部终端运行。

## 文件关联与图标

**双击打开、Windows 桌面图标、编辑器内图标**分别设置。安装扩展后，桌面仍可能显示编辑器的图标。

- **设置双击打开方式**时，在 Windows 中右键 `.vl` → **打开方式 → 选择其他应用**，选自己使用的编辑器并设为默认。可以随时换成其他编辑器。
- **设置桌面图标**时，将[多尺寸 ICO](../assets/icons/velo-file-icon.ico) 放在固定位置，例如 `%USERPROFILE%\Programs\Velo\icons\velo-file-icon.ico`。若 `.vl` 使用独立的文件类型 `Velo.Source`，可为它单独指定图标，保留原来的编辑器启动命令。
- **设置编辑器内图标**时，可在 VS Code 中执行 `Preferences: File Icon Theme`，选择 **Velo File Icons**。主题会影响整个工作台。其他编辑器可在其文件图标主题中单独映射 `.vl`。Velo 主题用带 **H** 角标的图标区分 `.vlh`。

**可选的 Windows 独立文件关联**。只在 `.vl` 尚未关联应用、希望同时自定义图标和打开程序时使用。以下操作仅涉及当前用户。若已选过默认应用，请通过系统的“打开方式”管理它。

1. 在注册表编辑器的 `HKEY_CURRENT_USER\Software\Classes` 下新建 `Velo.Source`，将其默认值设为 `Velo Source File`。在同级新建 `.vl`，默认值设为 `Velo.Source`。如遇已存在的键，先检查其用途，避免覆盖。
2. 在 `Velo.Source` 下新建 `shell\open\command`，默认字符串填写 `"C:\完整路径\编辑器.exe" "%1"`，按实际程序替换第一对引号中的路径。第二对引号让包含空格的文件名作为单个参数传入。
3. 在 `Velo.Source` 下新建 `DefaultIcon`，按 [Windows 文件类型图标说明](https://learn.microsoft.com/en-us/windows/win32/shell/how-to-assign-a-custom-icon-to-a-file-type) 设置默认字符串，例如 `"C:\Users\你的用户名\Programs\Velo\icons\velo-file-icon.ico",0`。使用实际完整路径，刷新桌面或重新登录后复查。

在 PowerShell 中复查上述独立关联，三行应分别显示文件类型、图标路径和打开命令。

```powershell
(Get-Item -LiteralPath 'Registry::HKEY_CLASSES_ROOT\.vl').GetValue('')
(Get-Item -LiteralPath 'HKCU:\Software\Classes\Velo.Source\DefaultIcon').GetValue('')
(Get-Item -LiteralPath 'HKCU:\Software\Classes\Velo.Source\shell\open\command').GetValue('')
```

如果 `.vl` 使用编辑器共享的文件类型，请保留原设置。修改共享类型的图标会影响其他文件。

## 按症状排查

| 现象 | 先检查什么 | 处理方法 |
| --- | --- | --- |
| 找不到 ZIP、`.sha256`，接着出现对 Null 调用方法 | 用 `Get-Location` 和 `Get-ChildItem -LiteralPath $source` 核对实际位置 | 桌面和 `桌面\velo-lang\dist` 是不同目录。修正 `$source`，从校验开始重跑 |
| SHA-256 不一致 | 核对文件名、架构、来源与打包批次 | 停止解压，重新取得匹配的归档和可信校验文件 |
| 找不到 `velo`，或版本不对 | Windows 用 `Get-Command velo -All`，其他系统用 `command -v velo` | 把旧目录原位替换为新版，排查系统 PATH、别名和 Shell 启动脚本，完全重开终端与编辑器 |
| `run` 成功但 `build` 找不到 `rustc` 或链接器 | 执行 `rustc -vV`，检查用户 PATH、旧 `RUSTC` 和 SDK | 按[原生编译步骤](#rust-与原生编译)修复工具链，确认目标匹配 |
| 找不到 `velo_rt.lib` 或 `libvelo_rt.a` | 检查静态库与 `velo` 是否同目录，是否遗留 `VELO_RT_LIB` | 恢复完整版本目录。自定义位置时将 `VELO_RT_LIB` 指向同版本同目标的静态库文件 |
| 在任意目录执行 `velo build -O3` 提示找不到项目 | 检查所在目录或上级是否有 `velo.toml` | 单文件使用 `velo build "文件完整路径.vl" -O3` |
| 只有纯文本、没有补全 | 检查真实后缀、语言模式、LSP 客户端状态及日志 | 绑定 `*.vl` 和 `*.vlh`，检查 `velo-lsp` 路径。直接启动它时没有欢迎文字很正常，它在等待协议消息 |
| VS Code 缺少 ▶ 或按钮变灰 | 检查当前配置中扩展是否已启用、版本、文件类型和工作区信任 | 确认扩展为 3.0.0，打开本地 `.vl`，执行 `Developer: Reload Window`，再搜索 `Run Velo File` |
| 单文件任务报 `workspaceFolder` 无法解析 | 未打开文件夹，任务使用了项目变量 | 用当前文件变量和支持单文件的运行器。VS Code 可直接用扩展的 ▶ |
| 程序不能输入或看起来卡住 | 焦点是否在交互终端，输入是否已经回车 | 用[交互示例](../examples/interactive.vl)测试。切换到终端，输入两个整数后按回车 |
| 相对路径读不到文件 | 核对程序启动时的工作目录 | 把任务工作目录设为源码所在目录，或在终端先进入该目录 |
| 终端是 3.0，VS Code 还调用旧版 | 用户、工作区、远程和配置文件中的 `velo.*Path` | CLI 使用默认值时，扩展会优先从显式配置的 LSP 同目录寻找它。同步改掉旧 `velo.serverPath`，再重启编辑器 |
| 找不到 VSIX 或装了扩展却没有命令 | 核对[包名](#选择发行包)、启用状态、当前配置文件和工作区信任 | 自举包选 `velo-lang-v3.vsix`，常规包选 `velo-vscode.vsix`。扩展还需要独立安装的本机工具 |
| F5 找不到适配器或调试了其他文件 | `Get-Command velo-dap -All`、`velo.debugAdapterPath`、`launch.json` 中的 `veloPath` 和 `program` | 使用同版本工具，显式路径填绝对路径。调试当前文件可用右上角按钮 |
| 补全正常但格式化失败 | `velo.formatterPath`、默认格式化器和 Velo 输出通道 | 路径应指向同版 `velo.exe`，在终端试 `velo fmt --check hello.vl` |
| 性能基准找不到文件 | `velo.benchmarkRoot` 下是否有 `suite/outputs.md5` | 指向含 `suite/` 的 `benchmarks`，不要指到 `suite/` 内。无需安装基准套件也能生成火焰图 |
| Windows 提示缺少 VCRUNTIME140 或 UCRT | 检查发行包类型和系统运行库 | 补齐系统运行库，或使用静态 CRT 的常规宿主包 |
| 双击显示 VS Code 图标，或 `.vlh` 没有 H | 检查系统默认应用和编辑器图标主题 | 分别设置[Windows 文件关联与编辑器图标](#文件关联与图标)，升级编辑器扩展不会自动替换桌面图标 |
