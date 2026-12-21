# Run from a source checkout. Both compiler arguments point to release directories
# with their own matching velo_rt.lib. C++ is only used by this comparison.
param(
    [string]$Before = 'target/stage28/baseline/target/release',
    [string]$After = 'target/release',
    [string]$Cxx = $env:VELO_BENCH_CXX,
    [switch]$Smoke,
    [switch]$Audit,
    [switch]$RunOnly
)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '../../..')
$pathBefore = $env:PATH
$rtBefore = $env:VELO_RT_LIB
try {
    if (!$Cxx) {
        $Cxx = if (Get-Command g++.exe -ErrorAction SilentlyContinue) {
            (Get-Command g++.exe).Source
        } else { 'C:\Program Files (x86)\Dev-Cpp\MinGW64\bin\g++.exe' }
    }
    $env:PATH = "$(Split-Path -Parent (Resolve-Path -LiteralPath $Cxx));$env:PATH"
    $dir = (New-Item -ItemType Directory -Path target/stage28 -Force).FullName
    if (!$RunOnly) {
        rustc --edition 2024 -O "$PSScriptRoot/run.rs" -o "$dir/runner.exe"
        if ($LASTEXITCODE) { throw 'Runner build failed' }
        & $Cxx --version
        foreach ($mode in 'O2','O3','native') {
            [string[]]$flags = if ($mode -eq 'native') { '-O3','-march=native' } else { "-$mode" }
            & $Cxx -std=c++17 @flags -ffp-contract=off "$PSScriptRoot/compare.cpp" -o "$dir/$mode.exe"
            if ($LASTEXITCODE) { throw "C++ build failed ($mode)" }
        }
        foreach ($mode in 'before','after','fast') {
            $tools = if ($mode -eq 'before') { $Before } else { $After }
            $compiler = (Resolve-Path -LiteralPath "$tools/velo.exe").Path
            $env:VELO_RT_LIB = (Resolve-Path -LiteralPath "$tools/velo_rt.lib").Path
            [string[]]$flags = if ($mode -eq 'fast') { '--fast' } else { '-O3','--lto','-C','target-cpu=native' }
            $output = (New-Item -ItemType Directory -Path "$dir/$mode" -Force).FullName
            foreach ($file in Get-ChildItem -LiteralPath $PSScriptRoot -Filter '*.vl') {
                & $compiler build $file.FullName @flags --emit-ir --emit-clif --emit-asm -o "$output/$($file.BaseName).exe"
                if ($LASTEXITCODE) { throw "Velo build failed ($mode $file)" }
            }
        }
    }
    if ($Audit) {
        rustc --edition 2024 -O "$PSScriptRoot/audit.rs" -o "$dir/audit.exe"
        if ($LASTEXITCODE) { throw 'Assembly auditor build failed' }
        $auditRows = & "$dir/audit.exe" $dir
        if ($LASTEXITCODE) { throw 'Assembly regression detected' }
        [System.IO.File]::WriteAllLines("$dir/audit.tsv", [string[]]$auditRows)
    }
    $argsForRunner = @($dir)
    if ($Smoke) { $argsForRunner += '--smoke' }
    & "$dir/runner.exe" @argsForRunner
    if ($LASTEXITCODE) { throw 'Benchmark output verification failed' }
} finally {
    $env:PATH = $pathBefore
    $env:VELO_RT_LIB = $rtBefore
    Pop-Location
}
