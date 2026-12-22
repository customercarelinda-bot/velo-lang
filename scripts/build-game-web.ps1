# Build the reusable browser host. Velo projects do not need Rust at export time.
$ErrorActionPreference = 'Stop'
$old = @{}
foreach ($key in 'PATH','CARGO_HOME','RUSTUP_HOME','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS') {
    $old[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
}
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    if ((Test-Path .tools/cargo/bin/cargo.exe) -and (Test-Path .tools/cargo/bin/wasm-bindgen.exe)) {
        $env:CARGO_HOME = Join-Path $PWD '.tools/cargo'
        $env:RUSTUP_HOME = Join-Path $PWD '.tools/rustup'
        $env:Path = "$env:CARGO_HOME\bin;$env:Path"
    }
    . (Join-Path $PWD 'apps/velo-studio/scripts/release-paths.ps1')
    # A cached CLI and its wasm-bindgen crate must speak the same wire format.
    $bindgenEntries = [regex]::Matches((Get-Content Cargo.lock -Raw), '(?m)^name = "wasm-bindgen"\r?\nversion = "([^"]+)"')
    if ($bindgenEntries.Count -ne 1) { throw 'Expected exactly one wasm-bindgen version in Cargo.lock.' }
    $version = $bindgenEntries[0].Groups[1].Value
    $cli = Get-Command wasm-bindgen -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (!$cli -or (& $cli.Source --version) -cne "wasm-bindgen $version") {
        throw "Install the matching CLI with cargo install wasm-bindgen-cli --locked --version $version"
    }
    $env:RUSTFLAGS = $null
    $env:CARGO_ENCODED_RUSTFLAGS = Get-VeloReleaseFlags $PWD.Path
    cargo build --locked --target-dir target/web-build -p velo-game --target wasm32-unknown-unknown --example velo_play --release
    if ($LASTEXITCODE) { throw 'Build failed. Check rustup target add wasm32-unknown-unknown.' }
    & $cli.Source --target web --no-typescript --out-dir target/web-runtime target/web-build/wasm32-unknown-unknown/release/examples/velo_play.wasm
    if ($LASTEXITCODE) { throw "wasm-bindgen $version failed to generate the Web runtime." }
    Test-VeloReleasePaths $PWD.Path @('target/web-runtime/velo_play.js', 'target/web-runtime/velo_play_bg.wasm')
} finally {
    foreach ($key in $old.Keys) {
        if ($null -eq $old[$key]) {
            Remove-Item -LiteralPath "Env:$key" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($key, $old[$key], 'Process')
        }
    }
    Pop-Location
}
