#requires -Version 7.3
# Verify the distributable outputs, with no fallback to the unpackaged web directory.
param([string]$Velo = 'target/release/velo', [string]$Out = 'dist/phase44')
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $game = 'examples/games/07_star_ferry'
    $desktop = Join-Path $Out 'desktop'
    $zip = Join-Path $Out 'StarFerry.zip'
    $extracted = Join-Path 'target' ("preset-web-" + [guid]::NewGuid().ToString('N'))
    $icon = @(if ($IsWindows) { '--icon'; 'assets/icons/velo-file-icon.ico' })
    & $Velo bundle $game --preset desktop @icon -o $desktop
    if ($LASTEXITCODE) { throw 'Desktop export failed' }
    if (@(Get-ChildItem -Force -LiteralPath $desktop).Count -ne 1) { throw 'Unexpected desktop files' }
    & $Velo bundle $game --preset itch-web -o $zip
    if ($LASTEXITCODE) { throw 'Web export failed' }
    Expand-Archive -LiteralPath $zip -DestinationPath $extracted
    $expected = 'assets.vpak','game.wasm','index.html','velo_play.js','velo_play_bg.wasm'
    if (Compare-Object $expected (Get-ChildItem -LiteralPath $extracted -Force).Name -CaseSensitive) {
        throw 'Incomplete ZIP or unexpected contents'
    }
    $binary = if ($IsWindows) { 'StarFerry.exe' } else { 'StarFerry' }
    & ./scripts/test-game-desktop.ps1 -Executable (Join-Path $desktop $binary) -AssetPack (Join-Path $extracted 'assets.vpak')
    foreach ($mode in 'auto','gl','mobile') {
        $options = @(switch ($mode) {
            auto { '--controls' }
            gl { '--gl'; '--controls' }
            mobile { '--mobile' }
        })
        & node scripts/test-game-web.mjs $extracted --size=960x540 --locales @options
        if ($LASTEXITCODE) { throw "Web smoke test failed ($mode)" }
    }
    Write-Host "Verified $desktop and $zip. Web root $extracted"
} finally {
    Pop-Location
}
