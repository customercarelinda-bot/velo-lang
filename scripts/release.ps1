#requires -Version 7.3
# Build the native host distribution. No emulator or foreign linker is required.
[CmdletBinding()]
param(
    # Supply a previously packaged VSIX to avoid using Node/npm on the build machine.
    [string]$VsixPath
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
if ($VsixPath) { $VsixPath = (Resolve-Path -LiteralPath $VsixPath).Path }

function Invoke-Checked([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "Command failed ($LASTEXITCODE) $Program $Arguments" }
}

function Test-Extension([string]$file) {
    $zip = [IO.Compression.ZipFile]::OpenRead($file)
    try {
        foreach ($entry in @('extension.vsixmanifest','extension/package.json','extension/out/extension.js',
            'extension/icons/velo-logo-master.png','extension/icons/velo-icon.svg','extension/icons/velo-header.svg',
            'extension/out/commands.js','extension/out/assembly.js',
            'extension/syntaxes/velo.tmLanguage.json','extension/themes/velo-icon-theme.json')) {
            if (!$zip.GetEntry($entry)) {throw "Missing $entry in $file"}
        }
        $reader = [IO.StreamReader]::new($zip.GetEntry('extension/package.json').Open())
        try { $package = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
        if ($package.name -ne 'velo-language' -or $package.publisher -ne 'velo-lang') {throw 'Unexpected VSIX identity'}
        foreach ($command in 'velo.previewAssembly','velo.compareBenchmarks') {
            if ($command -notin $package.contributes.menus.'editor/context'.command) {throw "Missing editor command $command"}
        }
    } finally { $zip.Dispose() }
}

function Test-Distribution([string]$dir, [string]$temp, [string]$exeSuffix) {
    foreach ($line in Get-Content -LiteralPath (Join-Path $dir 'MANIFEST.sha256')) {
        $expected, $relative = $line -split '  ',2
        if ((Get-FileHash -LiteralPath (Join-Path $dir $relative)).Hash -ne $expected) {throw "Hash mismatch $relative"}
    }
    $cli = Join-Path $dir "velo$exeSuffix"
    $example = Join-Path $dir 'examples/release.vl'
    $native = Join-Path $temp "standalone$exeSuffix"
    Test-Extension (Join-Path $dir 'velo-vscode.vsix')
    if (!(Test-Path -LiteralPath (Join-Path $dir "velo-lsp$exeSuffix") -PathType Leaf)) {throw 'Missing LSP'}
    if (!(Test-Path -LiteralPath (Join-Path $dir "velo-dap$exeSuffix") -PathType Leaf)) {throw 'Missing DAP'}
    Invoke-Checked $cli @('check',$example)
    Invoke-Checked $cli @('fmt',$example,'--check')
    Invoke-Checked $cli @('test',$example)
    $site = Join-Path $temp 'offline-docs'
    Invoke-Checked $cli @('doc', (Join-Path $dir 'stdlib'), '-o', $site)
    if (!(Test-Path -LiteralPath (Join-Path $site 'search_index.json') -PathType Leaf)) {throw 'Missing documentation search index'}
    Invoke-Checked $cli @('test','--doc',(Join-Path $dir 'examples/stage24/docs'))
    $jit = Invoke-Checked $cli @('run',$example,'--','--name','Package')
    Invoke-Checked $cli @('build',$example,'-O3','-o',$native)
    $aot = Invoke-Checked $native @('--name','Package')
    if ($jit -ne 'Hello, Package! gcd = 42' -or $aot -ne $jit) {throw "Archive validation failed / JIT $jit / AOT $aot"}
    Write-Host "Extracted JIT and AOT passed / $aot"
    $demo = Join-Path $dir 'examples/stage18'
    $jit = Invoke-Checked $cli @('run',$demo,'--no-pch')
    $preview = Join-Path $temp "preview$exeSuffix"
    Invoke-Checked $cli @('build',$demo,'--no-pch','-O3','--emit-asm','-o',$preview)
    $aot = Invoke-Checked $preview @()
    $assembly = Get-Content -LiteralPath (Join-Path $temp 'preview.s') -Raw
    if ($jit -ne '42' -or $aot -ne $jit -or $assembly -notmatch '# Velo function [^\r\n]*main') {
        throw "Editor demo failed / JIT $jit / AOT $aot"
    }
    Write-Host "Extracted editor example and assembly passed / $aot"
}

Push-Location $root
$previousRuntime = $env:VELO_RT_LIB
try {
    $rust = Invoke-Checked 'rustc' @('-vV')
    $triple = ($rust | Where-Object { $_.StartsWith('host: ') }).Substring(6)
    if ($triple -notmatch '^(x86_64|aarch64)-.+(windows-msvc|linux-gnu|linux-musl|apple-darwin)$') {
        throw "Unrecognized native release target $triple"
    }
    $meta = Invoke-Checked 'cargo' @('metadata','--locked','--no-deps','--format-version','1') | ConvertFrom-Json
    $version = ($meta.packages | Where-Object name -eq 'velo-cli').version
    $bundle = "velo-$version-$triple"
    $suffix = if ($IsWindows) { '.exe' } else { '' }
    $library = if ($IsWindows) { 'velo_rt.lib' } else { 'libvelo_rt.a' }
    $archive = if ($IsWindows) { "$bundle.zip" } else { "$bundle.tar.gz" }
    $profile = Join-Path $meta.target_directory "$triple/release"

    # Explicit --target keeps the host proc-macros separate from the Windows static CRT.
    $flags = $env:RUSTFLAGS
    $encoded = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        if ($IsWindows) {
            $env:CARGO_ENCODED_RUSTFLAGS = $null
            $env:RUSTFLAGS = '-C target-feature=+crt-static'
        }
        Invoke-Checked 'cargo' @('build','--release','--locked','--target',$triple,'-p','velo-cli','-p','velo-lsp','-p','velo-dap','-p','velo-rt')
    } finally {
        $env:RUSTFLAGS = $flags
        $env:CARGO_ENCODED_RUSTFLAGS = $encoded
    }

    if (!$VsixPath) {
        Push-Location (Join-Path $root 'editors/vscode')
        try {
            $npm = if ($IsWindows) { 'npm.cmd' } else { 'npm' }
            Invoke-Checked $npm @('install','--prefer-offline','--no-audit','--no-fund','--omit=optional','--ignore-scripts')
            Invoke-Checked $npm @('run','compile')
            Invoke-Checked $npm @('test')
            Invoke-Checked $npm @('run','package:v3')
            $VsixPath = (Resolve-Path -LiteralPath 'velo-lang-v3.vsix').Path
        } finally { Pop-Location }
    }
    Test-Extension $VsixPath
    # A fresh tree avoids including earlier binaries or editor build directories.
    $parent = [IO.Directory]::CreateDirectory((Join-Path $root 'target/release-staging')).FullName
    $work = (New-Item -ItemType Directory -Path (Join-Path $parent ([guid]::NewGuid().ToString('N')))).FullName
    try {
        $stage = [IO.Directory]::CreateDirectory((Join-Path $work $bundle)).FullName
        foreach ($name in @("velo$suffix","velo-lsp$suffix","velo-dap$suffix",$library)) {
            Copy-Item -LiteralPath (Join-Path $profile $name) -Destination $stage
        }
        Copy-Item -LiteralPath $VsixPath -Destination (Join-Path $stage 'velo-vscode.vsix')
        # Keep the standalone guide in docs/ so all relative links work offline.
        @(
            "# Velo $version"
            ''
            '[安装、编辑器接入与常见问题](docs/INSTALL.md) · [编辑器配置](docs/EDITORS.md) · [命令行指南](docs/CLI.md) · [调试与火焰图](docs/DEBUGGING.md)'
            ''
            '[包管理](docs/PACKAGES.md) · [API 文档](docs/DOCS.md) · [原生接口](docs/FFI.md)'
            ''
            '将本目录加入 PATH，在此目录执行 `velo run examples/interactive.vl`。输入 `17 25` 并回车，应看到 `17 + 25 = 42`。'
        ) | Set-Content -LiteralPath (Join-Path $stage 'README.md') -Encoding utf8NoBOM
        foreach ($folder in @('stdlib','examples','docs')) {
            [void][IO.Directory]::CreateDirectory((Join-Path $stage $folder))
        }
        Get-ChildItem -LiteralPath 'stdlib' -File | Where-Object { $_.Extension -in '.vl','.md' } |
            Copy-Item -Destination (Join-Path $stage 'stdlib')
        Copy-Item -LiteralPath 'examples/editor.vl','examples/release.vl','examples/interactive.vl' -Destination (Join-Path $stage 'examples')
        foreach ($sub in @(
            'examples/stage18','examples/stage18/src','examples/stage18/include','examples/stage23',
            'examples/stage24','examples/stage24/docs','examples/stage24/docs/src','examples/stage24/docs/include',
            'examples/stage24/packages/plus-one','examples/stage24/packages/plus-one/src',
            'examples/stage24/packages/consumer','examples/stage24/packages/consumer/src'
        )) {
            $destination = [IO.Directory]::CreateDirectory((Join-Path $stage $sub)).FullName
            Get-ChildItem -LiteralPath $sub -File | Where-Object { $_.Extension -in '.vl','.vlh','.toml' } |
                Copy-Item -Destination $destination
        }
        [void][IO.Directory]::CreateDirectory((Join-Path $stage 'assets/icons'))
        Copy-Item -LiteralPath 'assets/icons/velo-file-icon.ico' -Destination (Join-Path $stage 'assets/icons')
        Copy-Item -LiteralPath 'docs/INSTALL.md','docs/CLI.md','docs/SPEC.md','docs/EDITORS.md','docs/NATIVE.md','docs/DEBUGGING.md','docs/PACKAGES.md','docs/DOCS.md','docs/FFI.md' -Destination (Join-Path $stage 'docs')
        $manifest = foreach ($f in Get-ChildItem -LiteralPath $stage -File -Recurse | Sort-Object FullName) {
            $relative = [IO.Path]::GetRelativePath($stage,$f.FullName).Replace('\','/')
            $sha = (Get-FileHash -Algorithm SHA256 -LiteralPath $f.FullName).Hash.ToLowerInvariant()
            "$sha  $relative"
        }
        $manifest | Set-Content -LiteralPath (Join-Path $stage 'MANIFEST.sha256') -Encoding utf8NoBOM
        $path = Join-Path $work $archive
        $verify = [IO.Directory]::CreateDirectory((Join-Path $work 'verify')).FullName
        if ($IsWindows) {
            [IO.Compression.ZipFile]::CreateFromDirectory($stage,$path,[IO.Compression.CompressionLevel]::Optimal,$true)
            [IO.Compression.ZipFile]::ExtractToDirectory($path,$verify)
        } else {
            # tar retains the Unix executable mode bits.
            Invoke-Checked 'tar' @('-czf',$path,'-C',$work,$bundle)
            Invoke-Checked 'tar' @('-xzf',$path,'-C',$verify)
        }
        # Never fall back to a developer's VELO_RT_LIB override during the smoke test.
        $env:VELO_RT_LIB = $null
        Push-Location $verify
        try { Test-Distribution (Join-Path $verify $bundle) $verify $suffix } finally { Pop-Location }

        [void][IO.Directory]::CreateDirectory($dist)
        Copy-Item -LiteralPath $stage -Destination $dist -Recurse -Force
        Copy-Item -LiteralPath $path -Destination $dist -Force
        Copy-Item -LiteralPath (Join-Path $stage 'velo-vscode.vsix') -Destination $dist -Force
        Copy-Item -LiteralPath (Join-Path $stage 'velo-vscode.vsix') -Destination (Join-Path $dist 'velo-lang-v3.vsix') -Force
        $digest = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        "$digest  $archive" | Set-Content -LiteralPath (Join-Path $dist "$archive.sha256") -Encoding ascii
        Write-Host "Published $dist/$archive"
        Write-Host "SHA-256 $digest"
    } finally {
        # Delete only the per-invocation staging folder, never the user's dist directory.
        $actual = (Resolve-Path -LiteralPath $work).Path
        if ((Split-Path $actual -Parent) -eq $parent -and (Split-Path $actual -Leaf) -match '^[a-f0-9]{32}$') {
            Remove-Item -LiteralPath $actual -Recurse -Force
        }
    }
} finally {
    $env:VELO_RT_LIB = $previousRuntime
    Pop-Location
}
