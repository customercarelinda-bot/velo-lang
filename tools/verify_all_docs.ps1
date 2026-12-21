#requires -Version 7.3
# Execute only trusted documentation. Each block runs as a real Velo program.
$ErrorActionPreference = 'Stop'
$oldHome, $oldRustup, $oldPath = $env:CARGO_HOME, $env:RUSTUP_HOME, $env:PATH
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    if (Test-Path -LiteralPath '.tools/cargo/bin/cargo.exe') {
        $env:CARGO_HOME = Join-Path $PWD '.tools/cargo'
        $env:RUSTUP_HOME = Join-Path $PWD '.tools/rustup'
        $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
    }
    if (!$env:VELO_BIN) {
        cargo build --release --locked -p velo-cli -p velo-rt -p velo-lsp -p velo-dap
        if ($LASTEXITCODE) { throw 'Release compiler build failed.' }
    }
    cargo run --locked -p velo-doc --example verify_all_docs
    if ($LASTEXITCODE) { throw 'Documentation verification failed.' }
} finally {
    $env:CARGO_HOME, $env:RUSTUP_HOME, $env:PATH = $oldHome, $oldRustup, $oldPath
    Pop-Location
}
