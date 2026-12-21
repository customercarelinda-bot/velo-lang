#requires -Version 7.3
# Package the already-built Windows toolchain. Never build or run a compiler here.
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
$bundle = 'velo-v3.0'
$archive = "$bundle.zip"
$manifest = 'MANIFEST.sha256'

function Get-VeloDigest([string]$FilePath) {
    (Get-FileHash -LiteralPath $FilePath -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-VeloSources([string]$Directory) {
    # The compiler also writes caches under stdlib/ and individual examples.
    foreach ($item in Get-ChildItem -LiteralPath $Directory) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
        if ($item.PSIsContainer) {
            if ($item.Name -notin 'target','build','dist','node_modules') { Get-VeloSources $item.FullName }
        } elseif ($item.Extension -in '.vl','.vlh','.toml','.md','.in','.out') {
            $item.FullName
        }
    }
}

function Move-VeloArtifact([string]$From, [string]$To, [string]$Name) {
    # Both source and destination must be direct children of these known folders.
    $source = Get-Item -LiteralPath (Join-Path $From $Name) -Force
    $destination = [IO.Path]::GetFullPath((Join-Path $To $Name))
    if ($Name -notin $artifacts -or ($source.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        (Split-Path -Parent $source.FullName) -ne $From -or (Split-Path -Parent $destination) -ne $To -or
        (Test-Path -LiteralPath $destination)) {
        throw "Unsafe or occupied release destination for $Name"
    }
    Move-Item -LiteralPath $source.FullName -Destination $destination
}

if ((Get-Item -LiteralPath $dist).Attributes -band [IO.FileAttributes]::ReparsePoint) {
    throw "Expected a local distribution directory at $dist"
}
$files = @{}
foreach ($tool in 'velo.exe','velo-lsp.exe','velo-dap.exe','velo_rt.lib') {
    $files[$tool] = Join-Path $root "target/release/$tool"
}
$files['stage2/velo_self.exe'] = Join-Path $dist 'stage2/velo_self.exe'
if ((Get-VeloDigest $files['stage2/velo_self.exe']) -ne (Get-VeloDigest (Join-Path $dist 'stage3/velo_self.exe'))) {
    throw 'Stage 2 and Stage 3 differ. Run scripts/bootstrap.ps1 before packaging.'
}
$files['tools/bootstrap.vl'] = Join-Path $root 'tools/bootstrap.vl'
$files['docs/V3_DIFFERENTIAL.tsv'] = Join-Path $root 'docs/V3_DIFFERENTIAL.tsv'
$files['velo-lang-v3.vsix'] = Join-Path $dist 'velo-lang-v3.vsix'
foreach ($name in 'editors/vscode/README.md','editors/vscode/templates/launch.json','assets/icons/velo-file-icon.ico') {
    $files[$name] = Join-Path $root $name
}
foreach ($tree in 'stdlib','examples','docs','compiler/velo_self') {
    foreach ($source in Get-VeloSources (Join-Path $root $tree)) {
        $files[[IO.Path]::GetRelativePath($root, $source).Replace('\','/')] = $source
    }
}
foreach ($name in 'stdlib/io.vl','stdlib/collections.vl','docs/V3_RELEASE_NOTES.md','docs/V3_ACCEPTANCE_REPORT.md') {
    if (!$files.ContainsKey($name)) { throw "Missing release input $name" }
}
foreach ($source in $files.Values) {
    if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Missing release input $source" }
}

# Use a clean staging directory and normalize ZIP metadata for repeatable packaging.
$id = [guid]::NewGuid().ToString('N')
$work = [IO.Directory]::CreateDirectory((Join-Path $dist ".package-v3-$id")).FullName
$stage = [IO.Directory]::CreateDirectory((Join-Path $work $bundle)).FullName
$paths = [string[]]$files.Keys
[Array]::Sort($paths, [StringComparer]::Ordinal)
$digests = @{}
$lines = foreach ($name in $paths) {
    $filePath = Join-Path $stage $name
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $filePath))
    Copy-Item -LiteralPath $files[$name] -Destination $filePath
    $digests[$name] = Get-VeloDigest $filePath
    "$($digests[$name])  $name"
}
$manifestPath = Join-Path $stage $manifest
[IO.File]::WriteAllLines($manifestPath, [string[]]$lines, [Text.UTF8Encoding]::new($false))
$digests[$manifest] = Get-VeloDigest $manifestPath
$archivePath = Join-Path $work $archive
$zip = [IO.Compression.ZipFile]::Open($archivePath, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($name in ($paths + $manifest)) {
        $entry = $zip.CreateEntry("$bundle/$name", [IO.Compression.CompressionLevel]::Optimal)
        $entry.LastWriteTime = [DateTimeOffset]::new(1980, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
        $source = [IO.File]::OpenRead((Join-Path $stage $name))
        try {
            $stream = $entry.Open()
            try { $source.CopyTo($stream) } finally { $stream.Dispose() }
        } finally { $source.Dispose() }
    }
} finally { $zip.Dispose() }

# Hash decompressed ZIP entries, including the manifest itself, before publishing.
$zip = [IO.Compression.ZipFile]::OpenRead($archivePath)
try {
    if ($zip.Entries.Count -ne $digests.Count) { throw 'Unexpected archive entry count' }
    foreach ($name in $digests.Keys) {
        $stream = $zip.GetEntry("$bundle/$name").Open()
        try { $actual = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream)) }
        finally { $stream.Dispose() }
        if ($actual -ne $digests[$name]) { throw "Archive digest mismatch for $name" }
    }
} finally { $zip.Dispose() }
$hash = Get-VeloDigest $archivePath
"$hash  $archive" | Set-Content -LiteralPath (Join-Path $work "$archive.sha256") -Encoding ascii

# Preserve earlier versions and all other dist contents. Never merge stale files.
$artifacts = @($bundle, $archive, "$archive.sha256")
foreach ($name in $artifacts) {
    if (Test-Path -LiteralPath (Join-Path $dist $name)) {
        $backup = [IO.Directory]::CreateDirectory((Join-Path $dist "previous-v3-$id")).FullName
        Move-VeloArtifact $dist $backup $name
        Write-Host "Saved previous $name to $backup"
    }
}
foreach ($name in $artifacts) { Move-VeloArtifact $work $dist $name }
[IO.Directory]::Delete($work, $false)
Write-Host "Verified $($digests.Count) files in $dist/$archive"
Write-Host "SHA-256 $hash"
