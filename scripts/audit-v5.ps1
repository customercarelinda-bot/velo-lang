#requires -Version 7.3
# Release check for dependency *use*, alongside an inventory of every Cargo.lock.
# Run cargo fetch --locked first to populate non-host platform sources.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'audit-pe.ps1')

$denied = '^(?:.*(?:openssl|sqlite|boringssl|libressl|python|pybind11|pyo3|native[-_]tls).*|cxx(?:[-_].*)?|cpp(?:[-_].*)?|autocxx.*|link-cplusplus|cxxbridge.*|clang(?:[-_].*)?|llvm(?:[-_].*)?|inkwell|gcc|cmake|bindgen|libstdcxx.*|aws-lc-.*|boring(?:-sys)?|pyembed|pypy.*)$'
$foreignLibrary = '^(?:lib)?(?:python|pypy|clang|llvm|stdc\+\+|c\+\+|msvcp\d|vcomp\d|concrt\d|crypto|ssl|openssl|sqlite|e_sqlite|winsqlite|ssleay|libeay)'
$RequireStaticCrt = $false

function Get-VeloLockFiles([string]$Directory) {
    foreach ($item in Get-ChildItem -Force -LiteralPath $Directory) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
        if (!$item.PSIsContainer) {
            if ($item.Name -ceq 'Cargo.lock') { $item.FullName }
        } elseif ($item.Name -notin '.git','.tools','node_modules','dist','out' -and
                 !($item.Name -eq 'target' -and $item.Parent.Name -ne 'src')) {
            Get-VeloLockFiles $item.FullName
        }
    }
}

