#requires -Version 7.4
# Test the actual packaged extension in a disposable Windows development host.
[CmdletBinding()]
param(
    [string]$CodePath,
    [string]$ReleaseDirectory,
    [switch]$SingleFile,
    [switch]$Bench,
    [switch]$FullBench,
    [string]$VsixPath
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$CodePath) {
    $bin = Split-Path -Parent (Get-Command code.cmd).Source
    $CodePath = Join-Path (Split-Path -Parent $bin) 'Code.exe'
}
if (!$VsixPath) {
    $version = (Get-Content -LiteralPath "$root/editors/vscode/package.json" -Raw | ConvertFrom-Json).version
    $name = "velo-lang-$version.vsix"
    if ($ReleaseDirectory -and (Test-Path -LiteralPath (Join-Path $ReleaseDirectory $name))) {
        $VsixPath = Join-Path $ReleaseDirectory $name
    } elseif ($ReleaseDirectory -and (Test-Path -LiteralPath (Join-Path $ReleaseDirectory 'velo-lang-v3.vsix'))) {
        $VsixPath = Join-Path $ReleaseDirectory 'velo-lang-v3.vsix'
    } else {
        $VsixPath = Join-Path $root "editors/vscode/$name"
    }
}
$vsix = (Resolve-Path -LiteralPath $VsixPath).Path
if (!$ReleaseDirectory) { $ReleaseDirectory = Join-Path $root 'target/release' }
$cli = (Resolve-Path -LiteralPath (Join-Path $ReleaseDirectory 'velo.exe')).Path
foreach ($tool in @('velo-lsp.exe','velo-dap.exe')) {
    [void](Resolve-Path -LiteralPath (Join-Path (Split-Path -Parent $cli) $tool))
}
$tests = Join-Path $root 'editors/vscode/test/host.cjs'
$work = Join-Path $root "target/stage26-host-$([guid]::NewGuid().ToString('N'))"
$profileDir = Join-Path $work 'profile'
$extensions = Join-Path $work 'extensions'
$workspace = Join-Path $work 'workspace'
$report = Join-Path $work 'result.txt'
foreach ($path in @($extensions,$workspace,(Join-Path $profileDir 'User'))) {
    [void][IO.Directory]::CreateDirectory($path)
}
[IO.Compression.ZipFile]::ExtractToDirectory($vsix, (Join-Path $work 'package'))
$extension = Join-Path $work 'package/extension'
$benchRoot = Join-Path $root 'benchmarks'
if ($FullBench) {
    # A full run writes V5_BENCHMARK_REPORT.md. Keep the developer's report intact.
    $benchRoot = [IO.Directory]::CreateDirectory((Join-Path $work 'benchmarks')).FullName
    Copy-Item -LiteralPath (Join-Path $root 'benchmarks/suite') -Destination $benchRoot -Recurse
}
$settings = @{
    # Exercise automatic sibling detection from the compiler path alone.
    'velo.cliPath' = $cli
    'velo.benchmarkQuick' = !$FullBench
    'velo.benchmarkRoot' = $benchRoot
    'workbench.iconTheme' = 'velo-icons'
    'workbench.startupEditor' = 'none'
    'terminal.integrated.enablePersistentSessions' = $false
    'telemetry.telemetryLevel' = 'off'
}
$settings | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $profileDir 'User/settings.json') -Encoding utf8
$arguments = @(
    '--disable-extensions', '--disable-workspace-trust', '--skip-welcome', '--skip-release-notes',
    '--disable-updates', '--new-window', "--user-data-dir=""$profileDir""", "--extensions-dir=""$extensions""",
    "--extensionDevelopmentPath=""$extension""", "--extensionTestsPath=""$tests"""
)
if (!$SingleFile) { $arguments += """$workspace""" }
$environment = @{
    VELO_TEST_FOLDER = if ($SingleFile) { '' } else { $workspace }
    VELO_TEST_REPORT = $report
    VELO_TEST_BENCH = if ($FullBench) { 'full' } elseif ($Bench) { 'quick' } else { '' }
}
# A native debug launch invokes the AOT linker from the extension host. A
# source checkout may have a private rustup installation outside the user PATH.
$localRust = Join-Path $root '.tools/cargo/bin/rustc.exe'
if (!$env:RUSTC -and !(Get-Command rustc.exe -ErrorAction SilentlyContinue) -and
    (Test-Path -LiteralPath $localRust -PathType Leaf)) {
    $environment['RUSTC'] = $localRust
    $environment['CARGO_HOME'] = Join-Path $root '.tools/cargo'
    $environment['RUSTUP_HOME'] = Join-Path $root '.tools/rustup'
}
Write-Host "Extension host output $work"
$process = Start-Process -FilePath $CodePath -WorkingDirectory $work -ArgumentList $arguments -Environment $environment -WindowStyle Hidden -PassThru
$timeout = if ($FullBench) { 1900000 } else { 240000 }
if (!$process.WaitForExit($timeout)) { throw "VS Code host timed out. Inspect $profileDir/logs" }
if (!(Test-Path -LiteralPath $report)) { throw "No test report. Inspect $profileDir/logs" }
$message = Get-Content -LiteralPath $report -Raw
if ($process.ExitCode -ne 0 -or !$message.StartsWith('Passed')) { throw $message }
Write-Host $message
