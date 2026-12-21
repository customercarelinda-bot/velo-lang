#requires -Version 7.3
# Verify the handoff, without changing the Git index or creating a tag.
[CmdletBinding()]
param([switch]$NetlifyZip)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'dist/release-v5.0.0'
$site = Join-Path $root 'website/dist'
$manifest = 'CHECKSUMS-SHA256.txt'
$names = @(
    'VeloStudio-Setup-5.0.0-x64.exe'
    'VeloStudio-5.0.0-win64-portable.zip'
    'velo-cli-5.0.0-x86_64-windows.zip'
    'velo-lang-5.0.0.vsix'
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
    # The site now points at the matching GitHub Release. The Node gate checks
    # those exact versioned links instead of looking for a second local copy.
    Push-Location "$root/website"
    try {
        node scripts/check.mjs
        if ($LASTEXITCODE) { throw 'Static site check failed' }
        foreach ($scope in '--release','--site') {
            node scripts/check-public.mjs $scope
            if ($LASTEXITCODE) { throw "Public file scan failed $scope" }
        }
    } finally { Pop-Location }
    Write-Host 'All release checksums match.'
    if ($NetlifyZip) {
        $path = Join-Path $root 'dist/velo-lang-5.0.0-netlify.zip'
        $temp = Join-Path $root ('dist/velo-lang-5.0.0-' + [guid]::NewGuid().ToString('N') + '.zip')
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
    $existing=git tag --list v5.0.0
    if ($existing) { Write-Host "Existing tag: $existing"; return }
    if (git status --porcelain) { Write-Host 'Tag pending: working tree has changes.'; return }
    Write-Host 'Review HEAD before tagging: git tag -a v5.0.0 -m "Velo 5.0.0 LTS"'
} finally { Pop-Location }
