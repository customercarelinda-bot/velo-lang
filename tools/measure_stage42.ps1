# PowerShell 7, Windows x64. Run after building the release CLI, runtime and Studio host.
[CmdletBinding()]
param([switch]$SkipStudio, [switch]$Smoke, [switch]$WorkersOnly, [switch]$Tower)
$ErrorActionPreference = 'Stop'
if ($Tower -and -not $WorkersOnly) { throw '-Tower requires -WorkersOnly' }
if ($WorkersOnly -and $SkipStudio) { throw 'The worker comparison uses the Studio PE template' }
$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'target/release'
$cli = Join-Path $release 'velo.exe'
$work = Join-Path $root ('target/phase42-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $work
Write-Output "Artifacts $work"
$warmup = if ($Smoke) { 1 } else { 3 }
$runs = if ($Smoke) { 2 } else { 10 }
$inputDir = Join-Path $root 'examples/phase42'
$fixture = if ($Tower) { Join-Path $root 'examples/games/showcase/tower_defense.vl' } else { Join-Path $inputDir 'hot/main.vl' }
$rows = [Collections.Generic.List[object]]::new()

function Measure-VeloRebuild([string]$compiler, [string]$mode, [int]$workers, [int]$trial=0) {
    # Isolate caches and binaries. Windows may retain the last process image briefly.
    $name = if ($WorkersOnly) { "$mode-$trial" } else { $mode }
    $project = New-Item -ItemType Directory -Path (Join-Path $work $name)
    $source = Get-Content $fixture -Raw -Encoding utf8
    if (-not $Tower -and -not $source.Contains('radius = 126.0')) { throw 'Fixture changed' }
    $src = Join-Path $project 'main.vl'
    $dest = Join-Path $project 'orbit.exe'
    $env:VELO_CODEGEN_UNITS = "$workers"
    $changes = if ($WorkersOnly) { 0 } else { $runs }
    for ($i=0; $i -le $changes; $i++) {
        [IO.File]::WriteAllText($src, $source.Replace('radius = 126.0', "radius = $($i + 126).0"))
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $lines = & $compiler build $src -O3 --timings -o $dest 2>&1
        $elapsed = $clock.Elapsed.TotalMilliseconds
        if ($LASTEXITCODE) { throw ($lines -join [Environment]::NewLine) }
        $lines | Set-Content -Encoding utf8 (Join-Path $project "timings-$i.txt")
        $log = $lines -join [Environment]::NewLine
        if ($log -notmatch '(?m)^stdlib\.vlib\s+[\d.]+\s+\d+\s+0\s+100\.0%') { throw $log }
        if ($log -notmatch '(?m)^codegen_unit\s+([\d.]+)\s+(\d+)\s+(\d+)') { throw $log }
        $codegen = [double]$Matches[1]
        $hits = [int]$Matches[2]
        $misses = [int]$Matches[3]
        if ($i -eq 0 -and ($hits -ne 0 -or $misses -le 1)) { throw $log }
        if ($i -gt 0 -and ($misses -ne 1 -or $hits -eq 0 -or $log -notmatch 'rebuilt draw')) { throw $log }
        if ($log -notmatch '(?m)^link_and_publish\s+([\d.]+)') { throw $log }
        $rows.Add([pscustomobject]@{case=$mode; round=$trial+$i; ms=$elapsed; codegen_ms=$codegen; hits=$hits; misses=$misses; link_ms=[double]$Matches[1]})
    }
    Push-Location (Split-Path -Parent $fixture)
    try {
        $result = & $dest
        if ($LASTEXITCODE -or (-not $Tower -and $result -notcontains 'Cobalt Bay')) { throw "Cannot run rebuilt game $result" }
    } finally { Pop-Location }
}

$old = @{}
foreach ($key in 'VELO_RT_LIB','VELO_CODEGEN_UNITS','VELOPLAY_HEADLESS','VELOPLAY_AUDIO','VELO_HOT_DEMO_TEST','VELOPLAY_SHOWCASE_TEST') {
    $old[$key] = [Environment]::GetEnvironmentVariable($key)
}
try {
    $env:VELO_RT_LIB = $null
    $env:VELOPLAY_HEADLESS = '1'
    $env:VELOPLAY_AUDIO = 'silent'
    $env:VELO_HOT_DEMO_TEST = '1'
    if ($Tower) { $env:VELOPLAY_SHOWCASE_TEST = '1' }
    if (-not $WorkersOnly) { Measure-VeloRebuild $cli 'cli' 8 }
    if (-not $SkipStudio) {
        $tools = New-Item -ItemType Directory -Path (Join-Path $work 'tools')
        foreach ($file in 'velo.exe','velo_rt.lib') {
            Copy-Item -LiteralPath (Join-Path $release $file) -Destination $tools
        }
        & (Join-Path $release 'examples/velo_studio_host.exe') (Join-Path $tools 'velo-host.pe')
        if ($LASTEXITCODE) { throw 'PE template generation failed' }
        $studio = Join-Path $tools 'velo.exe'
        if ($WorkersOnly) {
            for ($i=1-$warmup; $i -le $runs; $i++) {
                $order = if ($i % 2) { 1,8 } else { 8,1 }
                foreach ($workers in $order) {
                    Measure-VeloRebuild $studio "workers-$workers" $workers $i
                }
            }
            if (($rows.misses | Sort-Object -Unique).Count -ne 1) { throw 'Mismatched codegen unit counts' }
            $rows | ConvertTo-Json | Set-Content -Encoding utf8 (Join-Path $work 'workers.json')
            foreach ($group in ($rows | Group-Object case)) {
                $times = @($group.Group | Where-Object { $_.round -gt 0 } | Select-Object -ExpandProperty codegen_ms | Sort-Object)
                $median = ($times[$runs/2-1] + $times[$runs/2])/2
                Write-Output "$($group.Name) codegen median $median ms"
            }
            return
        }
        Measure-VeloRebuild $studio 'studio' 8
    }

    $bins = @{}
    $sources = @{}
    foreach ($variant in 'aos','soa') {
        $path = Join-Path $inputDir "$variant.vl"
        $sources[$variant] = (Get-Content $path | Where-Object { $_ -ne '@soa' }) -join [Environment]::NewLine
        $bins[$variant] = Join-Path $work "$variant.exe"
        & $cli build $path -O3 --emit-ir --emit-asm -o $bins[$variant]
        if ($LASTEXITCODE) { throw "Build failed for $variant" }
    }
    if ($sources.aos -cne $sources.soa) { throw 'Mismatched layout workloads' }
    for ($i=1-$warmup; $i -le $runs; $i++) {
        $order = if ($i % 2) { 'aos','soa' } else { 'soa','aos' }
        foreach ($variant in $order) {
            $result = & $bins[$variant]
            if ($LASTEXITCODE -or $result.Count -ne 2 -or $result[0] -ne '224995498170' -or [long]$result[1] -le 0) { throw "Bad output for $variant $result" }
            if ($i -gt 0) {
                $rows.Add([pscustomobject]@{case=$variant; round=$i; ms=([long]$result[1] / 1e6)})
            }
        }
    }
    $rows | ConvertTo-Json | Set-Content -Encoding utf8 (Join-Path $work 'results.json')
    foreach ($group in ($rows | Group-Object case)) {
        $times = @($group.Group | Where-Object { $_.round -gt 0 } | Select-Object -ExpandProperty ms | Sort-Object)
        $median = ($times[$runs/2-1] + $times[$runs/2])/2
        Write-Output "$($group.Name) median $median ms, range $($times[0])..$($times[-1])"
    }
} finally {
    foreach ($key in $old.Keys) { [Environment]::SetEnvironmentVariable($key,$old[$key]) }
}
