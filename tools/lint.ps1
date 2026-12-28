$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
$failed = $false

Write-Host '=== JS syntax ==='
if (Get-Command node -ErrorAction SilentlyContinue) {
    node --check (Join-Path $root 'ui\app.js')
    if ($LASTEXITCODE -ne 0) { $failed = $true }
} else {
    Write-Host 'node not found; skipped'
}

Write-Host '=== rustfmt (check) ==='
if (Get-Command cargo -ErrorAction SilentlyContinue) {
    cargo fmt --manifest-path (Join-Path $root 'src-tauri\Cargo.toml') --check
    if ($LASTEXITCODE -ne 0) { Write-Host 'rustfmt differs (non-blocking locally); run cargo fmt to format.' }
} else {
    Write-Host 'cargo not found; skipped'
}

Write-Host '=== clippy ==='
if (Get-Command cargo -ErrorAction SilentlyContinue) {
    cargo clippy --manifest-path (Join-Path $root 'src-tauri\Cargo.toml') --all-targets
    if ($LASTEXITCODE -ne 0) { Write-Host 'clippy reported issues (non-blocking locally).' }
}

if ($failed) { exit 1 }
