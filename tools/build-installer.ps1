param(
    [string]$Version = "1.2.0"
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$makensis = Get-Command makensis -ErrorAction SilentlyContinue
if (-not $makensis) {
    $candidates = @(
        'C:\Program Files (x86)\NSIS\makensis.exe',
        'C:\Program Files\NSIS\makensis.exe'
    )
    $found = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $found) {
        throw 'makensis not found. Install NSIS first.'
    }
    $makensisPath = $found
} else {
    $makensisPath = $makensis.Source
}

New-Item -ItemType Directory -Force -Path (Join-Path $root 'dist') | Out-Null
Push-Location (Join-Path $root 'installer')
try {
    & $makensisPath "/DVERSION=$Version" 'ScreenTime.nsi'
    if ($LASTEXITCODE -ne 0) { throw "makensis failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

$out = Join-Path $root "dist\ScreenTime_${Version}_x64-setup.exe"
if (-not (Test-Path $out)) { throw "Installer not produced: $out" }
$hash = (Get-FileHash $out -Algorithm SHA256).Hash.ToLower()
Write-Host "Installer: $out"
Write-Host "SHA256: $hash"
