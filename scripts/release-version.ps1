# Version strings enter file names, paths and release URLs. Validate before any writes.
function Get-VeloReleaseVersion {
    $version = $env:VELO_RELEASE_VERSION ?? '5.0.0'
    $numeric = '(?:0|[1-9][0-9]*)'
    if ($version -cnotmatch "\A5\.$numeric\.$numeric(?:-rc\.$numeric)?\z") {
        throw 'Expected VELO_RELEASE_VERSION to be 5.x.y or 5.x.y-rc.N without a leading v or leading zeroes.'
    }
    return $version
}
