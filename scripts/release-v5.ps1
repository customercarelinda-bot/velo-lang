#requires -Version 7.3
# Stage the final, already-built artifacts. Does not commit, tag or upload.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. "$PSScriptRoot/release-version.ps1"
$version = Get-VeloReleaseVersion
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
$outDir = Join-Path $dist "release-v$version"
$work = Join-Path $root ("target/release-v$version/" + [Guid]::NewGuid().ToString('N'))
$tools = Join-Path $root 'apps/velo-studio/src-tauri/resources/tools'
$setup = "VeloStudio-Setup-$version-x64.exe"
$portable = "VeloStudio-$version-win64-portable.zip"
$extension = "velo-lang-$version.vsix"
$cli = "velo-cli-$version-x86_64-windows.zip"
$files = @($setup,$portable,$cli,$extension,'CHANGELOG_V5.md')
$check = 'CHECKSUMS-SHA256.txt'
$null = New-Item -ItemType Directory -Path "$work/packages", "$work/cli" -Force
function Get-VeloDigest([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}
function Test-VeloPackedFiles([string]$Path, [string]$Prefix) {
    $zip = [IO.Compression.ZipFile]::OpenRead($Path)
    try {
        foreach ($item in $manifest.GetEnumerator()) {
            $entry = $zip.GetEntry($Prefix + $item.Key)
            if (!$entry) { throw "Missing $Prefix$($item.Key) in $Path" }
            $stream = $entry.Open()
            try {
                if ((Get-FileHash -InputStream $stream -Algorithm SHA256).Hash -ne $item.Value) {
                    throw "Mismatched toolchain file $($entry.FullName)"
                }
            } finally { $stream.Dispose() }
        }
    } finally { $zip.Dispose() }
}
foreach ($file in $setup,$portable) {
    $hash = (Get-Content -Raw -LiteralPath "$dist/$file.sha256").Trim().Split(' ')[0]
    if ((Get-VeloDigest "$dist/$file") -ne $hash) { throw "Invalid sidecar for $file" }
}
if ((Get-Item -LiteralPath "$dist/$setup").VersionInfo.ProductVersion -cne $version) {
    throw "Expected installer version $version"
}
$vsix = [IO.Compression.ZipFile]::OpenRead("$dist/$extension")
try {
    $reader = [IO.StreamReader]::new($vsix.GetEntry('extension/package.json').Open())
    try { $ext = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
    $reader = [IO.StreamReader]::new($vsix.GetEntry('extension.vsixmanifest').Open())
    try { $metadata = ([xml]$reader.ReadToEnd()).PackageManifest.Metadata } finally { $reader.Dispose() }
    $preRelease = $metadata.SelectSingleNode('//*[@Id="Microsoft.VisualStudio.Code.PreRelease" and @Value="true"]')
    if ($ext.version -cne $version -or $metadata.Identity.Version -cne $version -or
        [bool]$preRelease -ne $version.Contains('-rc.') -or $ext.license -cne 'MIT') {
        throw 'Invalid VSIX'
    }
} finally { $vsix.Dispose() }
$manifest = @{}
foreach ($file in Get-ChildItem -LiteralPath $tools -Recurse -File -Force) {
    $rel = [IO.Path]::GetRelativePath($tools,$file.FullName).Replace('\','/')
    if ($rel -notmatch '^(velo(?:-lsp|-dap)?\.exe|velo-host\.pe|velo_rt\.lib|stdlib\.vlib|stdlib/.+\.(vl|vlh|md)|web-runtime/velo_play(?:_bg\.wasm|\.js))$') {
        throw "Unexpected CLI input $rel"
    }
    $manifest[$rel] = Get-VeloDigest $file.FullName
}
foreach ($name in 'velo.exe','velo-lsp.exe','velo-dap.exe','stdlib.vlib','velo-host.pe','velo_rt.lib','web-runtime/velo_play_bg.wasm','web-runtime/velo_play.js') {
    if (!$manifest.ContainsKey($name)) { throw "Missing $name" }
}
foreach ($file in Get-ChildItem "$root/stdlib" -File -Recurse -Filter '*.vl') {
    $name = [IO.Path]::GetRelativePath($root,$file.FullName).Replace('\','/')
    if ($manifest[$name] -ne (Get-VeloDigest $file.FullName)) { throw "Stale $name" }
}
Test-VeloPackedFiles "$dist/$portable" 'VeloStudio/resources/tools/'
[IO.Compression.ZipFile]::CreateFromDirectory($tools,"$work/packages/$cli",[IO.Compression.CompressionLevel]::Optimal,$false)
$terms = @{
    'LICENSE' = "$root/LICENSE"
    'licenses/SmileySans-OFL.txt' = "$root/crates/velo-game/assets/fonts/OFL.txt"
}
$archive = [IO.Compression.ZipFile]::Open("$work/packages/$cli",[IO.Compression.ZipArchiveMode]::Update)
try {
    foreach ($item in $terms.GetEnumerator()) {
        $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,$item.Value,$item.Key)
        $manifest[$item.Key] = Get-VeloDigest $item.Value
    }
} finally { $archive.Dispose() }
Test-VeloPackedFiles "$work/packages/$cli" ''
[IO.Compression.ZipFile]::ExtractToDirectory("$work/packages/$cli","$work/cli")
$oldPath, $oldHome, $oldStdlib = $env:PATH, $env:VELO_HOME, $env:VELO_STDLIB
$oldRuntime, $oldSysroot = $env:VELO_RT_LIB, $env:VELO_SYSROOT
Push-Location $work
try {
    $env:PATH = "$env:SystemRoot\System32"
    $env:VELO_HOME = $null
    $env:VELO_STDLIB = $null
    # A developer or runner's overrides must not hide a broken packaged runtime.
    $env:VELO_RT_LIB = $null
    $env:VELO_SYSROOT = $null
    $compiler = "$work/cli/velo.exe"
    if ((& $compiler --version) -cne "velo $version" -or $LASTEXITCODE) { throw 'Unexpected CLI version' }
    $sample = Get-Content -Raw -LiteralPath "$root/website/lab/gallery/ai.vl"
    Set-Content -LiteralPath 'smoke.vl' -Value $sample -Encoding utf8NoBOM
    & $compiler check smoke.vl
    if ($LASTEXITCODE) { throw 'Extracted CLI check failed' }
    if (((& $compiler run smoke.vl) -join ',') -cne 'chase,attack' -or $LASTEXITCODE) { throw 'Extracted CLI JIT failed' }
    & $compiler build smoke.vl -o smoke.exe
    if ($LASTEXITCODE) { throw 'Extracted CLI link failed' }
    if (((& ./smoke.exe) -join ',') -cne 'chase,attack' -or $LASTEXITCODE) { throw 'Extracted CLI AOT failed' }
} finally {
    Pop-Location
    $env:PATH, $env:VELO_HOME, $env:VELO_STDLIB = $oldPath, $oldHome, $oldStdlib
    $env:VELO_RT_LIB, $env:VELO_SYSROOT = $oldRuntime, $oldSysroot
}
foreach ($name in $setup,$portable,$extension) {
    Copy-Item -LiteralPath "$dist/$name" -Destination "$work/packages/$name"
}
Copy-Item -LiteralPath "$root/CHANGELOG_V5.md" -Destination "$work/packages/"
$lines = foreach ($name in $files) { "$(Get-VeloDigest "$work/packages/$name")  $name" }
Set-Content -LiteralPath "$work/packages/$check" -Value $lines -Encoding ascii
$null = New-Item -ItemType Directory -Path $outDir -Force
foreach ($file in Get-ChildItem -Force -LiteralPath $outDir) {
    if ($file.Name -notin ($files + $check)) { throw "Unexpected prior release item $file" }
}
foreach ($name in $files + $check) {
    Copy-Item -LiteralPath "$work/packages/$name" -Destination "$outDir/$name" -Force
    if ((Get-VeloDigest "$work/packages/$name") -ne (Get-VeloDigest "$outDir/$name")) {
        throw "Copy verification failed $name"
    }
}
Write-Host "Release folder $outDir"
$lines
