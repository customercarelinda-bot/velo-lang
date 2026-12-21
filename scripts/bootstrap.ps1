#requires -Version 7.3
[CmdletBinding()]
param(
    [switch]$Differential,
    [switch]$AllowPartialIR,
    # Backwards compatible. Fixed-point checking is now unconditional.
    [switch]$FixedPoint
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'Running the three PE32+ stages requires Windows x64.'
}

function Invoke-VeloStep([string]$Tool, [string[]]$Arguments) {
    Write-Host "$Tool $($Arguments -join ' ')"
    & $Tool @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Exit $LASTEXITCODE from $Tool $($Arguments -join ' ')"
    }
}

function Build-VeloStage([string]$Compiler, [int]$Number) {
    $dir = [IO.Directory]::CreateDirectory("$root/dist/stage$Number").FullName
    $dest = Join-Path $dir 'velo_self.exe'
    $temp = Join-Path $work "stage$Number.exe"
    Invoke-VeloStep $Compiler @('build', $project, '--no-pch', '-O3', '-o', $temp) | Out-Host
    if (!(Test-Path -LiteralPath $temp -PathType Leaf)) { throw "Missing stage $Number" }
    # A stale executable can never satisfy a build or a comparison.
    [IO.File]::Move($temp, $dest, $true)
    return $dest
}

$root = Split-Path -Parent $PSScriptRoot
$project = Join-Path $root 'compiler/velo_self'
$run = [guid]::NewGuid().ToString('N')
Push-Location -LiteralPath $root
try {
    $work = [IO.Directory]::CreateDirectory("$root/target/stage26/$run").FullName
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw 'Missing Cargo metadata' }
    Invoke-VeloStep cargo @('build','--release','--locked','-p','velo-rt','-p','velo-cli','-p','velo-lsp','-p','velo-dap')
    $hostCompiler = Join-Path $metadata.target_directory 'release/velo.exe'
    $stage1 = Build-VeloStage $hostCompiler 1
    $verifier = Join-Path $work 'verify.exe'
    Invoke-VeloStep $hostCompiler @('build','tools/bootstrap.vl','-O3','-o',$verifier)
    Invoke-VeloStep $hostCompiler @('test',$project)

    # Only the two explicit compiler paths and Windows system DLLs are needed.
    $savedPath = $env:PATH
    try {
        $env:PATH = "$env:SystemRoot\System32"
        $stage2 = Build-VeloStage $stage1 2
        $stage3 = Build-VeloStage $stage2 3
        $digest = Invoke-VeloStep $verifier @($stage2, $stage3)
        foreach ($stage in $stage2,$stage3) {
            $actual = (Get-FileHash -LiteralPath $stage -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($digest -cne $actual) { throw "Independent SHA-256 disagreement for $stage" }
        }
        Write-Host "Stage 2 = Stage 3   SHA-256 $digest"
        $expected = [ordered]@{
            'stage26/hld' = "84022`n11292840096"
            'stage26/matrix' = "240669`n88500687"
            'stage20/graph' = '42'
            'stage20/ast' = '42'
            'stage6/fibonacci' = "0`n1`n6765"
            'stage6/sort' = "-2`n0`n3`n5`n5`n9"
            'stage25/pipeline' = '42'
        }
        foreach ($case in $expected.Keys) {
            $exe = Join-Path $work ($case.Replace('/','-') + '.exe')
            Invoke-VeloStep $stage2 @('build', "examples/$case.vl", '-O3', '-o', $exe)
            $result = (Invoke-VeloStep $exe @()) -join "`n"
            if ($result -cne $expected[$case]) { throw "$case produced '$result'" }
            Write-Host "PASS $case  $($result.Replace("`n", ', '))"
        }
        # A fresh source in a path with spaces must change the emitted code.
        $inputPath = Join-Path $work 'source change.vl'
        $lastDigest = ''
        foreach ($number in 37,59) {
            "fn main():`n    print($number + 2)" | Set-Content -LiteralPath $inputPath -Encoding utf8NoBOM
            $probe = Join-Path $work "probe-$number.exe"
            Invoke-VeloStep $stage2 @('build',$inputPath,'-O3','-o',$probe)
            $probeHash = (Get-FileHash -LiteralPath $probe).Hash
            if ($probeHash -eq $lastDigest -or (Invoke-VeloStep $probe @()) -cne [string]($number+2)) {
                throw 'A source edit did not change the generated program as expected'
            }
            $lastDigest = $probeHash
        }
    } finally {
        $env:PATH = $savedPath
    }
    "$digest  velo_self.exe" | Set-Content -LiteralPath "$root/dist/stage2/velo_self.exe.sha256" -Encoding ascii
    if ($Differential -or $AllowPartialIR) {
        $report = Join-Path $root 'target/stage26/differential.tsv'
        $arguments = @('run','--release','--locked','-p','velo-cli','--example','differential','--',$stage1,"--report=$report")
        if ($AllowPartialIR) { $arguments += '--allow-partial-ir' }
        Invoke-VeloStep cargo $arguments
    }
} finally {
    Pop-Location
}