function Test-VeloLockInventory {
    $total = 0
    $locks = @(Get-VeloLockFiles $root)
    if (!$locks.Count) { throw 'No lockfiles found' }
    foreach ($path in $locks) {
        $relative = [IO.Path]::GetRelativePath($root,$path).Replace('\','/')
        $text = [IO.File]::ReadAllText($path)
        $names = [regex]::Matches($text,'(?m)^\[\[package\]\]\s+name = "([^"]+)"\s+version = "([^"]+)"')
        if (!$names.Count -or $names.Count -ne [regex]::Matches($text,'(?m)^\[\[package\]\]').Count) {
            throw "Incomplete package inventory in $relative"
        }
        $review = foreach ($match in $names) {
            $package = $match.Groups[1].Value
            if ($package -match $denied -or $package -eq 'vswhom-sys') { throw "$relative contains $package" }
            if ($package -in 'cc','ring') { $package + '@' + $match.Groups[2].Value }
        }
        Write-Output "$relative  packages=$($names.Count)  review=[$($review -join ', ')]"
        $total += $names.Count
    }
    Write-Output "$($locks.Count) lockfiles, $total package entries (including repeated versions)"
}

function Test-VeloGraph([string]$Platform,[string[]]$Selection) {
    $tree = @(cargo tree --offline --locked @Selection --target $Platform --edges normal,build --prefix none --format '{p} {f}')
    if ($LASTEXITCODE -or !$tree.Count) { throw "Unable to resolve $Platform" }
    $names = foreach ($line in $tree) {
        if ([string]::IsNullOrWhiteSpace($line)) { continue }
        if ($line -notmatch '^(\S+) v(\S+)') { throw "Unknown Cargo output $line" }
        $pkg = $Matches[1]
        $id = "$pkg@$($Matches[2])"
        if ($pkg -match $denied -or $pkg -eq 'ring') { throw "Unexpected active $id for $Platform" }
        if ($pkg -eq 'cc' -and $Platform -ne 'all') { throw "Native build helper $id for $Platform" }
        if ($pkg -eq 'android-activity' -and $line.Contains('game-activity')) {
            throw "C++ Android glue enabled for $Platform"
        }
        if ($pkg -eq 'objc-sys' -and $line.Contains('unstable-exception')) {
            throw "Objective-C exception helper enabled for $Platform"
        }
        $id
    }
    $names = @($names | Sort-Object -Unique)
    if ($Platform -ne 'wasm32-unknown-unknown' -and !($names -match '^rustls-rustcrypto@')) {
        throw "Expected RustCrypto TLS provider missing for $Platform"
    }
    $names | Set-Content -LiteralPath "$root/target/audit-v5/$Platform.txt" -Encoding utf8NoBOM
    Write-Output "$Platform  unique packages=$($names.Count)  cc=$(@($names -match '^cc@').Count)  ring=0"
}

function Test-VeloBuildScripts {
    # Read the actual custom-build entry points, even for renamed build.rs files.
    # The two reviewed scripts below require features rejected in Test-VeloGraph.
    $reviewed = @{
        'android-activity@0.6.1' = '23364598E9F37F4C5B35ABCA0C5738BFF5AEFE7CA31E4FF780022E81BC1FA30C'
        'objc-sys@0.3.5' = '734D4EF9DE0DBFA947788B2A9BB36CE8B8AA1C49FE7774BCDCE0FC7135D0943E'
    }
    $metadata = cargo metadata --format-version 1 --offline --locked | ConvertFrom-Json -AsHashtable
    if ($LASTEXITCODE -or !$metadata.packages) { throw 'Failed to locate Cargo build scripts' }
    $active = @{}
    foreach ($id in Get-Content -LiteralPath 'target/audit-v5/all.txt') { $active[$id] = $true }
    $count = 0
    foreach ($pkg in $metadata.packages) {
        $id = $pkg.name + '@' + $pkg.version
        if (!$active.ContainsKey($id)) { continue }
        $active[$id] = $false
        foreach ($target in $pkg.targets) {
            if ($target.kind -notcontains 'custom-build') { continue }
            $count++
            $path = $target.src_path
            $text = [IO.File]::ReadAllText($path)
            if ($reviewed.ContainsKey($id)) {
                if ($reviewed[$id] -ne (Get-FileHash -LiteralPath $path).Hash) {
                    throw "Review changed $id build script $path"
                }
                Write-Output "$id  native branch disabled, reviewed build script digest verified"
            } elseif ($text -match '(?i)\.(?:cpp|cxx|cc)\b|cc::Build|rustc-link-lib=.*(?:sqlite|openssl|ssl|python|stdc\+\+|c\+\+)|Command::new\s*\(\s*"(?:py|python|clang|gcc|g\+\+|cl\.exe|llvm|cmake)') {
                throw "Review $id build script $path for $($Matches[0])"
            }
        }
    }
    foreach ($id in $active.Keys) {
        if ($active[$id]) { throw "Missing Cargo metadata for $id" }
    }
    Write-Output "Workspace build script entry points checked=$count"
}

function Test-VeloSources {
    $foreign = '(?i)cc::Build\b|cxx::bridge\b|\.cpp\(\s*true|#\s*\[link\s*\(\s*name\s*=\s*"(?:lib)?(?:python|stdc\+\+|c\+\+|llvm|crypto|ssl|sqlite)|Command::new\s*\(\s*"(?:py|python|clang|gcc|g\+\+|cl\.exe|llvm|cmake)|cargo:{1,2}rustc-link-lib=.*(?:sqlite|openssl|python|stdc\+\+|c\+\+)'
    $count = 0
    foreach ($source in Get-ChildItem crates,compiler,stdlib,apps/velo-studio/src-tauri/build-support -File -Recurse) {
        if ($source.FullName -match '[/\\]target[/\\]' -and $source.FullName -notmatch '[/\\]src[/\\]target[/\\]') { continue }
        if ($source.Extension -match '^\.(c|cpp|cxx|cc|c\+\+|hpp|hxx|py|pyw|pyc|pyd)$') {
            throw "Foreign source $source"
        }
        if ($source.Extension -in '.rs','.vl','.vlh','.toml') {
            $count++
            if ([IO.File]::ReadAllText($source.FullName) -match $foreign) { throw "Review $source for $($Matches[0])" }
        }
    }
    Write-Output "Core and SDK discovery source files checked=$count"
}

$oldHome, $oldRustup, $oldPath = $env:CARGO_HOME, $env:RUSTUP_HOME, $env:PATH
Push-Location $root
try {
    if (Test-Path -LiteralPath '.tools/cargo/bin/cargo.exe') {
        $env:CARGO_HOME = Join-Path $PWD '.tools/cargo'
        $env:RUSTUP_HOME = Join-Path $PWD '.tools/rustup'
        $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
    }
    $null = New-Item -ItemType Directory -Path 'target/audit-v5' -Force
    Test-VeloLockInventory
    Test-VeloSources
    foreach ($platform in 'x86_64-pc-windows-msvc','x86_64-unknown-linux-gnu','aarch64-apple-darwin','all') {
        Test-VeloGraph $platform @('--workspace')
    }
    Test-VeloGraph 'wasm32-unknown-unknown' @('-p','velo-game')
    Test-VeloBuildScripts
    $cc = @(cargo tree --offline --locked --workspace --target all --edges normal,build --invert cc --depth 2 --prefix depth)
    if ($LASTEXITCODE -or !($cc -match '^1android-activity ') -or !($cc -match '^2winit ') -or
        ($cc -match '^1(?!android-activity )')) { throw "Review all-target cc graph $cc" }
    $cc
    $studio = @(cargo tree --offline --locked --manifest-path apps/velo-studio/src-tauri/Cargo.toml --target x86_64-pc-windows-msvc --invert cc --prefix depth)
    if ($LASTEXITCODE -or !($studio -match '^1embed-resource ') -or ($studio -match '^1(?!embed-resource )')) {
        throw "Review Studio cc graph $studio"
    }
    $studio
    if ($IsWindows) {
        foreach ($name in 'velo','velo-lsp','velo-dap') { Test-PeImports "$root/target/release/$name.exe" }
        foreach ($n in 1..3) { Test-PeImports "$root/dist/stage$n/velo_self.exe" }
    }
    Write-Output 'PASS Velo v5 dependency checks'
} finally {
    $env:CARGO_HOME, $env:RUSTUP_HOME, $env:PATH = $oldHome, $oldRustup, $oldPath
    Pop-Location
}
