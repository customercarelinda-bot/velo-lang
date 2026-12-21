#requires -Version 7.3
# Run from the Velo repository on Windows. The Web checks use scripts/test-game-web.mjs.
param(
    [string]$Velo = 'target/release/velo.exe',
    [string]$Out = 'dist/defender',
    [switch]$SkipBuild,
    [switch]$SkipWeb,
    [switch]$Benchmark
)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $game = 'examples/games/velo_defender_5'
    $desktop = Join-Path $Out 'desktop'
    $web = Join-Path $Out 'VeloDefender.zip'
    if (!$SkipBuild) {
        $compiler = (Get-Command $Velo -CommandType Application).Source
        Push-Location $game
        try {
            & $compiler run tools/atlas.vl
            if ($LASTEXITCODE) { throw 'Atlas build failed' }
        } finally { Pop-Location }
        & $compiler bundle $game --preset desktop -o $desktop
        if ($LASTEXITCODE) { throw 'Desktop bundle failed' }
        & $compiler bundle $game --preset itch-web -o $web
        if ($LASTEXITCODE) { throw 'Web bundle failed' }
    }
    $scratch = Join-Path $PWD ('target/defender-' + [guid]::NewGuid().ToString('N'))
    $folder = New-Item -ItemType Directory -Path "$scratch/desktop" -Force
    $exe = Join-Path $folder.FullName 'VeloDefender.exe'
    Copy-Item -LiteralPath "$desktop/VeloDefender.exe" -Destination $exe
    Write-Host "Artifacts and frame traces at $scratch"

    function Invoke-DefenderCheck([string]$Mode, [switch]$Windowed) {
        $info = [System.Diagnostics.ProcessStartInfo]::new($exe)
        $info.WorkingDirectory = $folder.FullName
        $info.UseShellExecute = $false
        $info.CreateNoWindow = $true
        $info.RedirectStandardOutput = $true
        $info.RedirectStandardError = $true
        $info.Environment['VELO_DEFENDER_TEST'] = $Mode
        $info.Environment['VELO_SAVE_DIR'] = Join-Path $scratch 'save'
        $info.Environment['VELOPLAY_HEADLESS'] = if ($Windowed) { '0' } else { '1' }
        if (!$Windowed) { $info.Environment['VELOPLAY_AUDIO'] = 'silent' }
        foreach ($key in 'VELOPLAY_RECORD','VELOPLAY_REPLAY','VELOPLAY_MAX_FRAMES') {
            [void]$info.Environment.Remove($key)
        }
        $p = [System.Diagnostics.Process]::Start($info)
        try {
            $stdout = $p.StandardOutput.ReadToEndAsync()
            $stderr = $p.StandardError.ReadToEndAsync()
            if (!$p.WaitForExit(120000)) {
                $p.Kill($true)
                throw "$Mode timed out"
            }
            $stdout.Result | Set-Content "$scratch/$Mode.log"
            $stderr.Result | Set-Content "$scratch/$Mode.err"
            if ($p.ExitCode -or (Test-Path "$folder/crash_report.log")) {
                throw "$Mode failed ($($p.ExitCode)) $($stderr.Result)"
            }
            return $stdout.Result.Trim()
        } finally { $p.Dispose() }
    }

    $wins = Invoke-DefenderCheck campaign
    $wins
    foreach ($level in 0..2) {
        if ($wins -notmatch "(?m)^level $level result 1 waves $($level+5) life [1-9]\d* score [1-9]\d* kills [1-9]\d*") {
            throw "Level $level did not finish as expected"
        }
    }
    $save = Invoke-DefenderCheck verify
    $save
    if ($save -notmatch '(?m)^save 3 200 \d+ \d+ \d+') { throw 'Failed to restore the campaign' }
    $loss = Invoke-DefenderCheck lose
    $loss
    if ($loss -notmatch '(?m)^level 0 result -1 ') { throw 'An undefended base should fall' }

    if ($Benchmark) {
        $trace = Invoke-DefenderCheck paced -Windowed
        $samples = @(
            foreach ($line in ($trace -split '\r?\n')) {
                if ($line -match '^timing (\d+) (\d+) (\d+) (\d+) (\d+) (\d+)$') {
                    [pscustomobject]@{
                        frame = [int]$Matches[1]
                        presentMs = [long]$Matches[2] / 1e6
                        bullets = [int]$Matches[3]
                        particles = [int]$Matches[4]
                        workMs = [long]$Matches[5] / 1e6
                        gapMs = [long]$Matches[6] / 1e6
                    }
                }
            }
        )
        $samples | Export-Csv "$scratch/frames.csv"
        if ($samples.Count -ne 1200) { throw "Expected 1,200 frame samples, got $($samples.Count)" }
        for ($i=0; $i -lt $samples.Count; $i++) {
            $s = $samples[$i]
            if ($s.frame -ne 121 + $i -or $s.bullets -ne 256 -or $s.particles -lt 1024 -or $s.gapMs -le 0) {
                throw "Invalid load or sample on frame $($s.frame)"
            }
        }
        $gaps = $samples.gapMs | Sort-Object
        $index = [Math]::Ceiling($samples.Count * 0.99) - 1
        $stats = [ordered]@{
            frames = $samples.Count
            fps = 1000 / ($gaps | Measure-Object -Average).Average
            p99IntervalMs = $gaps[$index]
            maxIntervalMs = $gaps[-1]
            p99WorkMs = ($samples.workMs | Sort-Object)[$index]
            p99ThroughPresentMs = ($samples.presentMs | Sort-Object)[$index]
            over25ms = @($gaps | Where-Object { $_ -gt 25 }).Count
            minParticles = ($samples.particles | Measure-Object -Minimum).Minimum
            maxParticles = ($samples.particles | Measure-Object -Maximum).Maximum
        }
        $stats | ConvertTo-Json | Tee-Object "$scratch/frames.json"
        if ($stats.fps -lt 59 -or $stats.p99IntervalMs -gt 18 -or $stats.maxIntervalMs -gt 50) {
            throw 'Check display refresh rate and investigate frame stalls in frames.csv'
        }
    }
    if (!$SkipWeb) {
        $unpacked = Join-Path $scratch 'web'
        Expand-Archive -LiteralPath $web -DestinationPath $unpacked
        $expected = 'assets.vpak','game.wasm','index.html','velo_play.js','velo_play_bg.wasm'
        if (Compare-Object $expected (Get-ChildItem -LiteralPath $unpacked -Force).Name -CaseSensitive) {
            throw 'Unexpected web package contents'
        }
        $webArgs = 'scripts/test-game-web.mjs', $unpacked, '--defender', '--size=1280x720'
        & node @webArgs
        if ($LASTEXITCODE) { throw 'Desktop browser checks failed' }
        & node @webArgs --gl --mobile
        if ($LASTEXITCODE) { throw 'Touch screen checks failed' }
    }
} finally { Pop-Location }
