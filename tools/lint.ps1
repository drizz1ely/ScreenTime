$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$failed = $false

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host 'cargo not found; skipped'
    exit 0
}

Write-Host '=== rustfmt (check) ==='
cargo fmt --all --check
if ($LASTEXITCODE -ne 0) { Write-Host 'rustfmt differs (non-blocking locally); run cargo fmt --all to format.' }

Write-Host '=== clippy ==='
cargo clippy --workspace --all-targets
if ($LASTEXITCODE -ne 0) { Write-Host 'clippy reported issues (non-blocking locally).' }

if ($failed) { exit 1 }
