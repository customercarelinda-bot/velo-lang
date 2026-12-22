#requires -Version 7.3
# Build the website game on Windows with Studio's release files, Rust and Node.js.
[CmdletBinding()]
param(
    [string]$Out = 'target/defender-v5',
    [string]$Tools = 'apps/velo-studio/src-tauri/resources/tools'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. "$PSScriptRoot/release-version.ps1"
$version = Get-VeloReleaseVersion
. (Join-Path $root 'apps/velo-studio/scripts/release-paths.ps1')
$toolsDir = [IO.Path]::GetFullPath($Tools, $root)
$destination = [IO.Path]::GetFullPath($Out, $root)
$work = Join-Path $root ('target/defender-build-' + [guid]::NewGuid().ToString('N'))
$game = Join-Path $work 'game'
$stage = Join-Path $work 'release'
$compiler = Join-Path $work 'velo.exe'
$saved = @{}
foreach ($key in 'CARGO_HOME','RUSTUP_HOME','RUSTC','VELO_HOME','VELO_STDLIB','VELO_RT_LIB') {
    $saved[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
}
$null = New-Item -ItemType Directory -Path $work
try {
    $env:VELO_HOME = $env:VELO_STDLIB = $null
    if (Test-Path -LiteralPath "$root/.tools/cargo/bin/rustc.exe") {
        $env:CARGO_HOME = "$root/.tools/cargo"
        $env:RUSTUP_HOME = "$root/.tools/rustup"
        $env:RUSTC = "$env:CARGO_HOME/bin/rustc.exe"
    }
    # Use the Studio library with rustc so unused sections can be discarded.
    # Embedding the entire offline PE template would exceed the site's 25 MB limit.
    $env:VELO_RT_LIB = "$toolsDir/velo_rt.lib"
    $null = New-Item -ItemType Directory -Path $game, "$stage/desktop", "$work/web-runtime"
    Copy-Item -LiteralPath "$toolsDir/velo.exe" -Destination $compiler
    foreach ($name in 'velo_play.js','velo_play_bg.wasm') {
        Copy-Item -LiteralPath "$toolsDir/web-runtime/$name" -Destination "$work/web-runtime"
    }
    if ((& $compiler --version) -cne "velo $version" -or $LASTEXITCODE) { throw "Expected Velo $version" }
    foreach ($item in 'velo.toml','app.ico','README.md','assets','src','tools') {
        Copy-Item -LiteralPath "$root/examples/games/velo_defender_5/$item" -Destination $game -Recurse
    }
    Test-VeloReleasePaths $root (@($env:VELO_RT_LIB) + (Get-ChildItem -LiteralPath $work -File -Recurse).FullName)
    # Archive the input project before the CLI writes its caches.
    [IO.Compression.ZipFile]::CreateFromDirectory($game, "$stage/VeloDefender-source.zip",
        [IO.Compression.CompressionLevel]::NoCompression, $false)
    Push-Location $game
    try {
        # A relative entry keeps checkout paths out of runtime stack traces.
        & $compiler bundle src/main.vl --preset desktop -o "$work/desktop"
        if ($LASTEXITCODE) { throw 'Desktop export failed' }
        & $compiler bundle src/main.vl --preset itch-web -o "$stage/VeloDefender.zip"
        if ($LASTEXITCODE) { throw 'Web export failed' }
    } finally { Pop-Location }
    Copy-Item -LiteralPath "$work/desktop/main.exe" -Destination "$stage/desktop/VeloDefender.exe"
    [IO.Compression.ZipFile]::ExtractToDirectory("$stage/VeloDefender.zip", "$work/web")
    $expected = 'assets.vpak','game.wasm','index.html','velo_play.js','velo_play_bg.wasm'
    if (Compare-Object $expected (Get-ChildItem -LiteralPath "$work/web" -Force).Name -CaseSensitive) {
        throw 'Unexpected web bundle contents'
    }
    Test-VeloReleasePaths $root (@("$stage/desktop/VeloDefender.exe") + (Get-ChildItem -LiteralPath "$work/web" -File).FullName)
    @'
const assert = require('node:assert/strict')
const read = name => require('node:fs').readFileSync(process.argv[2] + '/' + name)
const exe = read('release/desktop/VeloDefender.exe')
const pack = read('web/assets.vpak')
assert.equal(exe.readUInt16BE(0), 0x4d5a)
assert.equal(exe.subarray(-8).toString(), 'VPAKEND1')
assert.equal(exe.readBigUInt64LE(exe.length - 16), BigInt(pack.length))
assert(exe.subarray(-16 - pack.length, -16).equals(pack))
for (const name of ['velo_play.js', 'velo_play_bg.wasm']) assert(read('web/' + name).equals(read('web-runtime/' + name)))
for (const name of ['game.wasm', 'velo_play_bg.wasm']) assert(WebAssembly.validate(read('web/' + name)))
'@ | node - $work
    if ($LASTEXITCODE) { throw 'Game payload verification failed' }
    $files = 'desktop/VeloDefender.exe','VeloDefender.zip','VeloDefender-source.zip'
    $manifest = foreach ($name in $files) {
        if ((Get-Item -LiteralPath "$stage/$name").Length -ge 25000000) { throw "Too large for website: $name" }
        (Get-FileHash -LiteralPath "$stage/$name" -Algorithm SHA256).Hash.ToLowerInvariant() + '  ' + $name
    }
    $manifest | Set-Content -LiteralPath "$stage/SHA256SUMS" -Encoding utf8NoBOM
    $null = New-Item -ItemType Directory -Path "$destination/desktop" -Force
    foreach ($name in ($files + 'SHA256SUMS')) {
        Copy-Item -LiteralPath "$stage/$name" -Destination "$destination/$name" -Force
    }
    Write-Host "Verified Velo Defender packages in $destination"
} finally {
    foreach ($key in $saved.Keys) { [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process') }
    if ((Resolve-Path -LiteralPath $work).Path -eq $work -and
        (Split-Path -Parent $work) -eq (Join-Path $root 'target') -and !(Get-Item -LiteralPath $work).LinkType) {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
