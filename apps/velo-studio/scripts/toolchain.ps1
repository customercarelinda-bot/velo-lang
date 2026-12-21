# Stage an x64 toolchain without a developer sysroot or a redistributable DLL.
[CmdletBinding()]
param([Parameter(Mandatory)][string] $Destination, [switch] $SkipBuild)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
. (Join-Path $PSScriptRoot 'release-paths.ps1')
$triple = 'x86_64-pc-windows-msvc'
$toolchainTarget = Join-Path $repo 'target/studio/toolchain'
$release = Join-Path $toolchainTarget "$triple/release"
$outDir = [IO.Path]::GetFullPath($Destination, $PWD.Path)
if ($outDir -eq $release -or $outDir -eq $repo) { throw 'Expected a separate tools directory.' }
$helper = Join-Path $release 'examples/velo_studio_host.exe'
$webRuntime = Join-Path $repo 'target/web-runtime'
if (!$SkipBuild) {
    $flags = $env:RUSTFLAGS
    $encoded = $env:CARGO_ENCODED_RUSTFLAGS
    $cargoTarget = $env:CARGO_TARGET_DIR
    Push-Location $repo
    try {
        # Keep host-side procedural macros separate from static CRT binaries.
        $env:RUSTFLAGS = $null
        $env:CARGO_ENCODED_RUSTFLAGS = Get-VeloReleaseFlags $repo -StaticCrt
        cargo build --locked --release --target $triple --target-dir $toolchainTarget -p velo-cli -p velo-lsp -p velo-dap -p velo-rt
        if ($LASTEXITCODE) { throw 'Failed to build the Studio sidecars.' }
        cargo build --locked --release --target $triple --target-dir $toolchainTarget -p velo-rt --example velo_studio_host
        if ($LASTEXITCODE) { throw 'Failed to build the PE runtime helper.' }
        # Web runtime is a host-side build product, never built by installed Studio.
        & (Join-Path $repo 'scripts/build-game-web.ps1')
        if ($LASTEXITCODE) { throw 'Failed to build the VeloPlay web runtime.' }
    } finally {
        Pop-Location
        $env:RUSTFLAGS = $flags
        $env:CARGO_ENCODED_RUSTFLAGS = $encoded
        $env:CARGO_TARGET_DIR = $cargoTarget
    }
}
$null = New-Item -ItemType Directory -Force -Path $outDir
foreach ($name in 'velo.exe','velo-lsp.exe','velo-dap.exe','velo_rt.lib') {
    Copy-Item -LiteralPath (Join-Path $release $name) -Destination $outDir -Force
}
$expectedVersion = (Get-Content -LiteralPath "$PSScriptRoot/../package.json" -Raw | ConvertFrom-Json).version
$compiler = Join-Path $outDir 'velo.exe'
$reported = & $compiler --version
if ($LASTEXITCODE -or $reported -ne "velo $expectedVersion") {
    throw "Expected velo $expectedVersion, received $reported"
}
# Multiple Cargo build hashes may coexist. Match the actual byte image linked
# into this compiler, not whichever profile ran most recently.
$binary = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($compiler))
$cache = Get-ChildItem -LiteralPath "$release/build" -Filter stdlib.vlib -Recurse -File |
    Where-Object {
        $image = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($_.FullName))
        $image.StartsWith("VELO-VLIB`0v1`0", [StringComparison]::Ordinal) -and
            $binary.Contains($image, [StringComparison]::Ordinal)
    } | Select-Object -First 1
if (!$cache) { throw "Missing exact precompiled stdlib.vlib for $reported" }
Copy-Item -LiteralPath $cache.FullName -Destination $outDir -Force
$binary = $null
$webOutput = Join-Path $outDir 'web-runtime'
$null = New-Item -ItemType Directory -Force -Path $webOutput
foreach ($name in 'velo_play.js','velo_play_bg.wasm') {
    Copy-Item -LiteralPath (Join-Path $webRuntime $name) -Destination $webOutput -Force
}

