#requires -Version 7.3
[CmdletBinding()]
param(
    [ValidateRange(1, 100)][int]$Runs = 3,
    [string]$Compiler,
    [string]$ReportDirectory = $PSScriptRoot
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$suffix = if ($IsWindows) { '.exe' } else { '' }
$reportDir = [IO.Path]::GetFullPath($ReportDirectory)
$custom = [bool]$Compiler
if ($Compiler) { $Compiler = (Resolve-Path -LiteralPath $Compiler).Path }

function Get-CpuName {
    if ($IsWindows) {
        return (Get-ItemPropertyValue -LiteralPath 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0' -Name ProcessorNameString).Trim()
    }
    if ($IsLinux -and (Test-Path -LiteralPath /proc/cpuinfo)) {
        $line = Get-Content -LiteralPath /proc/cpuinfo | Select-String '^(model name|Hardware)\s*:' | Select-Object -First 1
        if ($line) { return ($line.Line -split ':', 2)[1].Trim() }
    }
    if ($IsMacOS) { return (sysctl -n machdep.cpu.brand_string) }
    return [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
}

function Format-Milliseconds([double]$ns) {
    return ($ns / 1000000).ToString('F3',[Globalization.CultureInfo]::InvariantCulture)
}

function Get-Median([long[]]$values) {
    $sorted = @($values | Sort-Object)
    $mid = $sorted.Count -shr 1
    if ($sorted.Count % 2) {return $sorted[$mid]}
    return ($sorted[$mid-1] + $sorted[$mid]) / 2
}

# A run is accepted only after both the program assertions and this independent
# output check pass. Compile times, whole-process and in-program times stay separate.
function Invoke-Sample([string]$path, $spec, [int]$round) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $lines = @(& $path)
    $clock.Stop()
    if ($LASTEXITCODE -ne 0) { throw "$path failed in round $round ($LASTEXITCODE)" }
    $data = [ordered]@{round=$round; wall_ns=[long]$clock.Elapsed.TotalNanoseconds}
    foreach ($line in $lines) {
        if ($line -notmatch '^([a-z_]+)=(-?\d+)$' -or $data.Contains($Matches[1])) { throw "Unexpected output from $path / $line" }
        $data[$Matches[1]] = [long]$Matches[2]
    }
    foreach ($k in $spec.check.Keys) {
        if ($data[$k] -ne $spec.check[$k]) {throw "$path invalid $k / $($data[$k])"}
    }
    foreach ($k in $spec.stages.Keys) {
        if ($data[$k] -le 0 -or $data[$k] -gt $data.wall_ns) {throw "$path invalid timing $k"}
    }
    Write-Host "  $round/$Runs  $($lines -join '  ')"
    return $data
}

$specs = [ordered]@{
    fib = @{ stages=[ordered]@{fib_ns='递归 fib(42)'}; check=@{checksum=267914296} }
    sort = @{ stages=[ordered]@{quick_ns='快速排序 · 100 万整数';merge_ns='归并排序 · 100 万整数'}; check=@{checksum=167009995200144485L} }
    matrix = @{ stages=[ordered]@{matrix_ns='稠密矩阵乘法 · 500 × 500 双精度'}; check=@{checksum=-88328936} }
    hld = @{ stages=[ordered]@{hld_build_ns='树链剖分与建树 · 10 万节点'; hld_ns='路径与子树操作 · 10 万次'}; check=@{checksum=811002414;query_sum=360492912330L;final_sum=1542813138} }
}

Push-Location $root
try {
    if (!$Compiler) {
        cargo build --release --locked -p velo-cli -p velo-lsp -p velo-rt
        if ($LASTEXITCODE) { throw 'Release build failed' }
        $meta = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
        if ($LASTEXITCODE) { throw 'Cannot find Cargo target directory' }
        $Compiler = Join-Path $meta.target_directory "release/velo$suffix"
    }
    $rust = rustc -vV
    if ($LASTEXITCODE) {throw 'rustc is required for AOT linking'}
    $triple = ($rust | Where-Object { $_.StartsWith('host: ') }).Substring(6)
    $version = & $Compiler --version
    if ($LASTEXITCODE) {throw 'Cannot execute Velo'}
    $compilerName = [IO.Path]::GetRelativePath($root,$Compiler).Replace('\','/')
    $command = "pwsh -File benchmarks/run.ps1 -Runs $Runs"
    if ($custom) {
        if ($compilerName.StartsWith('../') -or [IO.Path]::IsPathRooted($compilerName)) {
            $compilerName = [IO.Path]::GetFileName($Compiler)
        }
        $command += " -Compiler './$($compilerName.Replace("'","''"))'"
    }
    $out = Join-Path $root 'target/benchmarks'
    [void][IO.Directory]::CreateDirectory($out)
    $measurements = [ordered]@{
        started=(Get-Date -Format o); compiler=$version; executable=$compilerName; compiler_sha256=(Get-FileHash -LiteralPath $Compiler).Hash
        target=$triple; rustc=$rust[0]; os=[Runtime.InteropServices.RuntimeInformation]::OSDescription
        cpu=Get-CpuName; logical_processors=[Environment]::ProcessorCount; flags='-O3'; runs=$Runs
        programs=[ordered]@{}
    }
    foreach ($name in $specs.Keys) {
        $source = "benchmarks/$name.vl"
        $binary = Join-Path $out "$name$suffix"
        $timer = [Diagnostics.Stopwatch]::StartNew()
        & $Compiler build $source -O3 -o $binary
        $timer.Stop()
        if ($LASTEXITCODE -or !(Test-Path -LiteralPath $binary -PathType Leaf)) {throw "Build failed for $source"}
        $measurements.programs[$name]=[ordered]@{
            source=$source; source_sha256=(Get-FileHash -LiteralPath $source).Hash
            bytes=(Get-Item -LiteralPath $binary).Length; build_ns=[long]$timer.Elapsed.TotalNanoseconds
            samples=@()
        }
    }
    # Each fresh process runs exactly one full-size problem. No warm-up or discarded outliers.
    foreach ($round in 1..$Runs) {
        foreach ($name in $specs.Keys) {
            $measurement = Invoke-Sample (Join-Path $out "$name$suffix") $specs[$name] $round
            $measurements.programs[$name].samples += $measurement
        }
    }
    $measurements.finished = Get-Date -Format o
    $table = @(
        '# Velo 原生性能基准'
        ''
        "实测时间 $($measurements.started) 至 $($measurements.finished)。"
        ''
        "- 处理器为 $($measurements.cpu)，进程可见 $($measurements.logical_processors) 个逻辑处理器。"
        "- 操作系统为 $($measurements.os)，目标为 $triple。"
        "- 使用 $version、Cranelift AOT 和 $($rust[0])。每个程序用 **velo build -O3** 单独编译一次。"
        "- 编译器路径为 $compilerName。"
        "- 串行执行 $Runs 轮，每轮均启动全新进程，顺序为 fib、sort、matrix、hld。所有轮次都计入统计。"
        ''
        '## 核心计算耗时'
        ''
        '单位均为毫秒。程序使用 std.time.monotonic_ns 计时，排除输入生成、最终校验、打印和进程启动。'
        ''
        '| 工作负载 | 各轮实测值（按执行顺序） | 中位数 |'
        '| --- | --- | ---: |'
    )
    foreach ($name in $specs.Keys) {
        $spec = $specs[$name]
        $samples = $measurements.programs[$name].samples
        foreach ($key in $spec.stages.Keys) {
            $raw = @($samples | ForEach-Object { $_[$key] })
            $values = @($raw | ForEach-Object { Format-Milliseconds $_ })
            $table += "| $($spec.stages[$key]) | $($values -join ' / ') | $(Format-Milliseconds (Get-Median $raw)) |"
        }
    }
    $table += @(
        ''
        '## 编译与端到端执行'
        ''
        '编译耗时含 CLI 启动和静态链接。进程耗时含数据准备、完整计算、校验和输出，排序与树操作各自的两个阶段在同一进程内完成。'
        ''
        '| 程序 | 编译一次（ms） | 可执行文件（字节） | 进程耗时中位数（ms） |'
        '| --- | ---: | ---: | ---: |'
    )
    foreach ($name in $specs.Keys) {
        $program=$measurements.programs[$name]
        $wall = @($program.samples | ForEach-Object {$_.wall_ns})
        $link = [IO.Path]::GetRelativePath($reportDir,(Join-Path $root $program.source)).Replace('\','/')
        $table += "| [$name.vl]($link) | $(Format-Milliseconds $program.build_ns) | $($program.bytes) | $(Format-Milliseconds (Get-Median $wall)) |"
    }
    $table += @(
        ''
        '## 输入与正确性检查'
        ''
        '- 斐波那契使用朴素双递归，无缓存。fib(42) 必须为 267914296，共 866988873 次函数调用。'
        '- 两种排序使用种子 42 的 Park–Miller 序列，分别处理相同的 100 万个有符号整数。先执行双向分区快排，再执行自底向上归并。缓冲区预分配。逐项检查非降序和两份结果完全相等，按一基索引加权求和为 167009995200144485。'
        '- 矩阵输入种子为 12345 和 67890，元素是非零的奇数除以 256。计时包括转置、分配输出和 2 × 2 分块的 1.25 亿次双精度乘加。使用两个独立投影向量逐行验证 Cx = A(Bx)，元素总和乘以 65536 后为 −88328936。'
        '- 树以 20261216 为种子生成。剖分和线段树初始化单独计时。路径加、路径求和、子树加、子树求和各 25000 次。操作时间含在线滚动校验。查询哈希为 811002414，查询总和为 360492912330，最终节点权重和为 1542813138。'
        ''
        '## 复现'
        ''
        '在仓库根目录执行以下命令。需要 PowerShell 7.3 或更高版本、Rust 和本机链接器。'
        ''
        '~~~powershell'
        $command
        '~~~'
        ''
        '原始纳秒值与源码、编译器的 SHA-256 见 [results.json](results.json)。这些数值只代表本机本次测量，受处理器频率、调度和后台负载影响。'
    )
    [void][IO.Directory]::CreateDirectory($reportDir)
    $measurements | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $reportDir 'results.json') -Encoding utf8NoBOM
    $table | Set-Content -LiteralPath (Join-Path $reportDir 'REPORT.md') -Encoding utf8NoBOM
    Write-Host "Report saved to $reportDir"
} finally { Pop-Location }
