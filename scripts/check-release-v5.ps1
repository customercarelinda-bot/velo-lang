#requires -Version 7.3
# Verify the handoff, without changing the Git index or creating a tag.
[CmdletBinding()]
param([switch]$NetlifyZip, [switch]$ArtifactsOnly)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/release-version.ps1"
$version = Get-VeloReleaseVersion
if ($NetlifyZip -and $ArtifactsOnly) { throw 'Cannot package the website with -ArtifactsOnly' }
$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root "dist/release-v$version"
$site = Join-Path $root 'website/dist'
$manifest = 'CHECKSUMS-SHA256.txt'
$names = @(
    "VeloStudio-Setup-$version-x64.exe"
    "VeloStudio-$version-win64-portable.zip"
    "velo-cli-$version-x86_64-windows.zip"
    "velo-lang-$version.vsix"
    'CHANGELOG_V5.md'
)
Push-Location $root
try {
    $listed = @(Get-ChildItem -Force -LiteralPath $release | Select-Object -ExpandProperty Name)
    if (Compare-Object ($names + $manifest) $listed -CaseSensitive) { throw 'Unexpected release contents' }
    $expected = foreach ($name in $names) {
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath "$release/$name").Hash.ToLowerInvariant()
        "$hash  $name"
    }
    if (Compare-Object $expected @(Get-Content -LiteralPath "$release/$manifest") -CaseSensitive) {
        throw 'Release SHA-256 mismatch'
    }
    # CI can check the six release assets before building the site.
    Push-Location "$root/website"
    try {
        node scripts/check-public.mjs --release
        if ($LASTEXITCODE) { throw 'Public file scan failed --release' }
        Write-Host "All release checksums match for v$version."
        if ($ArtifactsOnly) { return }
        node scripts/check.mjs
        if ($LASTEXITCODE) { throw 'Static site check failed' }
        node scripts/check-public.mjs --site
        if ($LASTEXITCODE) { throw 'Public file scan failed --site' }
    } finally { Pop-Location }
    if ($NetlifyZip) {
        $path = Join-Path $root "dist/velo-lang-$version-netlify.zip"
        $temp = Join-Path $root ("dist/velo-lang-$version-" + [guid]::NewGuid().ToString('N') + '.zip')
        $local = @(Get-ChildItem -LiteralPath $site -Recurse -File -Force)
        if ($local | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }) {
            throw 'Linked file in website'
        }
        [IO.Compression.ZipFile]::CreateFromDirectory($site,$temp,[IO.Compression.CompressionLevel]::Optimal,$false)
        $zip = [IO.Compression.ZipFile]::OpenRead($temp)
        try {
            if (!$zip.GetEntry('index.html') -or $zip.Entries.Count -ne $local.Count) {
                throw 'Expected index.html at ZIP root and matching file count'
            }
            foreach ($item in $local) {
                $name = [IO.Path]::GetRelativePath($site,$item.FullName).Replace('\','/')
                $entry = $zip.GetEntry($name)
                if (!$entry) { throw "Missing ZIP entry $name" }
                $stream = $entry.Open()
                try {
                    if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $item.FullName).Hash) {
                        throw "Content mismatch $name"
                    }
                } finally { $stream.Dispose() }
            }
        } finally { $zip.Dispose() }
        [IO.File]::Move($temp,$path,$true)
        Write-Host "Verified $($local.Count) site files, $((Get-Item $path).Length) bytes"
        Get-FileHash -LiteralPath $path
    }
    git status --short --branch
    if ($LASTEXITCODE) { throw 'git status failed' }
    $state=git status --porcelain=v2 --branch --untracked-files=no
    if ($LASTEXITCODE) { throw 'Cannot determine current revision' }
    if ($state -contains '# branch.oid (initial)') { Write-Host 'Tag pending: no commit exists.'; return }
    $existing=git tag --list "v$version"
    if ($existing) { Write-Host "Existing tag: $existing"; return }
    if (git status --porcelain) { Write-Host 'Tag pending: working tree has changes.'; return }
    Write-Host ('Review HEAD before tagging: git tag -a v{0} -m "Velo {0}"' -f $version)
} finally { Pop-Location }
