#Requires -Version 7.0
# Read-only dependency and artifact checks. See docs/AUDIT.md for prerequisites and limits.
[CmdletBinding()]
param(
    [string] $BinaryDirectory,
    [string[]] $AdditionalBinary = @(),
    [switch] $RequireStaticCrt
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path $PSScriptRoot
$nativeFile = '(?i)\.(?:cpp|cxx|cc|c\+\+|hpp|hxx|py|pyw|pyc|pyd|pyo|node|dylib|dll|so|exe|a|lib|o|obj)$'
$forbiddenCrate = '^(?:cc|cxx(?:[-_].*)?|cpp(?:[-_].*)?|autocxx.*|cmake|bindgen|clang(?:[-_].*)?|llvm(?:[-_].*)?|inkwell|pyo3.*|cpython|python.*|rustpython.*|pybind11.*)$'
$forbiddenTool = '(?i)(?<![\w.-])(?:python(?:w|\d+(?:\.\d+)?)?|pypy\d*|libpython[\d.]*|cpython|pyo3|pybind11|gcc|g\+\+|clang(?:\+\+|-cl)?|c\+\+|libstdc\+\+|stdc\+\+|libc\+\+|llvm(?:-config|-sys)?|cmake|cxx|node-gyp)(?![\w-])'
$foreignApi = '(?i)(?:Py_(?:Initialize|Finalize)\b|PyRun_\w+|cc::Build\b|cxx::bridge\b|\.cpp\(\s*true|#\s*\[link\s*\(\s*name\s*=\s*"(?:python|stdc\+\+|c\+\+|llvm)|Command::new\s*\(\s*"(?:py|python|clang|gcc|g\+\+|cl\.exe|llvm))'
$foreignLibrary = '^(?:lib)?(?:python|pypy|clang|llvm|stdc\+\+|c\+\+|msvcp\d|vcomp\d|concrt\d)'
$nativeModule = '/(keytar|node-addon-api|prebuild-install|node-gyp|python.*)$'
$registry = @{}
$comparisonCompiler = '(?m)^const CPP: &str = "g\+\+";\r?$'
$comparisonLabel = '(?m)^const INTERPRETED: &str = "CPython";\r?$'
$comparisonInterpreter = '(?m)^const PY: &str = if cfg!\(windows\) \{ "python" \} else \{ "python3" \};\r?$'

function Get-AuditMetadata([string]$Manifest, [string]$Platform) {
    $options = @('metadata','--format-version','1','--manifest-path',$Manifest,'--locked','--offline')
    if ($Platform) { $options += @('--filter-platform', $Platform) }
    $json = & cargo @options
    if ($LASTEXITCODE -ne 0) { throw "Missing sources or invalid lock. Run cargo fetch --locked --manifest-path $Manifest first." }
    $json | ConvertFrom-Json -AsHashtable
}

function Test-ReviewedGpuFile($Package, [string]$Path) {
    # Exceptions apply to a single reviewed crates.io file. Changes in version,
    # location or contents require another review, including in the local cache.
    if ($Package.source -cne 'registry+https://github.com/rust-lang/crates.io-index') { return $false }
    $relative = [IO.Path]::GetRelativePath((Split-Path $Package.manifest_path), $Path).Replace('\', '/')
    $expected = switch -CaseSensitive ("$($Package.name)@$($Package.version)/$relative") {
        # Schema/version metadata only. The links key enforces a single schema.
        'wasm-bindgen-shared@0.2.130/build.rs' { '2AD2B0D08EF35C6A9013B5488BDF568630F0FC517D10B47F3851AD5C6EF10DA4' }
        # The export flag is guarded by target_arch=wasm32 and target_os=emscripten.
        'wasm-bindgen@0.2.130/build.rs' { '363B0C2CF7B1353FF702898612AB98956A87FA85E943B41377627C08A053406A' }
        # The Vulkan SDK link directive requires ash/linked, rejected below.
        'ash@0.38.0+1.3.281/build.rs' { 'B0109A1596448FB599AF8CA0EFDBAAF2DBA09BBDDED8F07F2B5BAB885F9A0D42' }
        # Rust compiler version probes and comments mention LLVM and GCC.
        'portable-atomic@1.15.0/build.rs' { '9D0B1E071715580497AADB918D4B3B124EE366BA66F15AC05A3D8045F0BC2CF0' }
        # Upstream test fixtures. This crate has no build script.
        'libloading@0.8.9/tests/nagisa32.dll' { '5C69B2BD9C8A6AD04165C221075FC9FADE1DD66CA697399ACE528A5A62328E36' }
        'libloading@0.8.9/tests/nagisa64.dll' { 'E20B95E3036F3289421ABD100760874D4F455AFD33C3B5B64FEC56B191F7D477' }
        default { return $false }
    }
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash -ceq $expected
}

function Test-LockedGraph([string]$Manifest, [string]$Platform) {
    $graph = Get-AuditMetadata $Manifest
    $target = Get-AuditMetadata $Manifest $Platform
    $lock = Join-Path (Split-Path $Manifest) 'Cargo.lock'
    # Cargo verifies lock consistency. Also check every locked name, including other platforms.
    $entries = [regex]::Matches([IO.File]::ReadAllText($lock), '(?m)^\[\[package\]\]\s+name = "([^"]+)"\s+version = "([^"]+)"')
    $locked = @{}
    foreach ($entry in $entries) {
        $name = $entry.Groups[1].Value
        if ($name -match $forbiddenCrate) { throw "Review locked dependency $name in $lock" }
        $locked["$name@$($entry.Groups[2].Value)"] = $true
    }
    if ($entries.Count -ne $graph.packages.Count) { throw "Unaccounted entries in $lock" }
    foreach ($p in $graph.packages) {
        $label = "$($p.name)@$($p.version)"
        if (!$locked.ContainsKey($label)) { throw "Unaccounted package $label" }
        if ($p.links -and $p.links -ne 'prettyplease02') {
            $scripts = @($p.targets | Where-Object { $_.kind -contains 'custom-build' })
            if ($p.name -cne 'wasm-bindgen-shared' -or $p.links -cne 'wasm_bindgen' -or
                $scripts.Count -ne 1 -or !(Test-ReviewedGpuFile $p $scripts[0].src_path)) {
                throw "Review native links for $label"
            }
        }
        if ($p.name -ceq 'ash') {
            $ash = $graph.resolve.nodes | Where-Object { $_.id -ceq $p.id }
            if ($ash.features -contains 'linked') { throw "Review static Vulkan SDK linkage in $label" }
        }
        if ($p.source -and !$registry.ContainsKey($p.id)) { $registry[$p.id] = $p }
    }
    foreach ($node in $graph.resolve.nodes) {
        foreach ($feature in $node.features) {
            if ($feature -match $forbiddenCrate) { throw "Review feature $feature in $($node.id)" }
        }
        Write-Verbose "$($node.id) $($node.features -join ', ')"
    }
    $build = @($graph.packages | Where-Object { $_.targets.kind -contains 'custom-build' })
    foreach ($package in $build) {
        $file = ($package.targets | Where-Object { $_.kind -contains 'custom-build' }).src_path
        $code = [IO.File]::ReadAllText($file)
        if ($code -match $foreignApi -or ($code -match $forbiddenTool -and
            !($package.name -ceq 'portable-atomic' -and (Test-ReviewedGpuFile $package $file)))) {
            throw "Review build script $file"
        }
        if ($code -match 'cargo::?rustc-link-(?:lib|arg)' -and $package.name -ne 'wit-bindgen-rt') {
            if ($package.name -cnotin @('ash','wasm-bindgen') -or $Platform -like '*-emscripten' -or
                !(Test-ReviewedGpuFile $package $file)) {
                throw "Review explicit native linkage in $file"
            }
        }
        Write-Verbose "Build script $file"
    }
    Write-Host "$lock  $($entries.Count) packages, $($build.Count) build scripts, $($target.packages.Count) for $Platform"
}

function Test-Registry {
    $sourceCount = 0
    $api = [regex]::new($foreignApi, [Text.RegularExpressions.RegexOptions]::Compiled)
    foreach ($p in $registry.Values) {
        $dir = Split-Path $p.manifest_path
        foreach ($path in [IO.Directory]::EnumerateFiles($dir, '*', [IO.SearchOption]::AllDirectories)) {
            if ($path.EndsWith('.rs')) {
                $sourceCount++
                if ($api.IsMatch([IO.File]::ReadAllText($path))) { throw "Review foreign API in $path" }
            }
            if ($path -notmatch $nativeFile -and $path -cnotmatch '\.[cC]$') { continue }
            $leaf = [IO.Path]::GetFileName($path)
            if ($p.name -like 'windows_*' -and $leaf -match '^(lib)?windows\.[\d.]+\.(lib|a)$') { continue }
            if ($p.name -eq 'unicode-width' -and $leaf -eq 'unicode.py' -and $p.targets.kind -notcontains 'custom-build') { continue }
            if ($p.name -ceq 'libloading' -and $p.targets.kind -notcontains 'custom-build' -and
                (Test-ReviewedGpuFile $p $path)) { continue }
            if ($p.name -eq 'wit-bindgen-rt' -and $leaf -cin @('cabi_realloc.c','cabi_realloc.o','libwit_bindgen_cabi_realloc.a')) { continue }
            if ($p.name -eq 'wit-component' -and $leaf -ceq 'libdl.so') {
                $magic = [IO.File]::ReadAllBytes($path)[0..3] -join ','
                if ($magic -eq '0,97,115,109') { continue }
            }
            throw "Unreviewed native or script input in dependency $path"
        }
    }
    Write-Host "Registry  $($registry.Count) distinct packages, $sourceCount Rust source files"
}

function Test-Repository {
    $folders = [Collections.Generic.Stack[string]]::new()
    $folders.Push($root)
    $count = 0
    $comparisons = 0
    while ($folders.Count) {
        foreach ($file in Get-ChildItem -Force -LiteralPath $folders.Pop()) {
            if ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
            if ($file.PSIsContainer) {
                # Cranelift's target descriptions and linker are Rust sources in src/target.
                if ($file.Name -eq 'target' -and $file.Parent.Name -ne 'src') { continue }
                if ($file.Name -notin @('.git','.tools','dist','node_modules','out')) { $folders.Push($file.FullName) }
                continue
            }
            # Only the twelve independent benchmark programs are outside the Rust build.
            $relative = [IO.Path]::GetRelativePath($root, $file.FullName).Replace('\', '/')
            if ($relative -cmatch '^benchmarks/suite/(hld|matrix|sort|sieve|json|ray)\.(cpp|py)$') {
                $comparisons++
                continue
            }
            if ($file.Name -match $nativeFile -or $file.Extension -eq '.c') { throw "Review native or script input $file" }
            if ($file.Extension -notmatch '^\.(rs|vl|vlh|toml|ps1|psm1|sh|bash|cmd|bat|js|cjs|mjs|ts|json|ya?ml)$') { continue }
            if ($file.Name -eq 'package-lock.json') { continue } # Checked structurally below.
            $count++
            # Skip audit rule definitions and standalone comments, not build commands.
            $code = [IO.File]::ReadAllText($file.FullName) -replace '(?m)^\s*(?://|#(?!\[)).*$', ''
            if ($file.FullName -eq $PSCommandPath) {
                $code = $code -replace '(?m)^\$(?:nativeFile|forbiddenCrate|forbiddenTool|foreignApi|foreignLibrary|nativeModule|comparisonCompiler|comparisonInterpreter|comparisonLabel) = .*$', ''
            }
            # Accept only the two tool-name constants and one report label in the opt-in driver.
            # Keep scanning this file for native API use, linkage and other tool references.
            if ($relative -ceq 'crates/velo-cli/src/bench/references.rs') {
                $code = $code -creplace $comparisonCompiler, ''
                $code = $code -creplace $comparisonLabel, ''
                $code = $code -creplace $comparisonInterpreter, ''
            }
            if ($code -match $forbiddenTool -or $code -match $foreignApi) {
                throw "Review tool reference '$($Matches[0])' in $file"
            }
        }
    }
    Write-Host "Project  $count source, configuration and build files"
    Write-Host "Benchmarks  $comparisons standalone reference sources (opt-in only)"
}

function Test-Editor([string]$Archive) {
    $directory = Join-Path $root 'editors/vscode'
    $npm = [IO.File]::ReadAllText((Join-Path $directory '.npmrc'))
    if ($npm -notmatch '(?m)^omit=optional\s*$' -or $npm -notmatch '(?m)^ignore-scripts=true\s*$') {
        throw 'VS Code build must omit optional packages and disable installation scripts'
    }
    $packages = ([IO.File]::ReadAllText((Join-Path $directory 'package-lock.json')) | ConvertFrom-Json -AsHashtable).packages
    foreach ($key in $packages.Keys) {
        $p = $packages[$key]
        if ($p['optional']) { continue }
        if ($key -match $nativeModule -or
            ($p['hasInstallScript'] -and $key -ne 'node_modules/@vscode/vsce-sign')) {
            throw "Review npm dependency $key"
        }
    }
    $modules = Join-Path $directory 'node_modules'
    if (Test-Path -LiteralPath $modules) {
        foreach ($path in [IO.Directory]::EnumerateFiles($modules,'*',[IO.SearchOption]::AllDirectories)) {
            if ($path -match $nativeFile) { throw "Native npm file $path" }
        }
    } else { Write-Warning 'node_modules is absent. The installed development tree was not checked.' }
    $zip = [IO.Compression.ZipFile]::OpenRead($Archive)
    try {
        foreach ($entry in $zip.Entries) {
            if ($entry.FullName -match $nativeFile) { throw "Native VSIX file $($entry.FullName)" }
            if ($entry.FullName -notmatch '\.(js|sh|cmd|bat|ps1)$') { continue }
            $reader = [IO.StreamReader]::new($entry.Open())
            try {
                if ($reader.ReadToEnd() -match $forbiddenTool) { throw "Review tools in packaged script $($entry.FullName)" }
            } finally { $reader.Dispose() }
        }
        Write-Host "VS Code  $($packages.Count-1) locked entries, $($zip.Entries.Count) VSIX files"
    } finally { $zip.Dispose() }
}

. (Join-Path $PSScriptRoot 'audit-pe.ps1')

$hostTriple = ((& rustc -vV | Select-String '^host: ').Line -replace '^host: ', '')
if (!$hostTriple) { throw 'rustc host unavailable' }
Test-Repository
Test-LockedGraph (Join-Path $root 'Cargo.toml') $hostTriple
Test-LockedGraph (Join-Path $root 'editors/zed/Cargo.toml') 'wasm32-wasip2'
Test-Registry
if ($BinaryDirectory) {
    $BinaryDirectory = (Resolve-Path -LiteralPath $BinaryDirectory).Path
    $vsix = Join-Path $BinaryDirectory 'velo-lang-v3.vsix'
    if (!(Test-Path -LiteralPath $vsix -PathType Leaf)) {
        $vsix = Join-Path $BinaryDirectory 'velo-vscode.vsix'
    }
} else {
    $BinaryDirectory = Join-Path $root 'target/release'
    $vsix = Join-Path $root 'editors/vscode/velo-lang-v3.vsix'
}
Test-Editor $vsix
if ($IsWindows) {
    foreach ($tool in 'velo.exe','velo-lsp.exe') { Test-PeImports (Join-Path $BinaryDirectory $tool) }
    foreach ($binary in $AdditionalBinary) { Test-PeImports (Resolve-Path -LiteralPath $binary).Path }
} elseif ($RequireStaticCrt -or $AdditionalBinary) {
    throw 'The import-table check only supports Windows PE files.'
} else {
    Write-Warning 'Only source, dependency, build and VSIX checks ran. PE inspection is Windows-only.'
}
Write-Host 'Audit passed. See docs/AUDIT.md for scope and toolchain requirements.'
