# Smoke-test both Star Ferry builds after running the commands in docs/GAME_BUNDLE.md.
param(
    [string]$Executable = 'dist/StarFerry.exe',
    [string]$AssetPack = 'dist/web/assets.vpak'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$source = if ([IO.Path]::IsPathRooted($Executable)) { $Executable } else { Join-Path $root $Executable }
$webPack = if ([IO.Path]::IsPathRooted($AssetPack)) { $AssetPack } else { Join-Path $root $AssetPack }
$image = [IO.File]::ReadAllBytes($source)
if ($IsLinux) {
    if ([BitConverter]::ToUInt32($image, 0) -ne 0x464C457F) { throw 'Expected a Linux ELF executable' }
} else {
    $pe = [BitConverter]::ToInt32($image, 60)
    if ([BitConverter]::ToUInt32($image, $pe) -ne 0x4550 -or
        [BitConverter]::ToUInt16($image, $pe + 24 + 68) -ne 2) {
        throw 'Expected a Windows GUI executable'
    }
}
$end = $image.Length - 16
$length = [BitConverter]::ToInt64($image, $end)
if ($length -lt 20 -or $length -gt $end -or
    [Text.Encoding]::ASCII.GetString($image, $end + 8, 8) -ne 'VPAKEND1') {
    throw 'Invalid VPAK trailer'
}
$sha = [Security.Cryptography.SHA256]::Create()
try {
    $embedded = $sha.ComputeHash($image, $end - $length, $length)
    $digest = [BitConverter]::ToString($embedded).Replace('-', '')
    if ($digest -ne (Get-FileHash -LiteralPath $webPack -Algorithm SHA256).Hash) {
        throw 'Native and Web resources differ'
    }
} finally {
    $sha.Dispose()
}

# Never inherit a compiler or check out assets from the project during launch.
$folder = Join-Path ([IO.Path]::GetTempPath()) ('Star Ferry ' + [Guid]::NewGuid().ToString('N'))
$game = Join-Path $folder (Split-Path -Leaf $source)
$oldPath = $env:Path
$oldSmoke = $env:VELOPLAY_BUNDLE_TEST
New-Item -ItemType Directory -Path $folder | Out-Null
try {
    Copy-Item -LiteralPath $source -Destination $game
    $env:VELOPLAY_BUNDLE_TEST = '1'
    if ($IsLinux) {
        $env:Path = '/usr/bin:/bin'
        $process = Start-Process -FilePath $game -WorkingDirectory $folder -PassThru
    } else {
        $env:Path = "$env:SystemRoot\System32"
        $process = Start-Process -FilePath $game -WorkingDirectory $folder -WindowStyle Hidden -PassThru
    }
    if (!$process.WaitForExit(30000)) {
        $process.Kill()
        $process.WaitForExit()
        throw 'Star Ferry timed out'
    }
    $process.Refresh()
    if ($process.ExitCode -ne 0) { throw "Game exit code $($process.ExitCode)" }
    if (@(Get-ChildItem -LiteralPath $folder -Force).Count -ne 1) {
        throw "Unexpected files in $folder"
    }
    "Star Ferry passed. Standalone exit 0, VPAK $length bytes, SHA256 $digest"
} finally {
    $env:Path = $oldPath
    $env:VELOPLAY_BUNDLE_TEST = $oldSmoke
    if (Test-Path -LiteralPath $game -PathType Leaf) { Remove-Item -LiteralPath $game }
    [IO.Directory]::Delete($folder, $false)
}
