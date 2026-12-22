#requires -Version 7.0
<#
 Build and package Velo Studio for Windows x64. Invoke from any directory.
 -SkipBuild publishes only the completed NSIS build and checks its payload.
 -SkipTools reuses an already-built x86_64-pc-windows-msvc toolchain and web runtime.
 -SkipNpmCi keeps an already-installed, lockfile-matched front-end dependency tree.
 -OutputDirectory selects a separate release location for preview builds.
#>
[CmdletBinding()]
param([switch] $SkipBuild, [switch] $SkipTools, [switch] $SkipNpmCi, [string] $OutputDirectory)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'This package targets native Windows x64 only.' }
$app = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$repo = (Resolve-Path -LiteralPath (Join-Path $app '../..')).Path
. (Join-Path $PSScriptRoot 'release-paths.ps1')
$triple = 'x86_64-pc-windows-msvc'
$config = Get-Content -LiteralPath "$app/src-tauri/tauri.conf.json" -Raw | ConvertFrom-Json
$version = $config.version
if ($null -ne $env:VELO_RELEASE_VERSION) {
    . (Join-Path $repo 'scripts/release-version.ps1')
    if ($version -cne (Get-VeloReleaseVersion)) {
        throw "Tauri version $version does not match VELO_RELEASE_VERSION. Prepare the versioned checkout before packaging."
    }
}
if ((Get-Content "$app/package.json" -Raw | ConvertFrom-Json).version -cne $version) {
    throw 'Tauri and frontend versions do not agree.'
}
$seven = Get-Command 7z.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
if (!$seven -and ($SkipBuild -or $env:CI -eq 'true')) {
    throw 'CI and -SkipBuild require 7z.exe on PATH to verify the NSIS installer.'
}
$assets = Join-Path $app 'src-tauri/resources'
$licenses = @{
    'LICENSE' = Join-Path $repo 'LICENSE'
    'OFL.txt' = Join-Path $repo 'crates/velo-game/assets/fonts/OFL.txt'
}
$target = Join-Path $repo 'target/studio'
$release = Join-Path $target "$triple/release"
$installer = Join-Path $release "bundle/nsis/$($config.productName)_$($version)_x64-setup.exe"
$work = Join-Path $target ("publish/" + [Guid]::NewGuid().ToString('N'))
$dist = if ($OutputDirectory) {
    [IO.Path]::GetFullPath($OutputDirectory, $PWD.Path)
} else {
    Join-Path $repo 'dist'
}
$old = @{}
foreach ($variable in 'PATH','CARGO_HOME','RUSTUP_HOME','CARGO_TARGET_DIR','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS') {
    $old[$variable] = [Environment]::GetEnvironmentVariable($variable,'Process')
}

function Test-VeloPayload([string]$Folder, [hashtable]$Manifest) {
    foreach ($entry in $Manifest.GetEnumerator()) {
        $path = Join-Path $Folder $entry.Key
        if (!(Test-Path -LiteralPath $path -PathType Leaf) -or (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $entry.Value) {
            throw "Missing or changed payload: $path"
        }
    }
}
function Get-VeloNsisImageHash([string]$BinaryPath) {
    # Tauri patches its bundle discriminator only while building the installer,
    # then restores the portable executable. Account for exactly those 3 bytes
    # in the expected digest, never edit the file or trust the unpacked copy.
    $image = [IO.File]::ReadAllBytes($BinaryPath)
    $ascii = [Text.Encoding]::ASCII.GetString($image)
    $marker = '__TAURI_BUNDLE_TYPE_VAR_UNK'
    $start = $ascii.IndexOf($marker, [StringComparison]::Ordinal)
    if ($start -lt 0 -or $start -ne $ascii.LastIndexOf($marker, [StringComparison]::Ordinal)) {
        throw 'Expected one Tauri portable bundle marker.'
    }
    [Text.Encoding]::ASCII.GetBytes('NSS').CopyTo($image, $start + $marker.Length - 3)
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($image))
}
function Copy-VeloRelease([string]$From, [string]$Name) {
    $digest = (Get-FileHash -LiteralPath $From -Algorithm SHA256).Hash.ToLowerInvariant()
    $file = Join-Path $dist $Name
    Copy-Item -LiteralPath $From -Destination $file -Force
    if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $digest) {
        throw "Copy verification failed: $file"
    }
    Set-Content -LiteralPath "$file.sha256" -Value "$digest  $Name" -Encoding ascii
    Write-Host "$Name    $((Get-Item -LiteralPath $file).Length) bytes    SHA-256 $digest"
}

