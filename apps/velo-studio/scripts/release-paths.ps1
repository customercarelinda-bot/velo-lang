# Use Cargo's encoded form so a space in a developer's home or checkout is
# part of the path, never a new rustc argument. Rust uses the last match.
function Get-VeloReleaseFlags([string]$Repository, [switch]$StaticCrt) {
    $flags = @()
    if ($StaticCrt) { $flags += '-Ctarget-feature=+crt-static' }
    $roots = @(
        @{ Path = [Environment]::GetFolderPath('UserProfile'); Name = 'home' }
        @{ Path = $Repository; Name = 'src' }
        @{ Path = $env:CARGO_HOME; Name = 'cargo' }
        @{ Path = $env:RUSTUP_HOME; Name = 'rustup' }
    )
    foreach ($entry in $roots) {
        if (!$entry.Path) { continue }
        $path = [IO.Path]::GetFullPath($entry.Path)
        $variants = @($path)
        if ($IsWindows) { $variants += @($path.Replace('\','/'), "\\?\$path") }
        foreach ($from in $variants) {
            $flags += "--remap-path-prefix=$from=/velo/$($entry.Name)"
        }
    }
    $flags -join [char]31
}

# --remap-path-prefix covers source locations, but an env! string, old
# prebuilt tool or external resource may still contain a local directory.
# Scan both UTF-8 and UTF-16LE, also across buffer boundaries.
function Test-VeloReleasePaths([string]$Repository, [string[]]$Files) {
    $latin = [Text.Encoding]::Latin1
    $paths = foreach ($root in $Repository, [Environment]::GetFolderPath('UserProfile'), $env:CARGO_HOME, $env:RUSTUP_HOME) {
        if (!$root) { continue }
        $path = [IO.Path]::GetFullPath($root)
        $path
        if ($IsWindows) {
            $path.Replace('\', '/')
            $path.Replace('\', '\\')
        }
    }
    $needles = foreach ($path in ($paths | Sort-Object -Unique)) {
        $latin.GetString([Text.Encoding]::UTF8.GetBytes($path))
        $latin.GetString([Text.Encoding]::Unicode.GetBytes($path))
    }
    $overlap = ($needles | Measure-Object -Property Length -Maximum).Maximum - 1
    $buf = [byte[]]::new(1MB)
    foreach ($path in $Files) {
        $reader = [IO.File]::OpenRead((Resolve-Path -LiteralPath $path).Path)
        try {
            $tail = ''
            while (($n = $reader.Read($buf, 0, $buf.Length)) -gt 0) {
                $chunk = $tail + $latin.GetString($buf, 0, $n)
                foreach ($needle in $needles) {
                    if ($chunk.Contains($needle, [StringComparison]::OrdinalIgnoreCase)) {
                        throw "Local build path found in $([IO.Path]::GetFileName($path))"
                    }
                }
                $tail = $chunk.Substring([Math]::Max(0, [int]($chunk.Length - $overlap)))
            }
        } finally { $reader.Dispose() }
    }
    Write-Host "Checked $($Files.Count) release files for local build paths."
}
