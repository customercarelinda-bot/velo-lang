#requires -Version 7.0
<#
  Run Install, perform the Explorer and F11 checks, then run Running and
  Uninstall. This is an opt-in interactive acceptance test for a clean v5
  profile. It never uninstalls an existing copy or changes UserChoice.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('Install','Running','Uninstall')][string] $Phase)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'The NSIS acceptance test runs on Windows.' }
$repo = (Resolve-Path -LiteralPath "$PSScriptRoot/../../..").Path
$version = (Get-Content -LiteralPath "$PSScriptRoot/../package.json" -Raw | ConvertFrom-Json).version
$root = Join-Path $repo 'target/studio/acceptance'
$state = Join-Path $root 'active.json'
$reg = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
$classes = 'HKCU:\Software\Classes'
$programs = [Environment]::GetFolderPath('Programs')
$desktop = [Environment]::GetFolderPath('DesktopDirectory')
$nsis = "$reg\Velo Studio 5"
$types = [ordered]@{vl='VeloStudio5.Source';vlh='VeloStudio5.Header'}

function Get-VeloDefault([string]$Path) {
    if (Test-Path -LiteralPath $Path) { (Get-Item -LiteralPath $Path).GetValue('') }
}
function Get-VeloBaseline {
    $values = [ordered]@{}
    foreach ($ext in $types.Keys) {
        $default = Get-VeloDefault "$classes\.$ext"
        $values[$ext] = $default
        if ($default) {
            $values["$ext.command"] = Get-VeloDefault "$classes\$default\shell\open\command"
        }
    }
    $old = Get-ItemProperty -LiteralPath "$reg\Velo Studio" -ErrorAction SilentlyContinue
    $values['v4.version'] = $old.DisplayVersion
    $values['v4.install'] = $old.InstallLocation
    $files = @("$programs\Velo Studio.lnk","$desktop\Velo Studio.lnk")
    if ($old.InstallLocation) { $files += Join-Path ($old.InstallLocation.Trim('"')) 'VeloStudio.exe' }
    foreach ($file in $files) {
        if (Test-Path -LiteralPath $file -PathType Leaf) {
            $values[$file] = (Get-FileHash -LiteralPath $file).Hash
        }
    }
    $values | ConvertTo-Json -Compress
}
function Test-VeloArtifact([string]$Path) {
    $sha = ((Get-Content -LiteralPath "$Path.sha256" -Raw) -split '\s+')[0]
    if ($sha -ne (Get-FileHash -LiteralPath $Path).Hash) { throw "SHA-256 mismatch for $Path" }
}
if ($Phase -eq 'Install') {
    $installer = "$repo/dist/VeloStudio-Setup-$version-x64.exe"
    $archive = "$repo/dist/VeloStudio-$version-win64-portable.zip"
    Test-VeloArtifact $installer
    Test-VeloArtifact $archive
    foreach ($path in @(
        $state, $nsis, 'HKCU:\Software\velo\Velo Studio 5',
        "$env:APPDATA\dev.velo.studio.v5","$env:LOCALAPPDATA\dev.velo.studio.v5",
        "$env:LOCALAPPDATA\Velo Studio 5","$programs\Velo Studio 5.lnk","$desktop\Velo Studio 5.lnk",
        "$classes\VeloStudio5.Source","$classes\VeloStudio5.Header"
    )) {
        if (Test-Path -LiteralPath $path) { throw "Existing v5 state, refusing to replace $path" }
    }
    foreach ($ext in $types.Keys) {
        if (Test-Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.$ext\UserChoice") {
            throw "Windows has an explicit choice for .$ext. Use a clean test account."
        }
    }
    if (Get-Process -Name VeloStudio -ErrorAction SilentlyContinue) { throw 'Studio already running' }
    $id = [guid]::NewGuid().ToString('N')
    $work = Join-Path $root $id
    $null = New-Item -ItemType Directory -Path "$work\Open", "$work\Games"
    [IO.Compression.ZipFile]::ExtractToDirectory($archive,"$work\Portable")
    Copy-Item -LiteralPath "$PSScriptRoot/../examples/fibonacci.vl" -Destination "$work\Open\StudioVerify.vl"
    Copy-Item -LiteralPath "$repo/examples/stage25/arithmetic.vlh" -Destination "$work\Open\StudioHeader.vlh"
    $baseline = Get-VeloBaseline
    $install = "$work\Velo Studio 5"
    $result = Start-Process -WindowStyle Hidden -Wait -PassThru -FilePath $installer -ArgumentList "/S /NS /Associate /D=$install"
    if ($result.ExitCode) { throw "NSIS exit code $($result.ExitCode)" }
    $uninstall = "$install\uninstall.exe"
    @{ id=$id; previous=$baseline; uninstaller=(Get-FileHash -LiteralPath $uninstall).Hash } |
        ConvertTo-Json | Set-Content -LiteralPath $state
}
$run = Get-Content -LiteralPath $state -Raw | ConvertFrom-Json
if ($run.id -notmatch '^[a-f0-9]{32}$') { throw 'Invalid acceptance directory' }
$work = Join-Path $root $run.id
$install = "$work\Velo Studio 5"
$tools = "$install\resources\tools"
$uninstall = "$install\uninstall.exe"
$entry = Get-ItemProperty -LiteralPath $nsis
if ($entry.InstallLocation.Trim('"') -ne $install -or $entry.DisplayVersion -ne $version -or
    (Get-FileHash -LiteralPath $uninstall).Hash -ne $run.uninstaller -or
    (Get-Item -LiteralPath $install).Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) {
    throw 'Unexpected installation. Refusing to modify it.'
}
if ($Phase -eq 'Uninstall') {
    if (Get-Process -Name VeloStudio -ErrorAction SilentlyContinue) { throw 'Close the test application first.' }
    foreach ($path in "$env:APPDATA\dev.velo.studio.v5","$env:LOCALAPPDATA\dev.velo.studio.v5") {
        if ((Test-Path -LiteralPath $path) -and (Get-Item -LiteralPath $path).Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) {
            throw "Unexpected profile link $path"
        }
    }
    $result = Start-Process -WindowStyle Hidden -Wait -PassThru -FilePath $uninstall -ArgumentList '/S /DELETEAPPDATA'
    if ($result.ExitCode) { throw "Uninstaller exit code $($result.ExitCode)" }
    foreach ($path in @($nsis,$install,"$classes\VeloStudio5.Source","$classes\VeloStudio5.Header",
                        "$programs\Velo Studio 5.lnk","$desktop\Velo Studio 5.lnk",
                        "$env:APPDATA\dev.velo.studio.v5","$env:LOCALAPPDATA\dev.velo.studio.v5")) {
        if (Test-Path -LiteralPath $path) { throw "Unexpected uninstall residue $path" }
    }
    if ((Get-VeloBaseline) -cne $run.previous) { throw 'Original file associations or v4 installation changed' }
    Move-Item -LiteralPath $state -Destination "$work\completed.json"
    Write-Output 'Uninstall passed. Previous associations, Studio version, binary and shortcuts unchanged.'
    return
}
foreach ($ext in $types.Keys) {
    $prog = $types[$ext]
    if ((Get-VeloDefault "$classes\.$ext") -ne $prog -or
        (Get-VeloDefault "$classes\$prog\shell\open\command") -ne ('"{0}\VeloStudio.exe" "%1"' -f $install)) {
        throw "Unexpected association for .$ext"
    }
    Write-Output ".$ext => $prog => $install\VeloStudio.exe"
}
if ($Phase -eq 'Running') {
    $ide = Get-Process -Name VeloStudio | Where-Object { $_.Path -eq "$install\VeloStudio.exe" }
    $game = Get-Process -Name velo | Where-Object { $_.Path -eq "$tools\velo.exe" }
    if (!$ide -or !$game) { throw 'Expected the installed Studio process and the F11 JIT process' }
    $ide, $game | Select-Object Id,Path,MainWindowTitle | Format-List
    $projects = @(Get-ChildItem -LiteralPath "$work\Games" -Directory)
    if (!$projects.Count) { throw 'Missing game project created by the wizard' }
    foreach ($project in $projects) {
        foreach ($file in 'velo.toml','src/main.vl','app.ico','assets') {
            if (!(Test-Path -LiteralPath (Join-Path $project.FullName $file))) {
                throw "Incomplete project $($project.FullName): $file"
            }
        }
        Write-Output "Verified $($project.FullName)"
    }
    return
}
$portable = "$work\Portable\VeloStudio"
$files = Get-ChildItem -LiteralPath "$portable\resources" -File -Recurse
foreach ($source in $files) {
    $dest = Join-Path $install ([IO.Path]::GetRelativePath($portable,$source.FullName))
    if ((Get-FileHash -LiteralPath $source.FullName).Hash -ne (Get-FileHash -LiteralPath $dest).Hash) {
        throw "Unexpected installed file $dest"
    }
}
Write-Output "Verified $($files.Count) installed resources against portable archive."
foreach ($base in $install, $portable) {
    $compiler = "$base\resources\tools\velo.exe"
    $reported = & $compiler --version
    if ($LASTEXITCODE -or $reported -ne "velo $version") { throw "Wrong compiler at $compiler" }
    & $compiler check "$work\Open\StudioVerify.vl"
    if ($LASTEXITCODE) { throw "Compiler failed in $base" }
    Write-Output "$reported verified at $base"
}
Write-Output "Double-click $work\Open\StudioVerify.vl and create the game in $work\Games"