Push-Location $app
try {
    if (Test-Path -LiteralPath "$repo/.tools/cargo/bin/cargo.exe") {
        $env:CARGO_HOME = Join-Path $repo '.tools/cargo'
        $env:RUSTUP_HOME = Join-Path $repo '.tools/rustup'
        $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
    }
    $env:CARGO_TARGET_DIR = $target
    $env:RUSTFLAGS = $null
    $env:CARGO_ENCODED_RUSTFLAGS = Get-VeloReleaseFlags $repo -StaticCrt
    if (!$SkipBuild) {
        if (!$SkipNpmCi) {
            npm.cmd ci --ignore-scripts --no-fund --no-audit
            if ($LASTEXITCODE) { throw 'npm ci failed.' }
        }
        npm.cmd run test:game
        if ($LASTEXITCODE) { throw 'VeloPlay editor checks failed.' }
        $null = New-Item -ItemType Directory -Path "$assets/examples", "$app/src-tauri/icons", "$app/public" -Force
        foreach ($name in $licenses.Keys) {
            Copy-Item -LiteralPath $licenses[$name] -Destination "$assets/$name" -Force
        }
        foreach ($name in 'velo-logo-master.png','velo-logo.ico','velo-file-icon.ico','velo-icon.svg','velo-header.svg') {
            Copy-Item -LiteralPath "$repo/assets/icons/$name" -Destination $assets -Force
        }
        Copy-Item -LiteralPath "$assets/velo-logo.ico" -Destination "$app/src-tauri/icons/velo.ico" -Force
        Copy-Item -LiteralPath "$assets/velo-icon.svg","$assets/velo-header.svg","$repo/assets/icons/png/velo-logo-128.png" -Destination "$app/public" -Force
        foreach ($example in 'stage27/add','stage27/pipeline','stage27/algo','stage23/debug','stage23/profile','stage6/sort') {
            Copy-Item -LiteralPath "$repo/examples/$example.vl" -Destination "$assets/examples" -Force
        }
        foreach ($name in 'contest.vl','fibonacci.vl') {
            Copy-Item -LiteralPath "$app/examples/$name" -Destination "$assets/examples" -Force
        }
        foreach ($name in 'tower_defense','angry_slingshot','voxel_arena_3d') {
            Copy-Item -LiteralPath "$repo/examples/games/showcase/$name.vl" -Destination "$assets/examples" -Force
        }
        & "$PSScriptRoot/toolchain.ps1" -Destination "$assets/tools" -SkipBuild:$SkipTools
        npm.cmd run tauri -- build --ci --target $triple --bundles nsis -- --locked
        if ($LASTEXITCODE) { throw 'Tauri build failed.' }
        if ($env:CI -eq 'true') {
            # Studio is an independent workspace, outside cargo test at the repository root.
            cargo test --locked --release --manifest-path src-tauri/Cargo.toml --workspace --target $triple --features custom-protocol
            if ($LASTEXITCODE) { throw 'Studio backend checks failed.' }
        }
    }
    if (!(Test-Path -LiteralPath $installer -PathType Leaf)) { throw "Missing installer: $installer" }
    if ((Get-Item -LiteralPath "$release/VeloStudio.exe").VersionInfo.ProductVersion -cne $version) {
        throw "Expected VeloStudio.exe product version $version."
    }
    $null = New-Item -ItemType Directory -Path $work, $dist -Force
    # Portable layout is the same as NSIS. Never recursively package target/,
    # which also contains PDBs, OBJ files and old working directories.
    $payload = @{'VeloStudio.exe' = (Get-FileHash -LiteralPath "$release/VeloStudio.exe").Hash}
    foreach ($file in (Get-ChildItem -LiteralPath $assets -File -Recurse -Force)) {
        $relative = [IO.Path]::GetRelativePath($assets,$file.FullName).Replace('\','/')
        if (!$licenses.ContainsKey($relative) -and $relative -notmatch '^(velo-(?:logo-master\.png|(?:file-icon|logo)\.ico|(?:icon|header)\.svg)|examples/[^/]+\.vl|tools/(?:velo(?:-dap|-lsp)?\.exe|velo-host\.pe|velo_rt\.lib|stdlib\.vlib|web-runtime/velo_play(?:\.js|_bg\.wasm)|stdlib/[^:]*\.(?:vlh?|md)))$') {
            throw "Unexpected resource, inspect before publishing: $relative"
        }
        $payload["resources/$relative"] = (Get-FileHash -LiteralPath $file.FullName).Hash
    }
    foreach ($required in 'examples/fibonacci.vl','examples/contest.vl','tools/velo.exe','tools/velo-lsp.exe','tools/velo-dap.exe','tools/velo-host.pe','tools/velo_rt.lib','tools/stdlib.vlib','tools/stdlib/prelude.vl','tools/web-runtime/velo_play.js','tools/web-runtime/velo_play_bg.wasm','velo-logo.ico','velo-logo-master.png') {
        if (!$payload.ContainsKey("resources/$required")) { throw "Missing bundle resource: $required" }
    }
    foreach ($name in $licenses.Keys) {
        if ($payload["resources/$name"] -ne (Get-FileHash -LiteralPath $licenses[$name]).Hash) {
            throw "Missing or stale license: $name"
        }
    }
    Test-VeloPayload $release $payload
    Test-VeloReleasePaths $repo (@($payload.Keys | ForEach-Object { Join-Path $release $_ }) + $installer)
    foreach ($name in 'tower_defense','angry_slingshot','voxel_arena_3d') {
        $hash = (Get-FileHash -LiteralPath "$repo/examples/games/showcase/$name.vl").Hash
        if ($payload["resources/examples/$name.vl"] -ne $hash) { throw "Stale example $name" }
    }
    if ($seven) {
        $extract = Join-Path $work 'unpacked'
        & $seven.Source x -y $installer "-o$extract" | Out-Null
        if ($LASTEXITCODE) { throw 'Unable to inspect the NSIS archive.' }
        $nsisPayload = $payload.Clone()
        $nsisPayload['VeloStudio.exe'] = Get-VeloNsisImageHash "$release/VeloStudio.exe"
        Test-VeloPayload $extract $nsisPayload
        Write-Host "NSIS verified $($payload.Count) files"
    } else {
        Write-Warning '7z.exe unavailable. Skipping the secondary NSIS extraction check.'
    }
    $zipPath = Join-Path $work 'portable.zip'
    $zip = [IO.Compression.ZipFile]::Open($zipPath, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($file in ($payload.Keys | Sort-Object)) {
            $source = Join-Path $release $file
            $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $zip, $source, "VeloStudio/$file", [IO.Compression.CompressionLevel]::Optimal)
        }
    } finally { $zip.Dispose() }
    $zip = [IO.Compression.ZipFile]::OpenRead($zipPath)
    try {
        if ($zip.Entries.Count -ne $payload.Count) {throw 'Missing ZIP files.'}
        foreach ($entry in $zip.Entries) {
            $stream = $entry.Open()
            try {
                $key = $entry.FullName.Substring('VeloStudio/'.Length)
                if ((Get-FileHash -InputStream $stream -Algorithm SHA256).Hash -ne $payload[$key]) {
                    throw "ZIP verification failed: $key"
                }
            } finally { $stream.Dispose() }
        }
    } finally { $zip.Dispose() }
    Write-Host "ZIP verified $($payload.Count) files"
    Copy-VeloRelease $installer "VeloStudio-Setup-$version-x64.exe"
    Copy-VeloRelease $zipPath "VeloStudio-$version-win64-portable.zip"
} finally {
    Pop-Location
    foreach ($variable in $old.Keys) {
        if ($null -eq $old[$variable]) {
            Remove-Item -LiteralPath "Env:$variable" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($variable,$old[$variable],'Process')
        }
    }
}
