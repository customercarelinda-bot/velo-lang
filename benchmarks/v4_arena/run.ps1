# One command, run from any directory. The compiler build has no C++ or Python dependency.
[CmdletBinding()]
param(
    [string]$Cxx = $env:VELO_BENCH_CXX,
    [string]$Python = $env:VELO_BENCH_PYTHON,
    [string]$Baseline,
    [string]$Tools,
    [switch]$Lts
)
$ErrorActionPreference = 'Stop'
$win = $env:OS -eq 'Windows_NT'
$old = @{}
foreach ($name in 'PATH','CARGO_HOME','RUSTUP_HOME','CARGO_TARGET_DIR','VELO_RT_LIB',
                  'ARENA_DIR','ARENA_METADATA','ARENA_CXX','ARENA_PYTHON','ARENA_BASELINE','ARENA_VELO') {
    $old[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}

function Find-ArenaTool([string[]]$Candidates, [string]$Pattern) {
    foreach ($candidate in $Candidates) {
        if (!$candidate) { continue }
        $exe = Get-Command -CommandType Application -Name $candidate -ErrorAction SilentlyContinue |
            Select-Object -First 1
        if (!$exe -or $exe.Source -match '\\WindowsApps\\python') { continue }
        try {
            $version = @(& $exe.Source --version 2>&1)[0]
            if ($LASTEXITCODE -eq 0 -and $version -match $Pattern) {
                Write-Host "$version ($($exe.Source))"
                return $exe.Source
            }
        } catch { continue }
    }
    return $null
}

if ($Baseline) { $Baseline = (Resolve-Path -LiteralPath $Baseline).Path }
if ($Tools) { $Tools = (Resolve-Path -LiteralPath $Tools).Path }
Push-Location (Join-Path $PSScriptRoot '../..')
try {
    $sep = [IO.Path]::PathSeparator
    $suffix = if ($win) { '.exe' } else { '' }
    if (Test-Path -LiteralPath ".tools/cargo/bin/cargo$suffix") {
        $env:CARGO_HOME = (Resolve-Path -LiteralPath '.tools/cargo').Path
        if (Test-Path -LiteralPath '.tools/rustup') {
            $env:RUSTUP_HOME = (Resolve-Path -LiteralPath '.tools/rustup').Path
        }
        $env:PATH = "$env:CARGO_HOME/bin$sep$env:PATH"
    }
    $env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
    if (!$Tools) {
        cargo build --locked --release -p velo-cli -p velo-rt
        if ($LASTEXITCODE) { throw 'Velo release build failed' }
        $Tools = Join-Path $PWD 'target/release'
    }
    $lib = if ($win) { 'velo_rt.lib' } else { 'libvelo_rt.a' }
    $env:ARENA_VELO = (Resolve-Path -LiteralPath "$Tools/velo$suffix").Path
    $env:VELO_RT_LIB = (Resolve-Path -LiteralPath "$Tools/$lib").Path
    if ($Lts) {
        . (Join-Path $PSScriptRoot 'version.ps1')
        $release = Get-ArenaReleaseVersion
        if ((& $env:ARENA_VELO --version) -cne "velo $release" -or $LASTEXITCODE) {
            throw "The requested data set requires velo $release."
        }
    }
    $env:ARENA_BASELINE = $Baseline
    $out = if ($Lts) { 'target/bench47' } else { 'target/v4-arena' }
    $env:ARENA_DIR = "$out/$([guid]::NewGuid().ToString('N'))"
    $env:CARGO_TARGET_DIR = Join-Path $PWD "$out/runner"
    cargo build --locked --release --manifest-path "$PSScriptRoot/Cargo.toml"
    if ($LASTEXITCODE) { throw 'Rust benchmark runner build failed' }

    $cppChoices = if ($Cxx) { @($Cxx) } else {
        @('g++', 'C:\Program Files (x86)\Dev-Cpp\MinGW64\bin\g++.exe', 'C:\msys64\ucrt64\bin\g++.exe')
    }
    $pyChoices = if ($Python) { @($Python) } else { @('python3','python') }
    $env:ARENA_CXX = Find-ArenaTool $cppChoices 'g\+\+|GCC'
    $env:ARENA_PYTHON = Find-ArenaTool $pyChoices '^Python 3\.'
    if ($Lts -and $env:CI -and (!$env:ARENA_CXX -or !$env:ARENA_PYTHON)) {
        throw 'All four implementations are required in CI. Check g++ and Python 3 on PATH.'
    }
    if (!$env:ARENA_CXX) {
        if ($Cxx) { throw "Cannot use g++ at $Cxx" }
        Write-Warning 'g++ unavailable. Both C++ variants will be marked unavailable.'
    } else {
        $env:PATH = "$(Split-Path -Parent $env:ARENA_CXX)$sep$env:PATH"
    }
    if (!$env:ARENA_PYTHON) {
        if ($Python) { throw "Cannot use Python 3 at $Python" }
        Write-Warning 'Python 3 unavailable. Its results will be marked unavailable.'
    }
    if ($win) {
        $cpu = (Get-ItemProperty -LiteralPath 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0' -Name ProcessorNameString).ProcessorNameString.Trim()
    } elseif (Test-Path -LiteralPath /proc/cpuinfo) {
        $cpu = ((Get-Content /proc/cpuinfo | Select-String '^model name\s*:' | Select-Object -First 1) -split ':',2)[1].Trim()
    } else {
        $cpu = & sysctl -n machdep.cpu.brand_string
    }
    $ram = try { [System.GC]::GetGCMemoryInfo().TotalAvailableMemoryBytes } catch {
        try { [int64](Get-CimInstance -ClassName Win32_ComputerSystem).TotalPhysicalMemory } catch { 0 }
    }
    $meta = @{
        hardware = @{
            cpu = $cpu
            logical_cpus = [Environment]::ProcessorCount
            os = [Environment]::OSVersion.VersionString
            ram_bytes = $ram
        }
        generated_at = [DateTimeOffset]::Now.ToString('o')
        rustc = (rustc --version)
    }
    if ($Lts) {
        $meta.release = $release
        $meta.toolchain_sha256 = @{}
        foreach ($file in "velo$suffix",$lib,'velo-host.pe','stdlib.vlib') {
            $path = Join-Path $Tools $file
            if (Test-Path -LiteralPath $path -PathType Leaf) {
                $meta.toolchain_sha256[$file] = (Get-FileHash -LiteralPath $path).Hash.ToLowerInvariant()
            }
        }
    }
    $env:ARENA_METADATA = $meta | ConvertTo-Json -Compress
    Write-Host "Evidence: $env:ARENA_DIR"
    & "$env:CARGO_TARGET_DIR/release/velo-v4-arena$suffix"
    if ($LASTEXITCODE) { throw 'Arena failed. Previous public results are unchanged.' }
    if ($Lts) {
        Copy-Item -LiteralPath "$env:ARENA_DIR/results.json" -Destination 'benchmarks/v5_results.json'
        Copy-Item -LiteralPath "$env:ARENA_DIR/report.md" -Destination 'benchmarks/V5_ARENA_REPORT.md'
    } else {
        Copy-Item -LiteralPath "$env:ARENA_DIR/results.json" -Destination 'benchmarks/v4_results.json'
        Copy-Item -LiteralPath "$env:ARENA_DIR/report.md" -Destination 'benchmarks/V4_BENCHMARK_REPORT.md'
    }
} finally {
    foreach ($name in $old.Keys) {
        [Environment]::SetEnvironmentVariable($name, $old[$name], 'Process')
    }
    Pop-Location
}
