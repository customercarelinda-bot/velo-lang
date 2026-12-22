# The standalone reproduction ZIP carries the original measurements but no website.
function Get-ArenaReleaseVersion {
    $version = $env:VELO_RELEASE_VERSION
    if ($null -eq $version) {
        $version = if (Test-Path -LiteralPath 'website/package.json') {
            (Get-Content -Raw -LiteralPath 'website/package.json' | ConvertFrom-Json).version
        } else {
            (Get-Content -Raw -LiteralPath 'benchmarks/v5_results.json' | ConvertFrom-Json).release
        }
    }
    if ($version -cnotmatch '\A5\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-rc\.(?:0|[1-9][0-9]*))?\z') {
        throw 'Expected a Velo 5.x release version, optionally followed by -rc.N'
    }
    $version
}
