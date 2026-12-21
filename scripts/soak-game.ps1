# Run only this test binary. Keep Cargo, compilation and measurement out of
# frame timings, and identify the game process by its PID, never by a name.
param(
    [ValidateSet('desktop', 'cpu')]
    [string]$Mode = 'desktop'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    if (Test-Path -LiteralPath '.tools/cargo/bin/cargo.exe') {
        $env:CARGO_HOME = Join-Path $root '.tools/cargo'
        $env:RUSTUP_HOME = Join-Path $root '.tools/rustup'
        $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
    }
    $binary = cargo test -p velo-game --release --lib --no-run --message-format=json |
        ForEach-Object { ConvertFrom-Json -InputObject $_ } |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'velo_game' -and $_.executable } |
        Select-Object -ExpandProperty executable
    if ($LASTEXITCODE -ne 0 -or !$binary) { throw 'Failed to build the VeloPlay soak test.' }
    $config = [System.Diagnostics.ProcessStartInfo]::new()
    $config.FileName = $binary
    $config.WorkingDirectory = $root
    $config.Arguments = '--exact window::renderer::tests::soak::resource_lifecycle --nocapture --test-threads=1'
    $config.UseShellExecute = $false
    $config.CreateNoWindow = $true
    $config.RedirectStandardOutput = $true
    $config.RedirectStandardInput = $true
    $config.EnvironmentVariables['VELOPLAY_SOAK'] = $Mode
    $config.EnvironmentVariables['VELOPLAY_SOAK_SYNC'] = '1'
    $report = Join-Path $root "target/soak-$Mode-$([guid]::NewGuid().ToString('N')).csv"
    $header = 'frame,p99_ns,max_ns,gpu_sheets,texture_bytes,gpu_allocated_bytes,scenes,unloaded,resized,minimized,restored,rust_live_bytes,rss_bytes,private_bytes,gpu_dedicated_bytes,gpu_shared_bytes'
    Set-Content -LiteralPath $report -Value $header -Encoding ascii
    Write-Output $report
    Write-Output $header
    $process = [System.Diagnostics.Process]::Start($config)
    $expected = 10000
    try {
        while ($null -ne ($line = $process.StandardOutput.ReadLine())) {
            if ($line -match 'SOAK,([0-9]+),(.+)$') {
                if ([int]$Matches[1] -ne $expected) { throw "Expected frame $expected" }
                $process.Refresh()
                $sample = "$expected,$($Matches[2]),$($process.WorkingSet64),$($process.PrivateMemorySize64)"
                $dedicated = 'NA'
                $shared = 'NA'
                if ($Mode -eq 'desktop' -and $env:OS -eq 'Windows_NT') {
                    try {
                        $gpu = Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Filter "Name LIKE 'pid_$($process.Id)_%'" |
                            Where-Object { $_.Name.StartsWith("pid_$($process.Id)_") }
                        if ($gpu) {
                            $dedicated = ($gpu | Measure-Object -Property DedicatedUsage -Sum).Sum
                            $shared = ($gpu | Measure-Object -Property SharedUsage -Sum).Sum
                        }
                    } catch {
                        Write-Warning "GPU counters unavailable: $_"
                    }
                }
                $sample = "$sample,$dedicated,$shared"
                $process.StandardInput.WriteLine('continue')
                Add-Content -LiteralPath $report -Value $sample -Encoding ascii
                Write-Output $sample
                $expected += 10000
            } else {
                Write-Output $line
            }
        }
        $process.WaitForExit()
        if ($process.ExitCode -ne 0 -or $expected -ne 110000) { throw 'Incomplete or failed soak.' }
    } finally {
        $process.StandardInput.Close()
        $process.Dispose()
    }
} finally {
    Pop-Location
}
