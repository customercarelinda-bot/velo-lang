#requires -Version 7.3
# Deterministically package reviewed sources. Keep inputs, binaries and caches local.
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '../..')
try {
    . (Join-Path $PSScriptRoot 'version.ps1')
    $version = Get-ArenaReleaseVersion
    $data = Get-Content -Raw -LiteralPath benchmarks/v5_results.json | ConvertFrom-Json -AsHashtable
    if ($data.release -cne $version -or $data.compilers.velo -cne "velo $version" -or
        $data.cases.Count -ne 6 -or $data.runs -ne 10 -or $data.warmups -ne 3) {
        throw "Expected six release measurements from velo $version"
    }
    if ($data.toolchain_sha256.Count -lt 2 -or ($data.toolchain_sha256.Values -cnotmatch '^[0-9a-f]{64}$')) {
        throw 'Missing compiler or runtime fingerprint'
    }
    $files = @(
        'benchmarks/V5_ARENA_REPORT.md'
        'benchmarks/v5_results.json'
        # Historical fixtures for the runner tests.
        'benchmarks/V4_BENCHMARK_REPORT.md'
        'benchmarks/v4_results.json'
        'benchmarks/v4_arena/baseline.json'
        'benchmarks/v4_arena/Cargo.lock'
        'benchmarks/v4_arena/Cargo.toml'
        'benchmarks/v4_arena/LTS.md'
        'benchmarks/v4_arena/package.ps1'
        'benchmarks/v4_arena/run.ps1'
        'benchmarks/v4_arena/version.ps1'
        'benchmarks/v4_arena/src/input.rs'
        'benchmarks/v4_arena/src/main.rs'
        'benchmarks/v4_arena/src/meter.rs'
        'benchmarks/v4_arena/src/report.rs'
        'benchmarks/v4_arena/src/verification.rs'
        'crates/velo-cli/src/bench/md5.rs'
    )
    foreach ($case in $data.cases) {
        if ($case.jit_output_md5 -ne $case.output_md5 -or $case.output_md5 -cnotmatch '^[0-9a-f]{32}$') {
            throw "Missing or inconsistent JIT results for $($case.id)"
        }
        foreach ($lane in 'velo','cpp','tuned','python') {
            $v = $case.variants[$lane]
            if (!$v.available -or $v.verified_runs -ne 14 -or $v.output_md5 -ne $case.output_md5 -or
                $v.samples_ms.Count -ne 10 -or !$v.source_md5.ContainsKey($v.source)) {
                throw "Missing release results for $($case.id) $lane"
            }
            foreach ($entry in $v.source_md5.GetEnumerator()) {
                if ($entry.Key -cnotmatch '^benchmarks/(v4_arena/[a-z]+\.vl|suite/v4_arena/[a-z_]+\.(cpp|hpp|py))$' -or
                    (Get-FileHash -Algorithm MD5 -LiteralPath $entry.Key).Hash -ne $entry.Value) {
                    throw "Unrecognized or outdated source $($entry.Key)"
                }
                $files += $entry.Key
            }
        }
    }
    $bytes = [IO.MemoryStream]::new()
    try {
        $zip = [IO.Compression.ZipArchive]::new($bytes, 'Create', $true)
        try {
            foreach ($path in $files | Sort-Object -Unique) {
                $entry = $zip.CreateEntry($path)
                $entry.LastWriteTime = [DateTimeOffset]::UnixEpoch.AddYears(30)
                $stream = $entry.Open()
                try {
                    $raw = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $path).Path)
                    $stream.Write($raw, 0, $raw.Length)
                } finally { $stream.Dispose() }
            }
            $entry = $zip.CreateEntry('README.md')
            $entry.LastWriteTime = [DateTimeOffset]::UnixEpoch.AddYears(30)
            $writer = [IO.StreamWriter]::new($entry.Open())
            try {
                $writer.Write("# Velo $version 性能实验室`n`n[如何复现](benchmarks/v4_arena/LTS.md) · [实测报告](benchmarks/V5_ARENA_REPORT.md) · [原始样本](benchmarks/v5_results.json)`n")
            } finally { $writer.Dispose() }
        } finally { $zip.Dispose() }
        $dir = New-Item -ItemType Directory -Path target/bench47 -Force
        $dest = Join-Path $dir.FullName "velo-benchmarks-$version.zip"
        [IO.File]::WriteAllBytes($dest, $bytes.ToArray())
        Get-FileHash -LiteralPath $dest
    } finally { $bytes.Dispose() }
} finally { Pop-Location }