# Create a prelinked host containing the runtime and its own RVA catalog.
# The compiler can now link x64 executables with Rust code alone. The helper
# itself is a build tool and is not shipped in the Studio directory.
$template = Join-Path $outDir 'velo-host.pe'
& $helper $template
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $template -PathType Leaf)) {
    throw 'Failed to prepare the offline PE runtime.'
}

# Do not include local compiler caches under stdlib/target, or stale PCHs.
$source = Join-Path $repo 'stdlib'
$modules = 0
foreach ($file in Get-ChildItem -LiteralPath $source -File -Recurse) {
    $relative = $file.FullName.Substring($source.Length + 1)
    if ($relative -match '(^|[\\/])target[\\/]' -or $file.Extension -notin '.vl','.vlh','.md') { continue }
    $to = Join-Path (Join-Path $outDir 'stdlib') $relative
    $null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $to)
    Copy-Item -LiteralPath $file.FullName -Destination $to -Force
    if ($file.Extension -eq '.vl') { $modules++ }
}
foreach ($file in Get-ChildItem -LiteralPath "$outDir/stdlib" -File -Recurse) {
    $path = Join-Path $source ([IO.Path]::GetRelativePath("$outDir/stdlib", $file.FullName))
    if (!(Test-Path -LiteralPath $path -PathType Leaf) -or
        (Get-FileHash -LiteralPath $path).Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
        throw "Stale standard library resource: $($file.FullName)"
    }
}
Test-VeloReleasePaths $repo (Get-ChildItem -LiteralPath $outDir -File -Recurse).FullName
# The release gate must still build usable executables when no developer
# tools are visible. The debug adapter builds through the same -g path.
$check = Join-Path $repo ('target/studio/toolchain-test/' + [Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Force -Path $check
$saved = @{}
foreach ($key in 'PATH','RUSTC','VELO_RT_LIB','LIB','INCLUDE') {
    $saved[$key] = [Environment]::GetEnvironmentVariable($key,'Process')
}
Push-Location $check
try {
    $env:PATH = "$env:SystemRoot\System32"
    $env:RUSTC = Join-Path $check 'absent-rustc.exe'
    $env:VELO_RT_LIB = $null
    $env:LIB = $null
    $env:INCLUDE = $null
    Set-Content 'cache.vl' @('import std','fn main():','    print(1)') -Encoding Ascii
    $timings = (& $compiler --color never check --timings cache.vl 2>&1 | Out-String)
    if ($LASTEXITCODE -or $timings -notmatch "(?m)^stdlib\.vlib\s+[\d.]+\s+$modules\s+0\s+100\.0%") {
        throw "Unexpected precompiled standard library result: $timings"
    }
    Write-Host "$reported loaded all $modules modules from stdlib.vlib (no parser fallback)."
    Set-Content 'studio.vl' "a, b = input_ints()`nprintln(a + b)" -Encoding Ascii
    foreach ($opt in '--fast','-g') {
        & $compiler build $opt studio.vl -o studio.exe
        if ($LASTEXITCODE) { throw "Offline $opt compilation failed" }
        $answer = '11 31' | & (Join-Path $check 'studio.exe')
        if ($LASTEXITCODE -or $answer -ne '42') { throw "Unexpected $opt output: $answer" }
    }
    # Check actual game templates and export artifacts with a PATH that has
    # neither Rust nor wasm-bindgen. Keep the generated project for diagnosis.
    $studio = Join-Path $repo 'apps/velo-studio'
    $game = Join-Path $check 'game'
    $null = New-Item -ItemType Directory -Force -Path "$game/src", "$game/assets"
    Set-Content -LiteralPath "$game/velo.toml" -Encoding ascii -Value @(
        '[package]', 'name = "studio_game"', 'version = "0.1.0"', 'entry = "src/main.vl"'
    )
    Copy-Item -LiteralPath "$studio/public/velo-logo-128.png" -Destination "$game/assets/beacon.png" -Force
    Copy-Item -LiteralPath "$studio/src-tauri/icons/velo.ico" -Destination "$game/app.ico" -Force
    foreach ($templateName in 'game3d','game2d') {
        Copy-Item -LiteralPath "$studio/examples/$templateName.vl" -Destination "$game/src/main.vl" -Force
        & $compiler bundle $game --assets "$game/assets" --icon "$game/app.ico" -o "$game/$templateName.exe"
        if ($LASTEXITCODE) { throw "Offline desktop bundle failed for $templateName" }
        $pe = [IO.File]::ReadAllBytes("$game/$templateName.exe")
        $offset = [BitConverter]::ToInt32($pe, 60)
        if ([BitConverter]::ToUInt16($pe, $offset + 24 + 68) -ne 2) {
            throw "$templateName.exe did not use the Windows GUI subsystem."
        }
        $webDir = Join-Path $game "$templateName-web"
        & $compiler bundle $game --web --assets "$game/assets" -o $webDir
        if ($LASTEXITCODE) { throw "Offline web bundle failed for $templateName" }
        foreach ($file in 'index.html','game.wasm','assets.vpak','velo_play.js','velo_play_bg.wasm') {
            if (!(Get-Item -LiteralPath "$webDir/$file").Length) { throw "Missing web file: $file" }
        }
        & $compiler bundle $game --preset desktop
        if ($LASTEXITCODE -or !(Test-Path -LiteralPath "$game/dist/desktop/studio_game.exe")) {
            throw "Offline desktop preset failed for $templateName"
        }
        & $compiler bundle $game --preset itch-web
        if ($LASTEXITCODE) { throw "Offline itch-web preset failed for $templateName" }
        $archive = [IO.Compression.ZipFile]::OpenRead("$game/dist/studio_game.zip")
        try {
            foreach ($file in 'index.html','game.wasm','assets.vpak','velo_play.js','velo_play_bg.wasm') {
                if (!$archive.GetEntry($file).Length) { throw "Missing itch-web file: $file" }
            }
        } finally { $archive.Dispose() }
    }
    # Exercise the same PE template and asset lookup without a desktop, audio
    # device, loose assets, or any Velo DLLs beside the resulting executable.
    $isolated = Join-Path $check ('probe-' + [Guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $isolated
    $probe = Join-Path $isolated 'read-vpak.exe'
    Copy-Item -LiteralPath "$PSScriptRoot/check-assets.vl" -Destination "$check/check-assets.vl" -Force
    & $compiler bundle "$check/check-assets.vl" --assets "$game/assets" --icon "$game/app.ico" -o $probe
    if ($LASTEXITCODE) { throw 'Unable to link the asset probe' }
    $proc = Start-Process -FilePath $probe -WorkingDirectory $isolated -WindowStyle Hidden -PassThru -Wait
    if ($proc.ExitCode -ne 0) { throw "Isolated asset probe failed with $($proc.ExitCode)" }
    $actual = (Get-FileHash -LiteralPath "$isolated/recovered.png" -Algorithm SHA256).Hash
    if ($actual -ne (Get-FileHash -LiteralPath "$game/assets/beacon.png" -Algorithm SHA256).Hash) {
        throw 'Asset probe decoded different image data.'
    }
} finally {
    Pop-Location
    foreach ($key in $saved.Keys) {
        # In PowerShell 7.5, conversion to System.String may turn null into "".
        # An empty RUSTC would make the following Tauri build try to run " -vV".
        if ($null -eq $saved[$key]) {
            Remove-Item -LiteralPath "Env:$key" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($key,$saved[$key],'Process')
        }
    }
}
Write-Host "Velo toolchain and self-contained Windows linker staged in $outDir"
