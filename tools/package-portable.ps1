param(
    [string]$Version = "1.0.2"
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'src-tauri\target\release\ScreenTime.exe'
if (-not (Test-Path $exe)) {
    throw "未找到构建产物：$exe（请先运行 npx tauri build 或 cargo build --release）"
}

$dist = Join-Path $root 'dist'
$stageRoot = Join-Path $dist 'portable-stage'
$stage = Join-Path $stageRoot 'ScreenTime'
if (Test-Path $stageRoot) { Remove-Item -Recurse -Force $stageRoot }
New-Item -ItemType Directory -Force -Path $stage | Out-Null

Copy-Item $exe (Join-Path $stage 'ScreenTime.exe')
Copy-Item (Join-Path $root 'README.md') (Join-Path $stage 'README.md')
Copy-Item (Join-Path $root 'LICENSE') (Join-Path $stage 'LICENSE')

$zip = Join-Path $dist "ScreenTime_${Version}_x64-portable.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zipStream = [System.IO.File]::Open($zip, [System.IO.FileMode]::Create)
$archive = New-Object System.IO.Compression.ZipArchive($zipStream, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($name in @('ScreenTime.exe', 'README.md', 'LICENSE')) {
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

# Verify layout: ScreenTime/ScreenTime.exe, README.md, LICENSE
$archive = [System.IO.Compression.ZipFile]::OpenRead($zip)
try {
    $entries = @($archive.Entries | ForEach-Object { $_.FullName })
    foreach ($required in @('ScreenTime/ScreenTime.exe', 'ScreenTime/README.md', 'ScreenTime/LICENSE')) {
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
