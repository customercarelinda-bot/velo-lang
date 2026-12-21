#requires -Version 7.3
[CmdletBinding()]
param([ValidateRange(1,31)][int]$Runs = 3)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$suffix = if ($IsWindows) { '.exe' } else { '' }
$dir = Join-Path $root 'target/simd'
$cli = Join-Path $root "target/release/velo$suffix"
$variants = @('scalar', 'auto', 'explicit')
$expected = @{ dot = 23750000; matrix = -88328936 }
function Format-Sample([double]$value) { $value.ToString('F3', [Globalization.CultureInfo]::InvariantCulture) }
function Get-Median([long[]]$samples) {
    $xs = @($samples | Sort-Object)
    $mid = $xs.Count -shr 1
    if ($xs.Count % 2) { return $xs[$mid] }
    return ($xs[$mid-1] + $xs[$mid]) / 2
}
Push-Location $root
try {
    cargo build --locked --release -p velo-cli -p velo-rt
    if ($LASTEXITCODE) { throw 'Release build failed' }
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $samples = @{}
    $rows = @()
    foreach ($name in 'dot', 'matrix') {
        foreach ($mode in $variants) {
            $id = "$name-$mode"
            $samples[$id] = @()
            $flags = @('-O3', '-C', 'target-cpu=native')
            if ($mode -eq 'scalar') { $flags += @('-C', 'no-vectorize') }
            if ($mode -eq 'explicit') { $flags += @('-D', 'explicit') }
            & $cli build "$PSScriptRoot/$name.vl" @flags --emit-asm -o "$dir/$id$suffix"
            if ($LASTEXITCODE) { throw "Build failed $id" }
            $asm = Get-Content -Raw -Encoding utf8 -LiteralPath "$dir/$id.s"
            $platform = ($asm -split '\r?\n')[0]
            $inner = [regex]::Match($asm, '(?ms)^# Velo function inner\r?\n.*?(?=^# Velo function |\z)').Value
            if (!$inner) { throw "Missing inner function $id" }
            if ($platform -match 'x86_64') {
                $packed = $inner -match '\b(v?mulpd|vfmadd\d*pd)\b'
                if ($packed -ne ($mode -ne 'scalar')) { throw "Unexpected vector instructions $id" }
                if ($mode -eq 'explicit' -and $platform -match '\bfma\b' -and $inner -notmatch 'vfmadd\d*pd') {
                    throw "No hardware FMA in $id"
                }
            }
        }
        for ($r = 0; $r -lt $Runs; $r++) {
            for ($j = 0; $j -lt $variants.Length; $j++) {
                $id = "$name-" + $variants[($j + $r) % $variants.Length]
                $lines = @(& "$dir/$id$suffix")
                if ($LASTEXITCODE) { throw "Execution failed $id" }
                $out = $lines -join ' '
                if ($out -notmatch "^$($name)_ns=(\d+) checksum=(-?\d+)$" -or
                    [long]$Matches[2] -ne $expected[$name] -or [long]$Matches[1] -le 0) { throw "Invalid output from $id $out" }
                $samples[$id] += [long]$Matches[1]
                Write-Host "$id  $out"
            }
        }
        $baseline = Get-Median $samples["$name-scalar"]
        foreach ($mode in $variants) {
            $xs = $samples["$name-$mode"]
            $median = Get-Median $xs
            $times = ($xs | ForEach-Object { Format-Sample ($_ / 1e6) }) -join ' / '
            $rows += "| $name | $mode | $times | $(Format-Sample ($median / 1e6)) | $(Format-Sample ($baseline / $median))× | $($expected[$name]) |"
        }
    }
    $cpu = if ($IsWindows) {
        (Get-ItemPropertyValue -Path 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0' -Name ProcessorNameString).Trim()
    } else { [Runtime.InteropServices.RuntimeInformation]::OSDescription }
    $text = @(
        '# 阶段 15 原生 SIMD 对照实测', '',
        "本机为 $cpu。实测完成于 $(Get-Date -Format o)。",
        '', ('    ' + $platform), '',
        "在仓库根目录用 PowerShell 7.3+ 运行 ./benchmarks/simd/run.ps1 -Runs $Runs 可复现。每个版本独立编译，轮换执行顺序，每次启动新进程。时间单位为毫秒，按 $Runs 轮中位数计算加速比。",
        '', '| 工作负载 | 版本 | 各轮耗时 | 中位数 | 相对标量 | 校验值 |',
        '| --- | --- | ---: | ---: | ---: | ---: |'
    ) + $rows + @(
        '',
        '所有版本使用 `-O3 -C target-cpu=native`，保留边界检查。scalar 额外使用 `-C no-vectorize` 关闭自动向量化。auto 使用相同源码并自动向量化。explicit 用 `-D explicit` 选择显式 f64x4 乘加和水平求和。汇编保存在 target/simd 目录。',
        '',
        '- [点积](dot.vl) 处理 10,000,000 对双精度数，计时只含内核。输入以四个不同位置为周期，每组内积为 9.5。',
        '- [矩阵乘法](matrix.vl) 计算 500 × 500 双精度矩阵。计时包括右矩阵转置、乘法和结果写入，排除输入生成、两次独立投影验证、校验和及打印。',
        '- 输入可用二进制精确表示，三种实现须得到相同校验值。自动点积保留累加顺序。显式版本分通道执行单次舍入的乘加，对普通浮点输入可能产生不同的末位。',
        '- 对照反映完整编译路径的差异，包括连续内存访问、循环外检查和 ARC 消除。结果不能单独归因于 SIMD 指令宽度，也不能外推到其他机器。'
    )
    $text | Set-Content -Encoding utf8 -LiteralPath (Join-Path $PSScriptRoot 'REPORT.md')
} finally {
    Pop-Location
}
