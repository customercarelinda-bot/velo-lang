#requires -Version 7.3
# Build a universal desktop VSIX, then validate the actual archive before publishing it to dist.
[CmdletBinding()]
param([string]$Velo)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$root = Split-Path -Parent $PSScriptRoot
$extension = Join-Path $root 'editors/vscode'
$npm = if ($IsWindows) { 'npm.cmd' } else { 'npm' }
if (!$Velo) { $Velo = Join-Path $root $(if ($IsWindows) { 'target/release/velo.exe' } else { 'target/release/velo' }) }
$Velo = (Resolve-Path -LiteralPath $Velo).Path
$version = (Get-Content -LiteralPath "$extension/package.json" -Raw | ConvertFrom-Json).version
if ((& $Velo --version) -cne "velo $version" -or $LASTEXITCODE) { throw "Expected velo $version" }
$name = "velo-lang-$version.vsix"
$source = Join-Path $extension $name
$epoch = $env:SOURCE_DATE_EPOCH
Push-Location $extension
try {
    # Fixed archive timestamps and entry ordering for the 5.0.0 release.
    if (!$epoch) { $env:SOURCE_DATE_EPOCH = '1797724800' }
    & $npm test
    if ($LASTEXITCODE) { throw 'VS Code tests failed' }
    & $npm run package
    if ($LASTEXITCODE) { throw 'VSIX build failed' }
} finally {
    $env:SOURCE_DATE_EPOCH = $epoch
    Pop-Location
}

function Read-VeloVsixEntry([string]$Path) {
    $reader = [IO.StreamReader]::new($archive.GetEntry($Path).Open())
    try { $reader.ReadToEnd() } finally { $reader.Dispose() }
}

$archive = [IO.Compression.ZipFile]::OpenRead($source)
try {
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($entry in $archive.Entries) {
        if (!$seen.Add($entry.FullName) -or $entry.FullName -match '\.(exe|dll|lib|dylib|so|node|vsix|py|cpp|ts|map)$') {
            throw "Unexpected VSIX entry $($entry.FullName)"
        }
    }
    foreach ($path in '[Content_Types].xml','extension.vsixmanifest','extension/package.json',
        'extension/readme.md','extension/language-configuration.json','extension/snippets/velo.json',
        'extension/syntaxes/velo.tmLanguage.json','extension/themes/velo-icon-theme.json',
        'extension/icons/velo-logo-master.png','extension/icons/velo-icon.svg','extension/icons/velo-header.svg',
        'extension/templates/launch.json','extension/out/extension.js','extension/out/commands.js',
        'extension/out/assembly.js','extension/out/debug.js','extension/out/docsPreview.js',
        'extension/node_modules/vscode-languageclient/node.js','extension/node_modules/vscode-jsonrpc/node.js',
        'extension/node_modules/vscode-languageserver-protocol/node.js',
        'extension/node_modules/vscode-languageserver-types/package.json','extension/node_modules/semver/package.json') {
        $file = $archive.GetEntry($path)
        if (!$file -or !$file.Length) { throw "Missing VSIX content $path" }
    }
    $manifest = [xml](Read-VeloVsixEntry 'extension.vsixmanifest')
    $identity = $manifest.PackageManifest.Metadata.Identity
    $json = Read-VeloVsixEntry 'extension/package.json' | ConvertFrom-Json
    if ([version]$version -ge [version]'5.0.0') {
        $license = 'extension/LICENSE.txt'
        if ($json.license -cne 'MIT' -or $manifest.PackageManifest.Metadata.License -cne $license -or
            !$archive.GetEntry($license) -or
            (Read-VeloVsixEntry $license) -cne [IO.File]::ReadAllText((Join-Path $root 'LICENSE'))) {
            throw 'VSIX must include the repository MIT license and declare it in both manifests'
        }
        if ($json.repository.type -cne 'git' -or $json.repository.directory -cne 'editors/vscode' -or
            $json.repository.url -cne 'https://github.com/customercarelinda-bot/velo-lang.git') {
            throw 'Incorrect VSIX source repository'
        }
    }
    if ($identity.HasAttribute('TargetPlatform') -or $identity.Version -cne $version -or
        $json.version -cne $version -or $identity.Id -cne $json.name -or $identity.Publisher -cne $json.publisher -or
        "$($json.publisher).$($json.name)" -cne 'velo-lang.velo-language' -or
        $manifest.PackageManifest.Installation.InstallationTarget.Id -cne 'Microsoft.VisualStudio.Code') {
        throw 'Incorrect extension identity, version or platform'
    }
    Read-VeloVsixEntry 'extension/snippets/velo.json' | node "$extension/test/snippets.cjs" $Velo
    if ($LASTEXITCODE) { throw 'Packaged snippets failed verification' }
    Write-Host "Universal VSIX $version, $($seen.Count) files, VS Code $($json.engines.vscode)"
} finally { $archive.Dispose() }
$dist = [IO.Directory]::CreateDirectory((Join-Path $root 'dist')).FullName
$output = Join-Path $dist $name
Copy-Item -LiteralPath $source -Destination $output -Force
$hash = (Get-FileHash -LiteralPath $output).Hash.ToLowerInvariant()
if ($hash -ne (Get-FileHash -LiteralPath $source).Hash) { throw 'VSIX copy mismatch' }
Write-Host "$hash  $name"
