# Build the reusable browser host. Velo projects do not need Rust at export time.
$ErrorActionPreference = 'Stop'
$oldFlags, $oldEncoded = $env:RUSTFLAGS, $env:CARGO_ENCODED_RUSTFLAGS
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    if (Test-Path .tools/cargo/bin/wasm-bindgen.exe) {
        $env:CARGO_HOME = Join-Path $PWD '.tools/cargo'
        $env:RUSTUP_HOME = Join-Path $PWD '.tools/rustup'
        $env:Path = "$env:CARGO_HOME\bin;$env:Path"
    }
    . (Join-Path $PWD 'apps/velo-studio/scripts/release-paths.ps1')
    $env:RUSTFLAGS = $null
    $env:CARGO_ENCODED_RUSTFLAGS = Get-VeloReleaseFlags $PWD.Path
    cargo build --locked --target-dir target/web-build -p velo-game --target wasm32-unknown-unknown --example velo_play --release
    if ($LASTEXITCODE) { throw 'Build failed. Check rustup target add wasm32-unknown-unknown.' }
    wasm-bindgen --target web --no-typescript --out-dir target/web-runtime target/web-build/wasm32-unknown-unknown/release/examples/velo_play.wasm
    if ($LASTEXITCODE) { throw 'Check cargo install wasm-bindgen-cli --version 0.2.130 --locked' }
    Test-VeloReleasePaths $PWD.Path @('target/web-runtime/velo_play.js', 'target/web-runtime/velo_play_bg.wasm')
} finally {
    $env:RUSTFLAGS, $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags, $oldEncoded
    Pop-Location
}
