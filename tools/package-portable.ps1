param(
    [string]$Version = "1.2.0"
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$releaseDir = Join-Path $root 'target\release'
$files = @('ScreenTime.exe', 'ScreenTimeDaemon.exe')
foreach ($name in $files) {
    $path = Join-Path $releaseDir $name
    if (-not (Test-Path $path)) {
        throw "未找到构建产物：$path（请先运行 cargo build --release --workspace）"
    }
}

$dist = Join-Path $root 'dist'
$stageRoot = Join-Path $dist 'portable-stage'
$stage = Join-Path $stageRoot 'ScreenTime'
if (Test-Path $stageRoot) { Remove-Item -Recurse -Force $stageRoot }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

foreach ($name in $files) {
    Copy-Item (Join-Path $releaseDir $name) (Join-Path $stage $name)
}
Copy-Item (Join-Path $root 'LICENSE') (Join-Path $stage 'LICENSE')

$zip = Join-Path $dist "ScreenTime_${Version}_x64-portable.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zipStream = [System.IO.File]::Open($zip, [System.IO.FileMode]::Create)
$archive = New-Object System.IO.Compression.ZipArchive($zipStream, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($name in @('ScreenTime.exe', 'ScreenTimeDaemon.exe', 'LICENSE')) {
        [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $archive,
            (Join-Path $stage $name),
            "ScreenTime/$name",
            [System.IO.Compression.CompressionLevel]::Optimal
        ) | Out-Null
    }
} finally {
    $archive.Dispose()
    $zipStream.Dispose()
}

# Verify layout: ScreenTime/ScreenTime.exe, ScreenTime/ScreenTimeDaemon.exe and ScreenTime/LICENSE
$archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
try {
    $entries = @($archive.Entries | ForEach-Object { $_.FullName })
    foreach ($required in @('ScreenTime/ScreenTime.exe', 'ScreenTime/ScreenTimeDaemon.exe', 'ScreenTime/LICENSE')) {
        if ($entries -notcontains $required) {
            throw "便携包缺少条目：$required（实际：$($entries -join ', ')）"
        }
    }
} finally {
    $archive.Dispose()
}

Remove-Item -Recurse -Force $stageRoot
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
Write-Host "便携包已生成：$zip"
Write-Host "SHA256: $hash"
