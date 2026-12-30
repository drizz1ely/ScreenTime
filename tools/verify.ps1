$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$OutputEncoding = [Text.Encoding]::UTF8
$desk = [Environment]::GetFolderPath('Desktop')
$startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'

Write-Host '=== 1. 进程 ==='
$procs = @(Get-CimInstance Win32_Process -Filter "Name='ScreenTime.exe'")
if ($procs.Count -gt 0) {
    $procs | Select-Object ProcessId, ExecutablePath, CommandLine | Format-List
} else {
    Write-Host 'ScreenTime.exe: 0'
}
$wv = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" |
    Where-Object { $_.CommandLine -match 'com\.liyi\.screentime' })
if ($wv.Count -gt 0) { $wv | Select-Object ProcessId, CommandLine | Format-List } else { Write-Host 'ScreenTime WebView2 子进程: 0' }
Write-Host ('Marvis 进程数: ' + @(Get-Process | Where-Object { $_.ProcessName -like 'Marvis*' }).Count)

Write-Host '=== 2. 端口监听 ==='
$pids = @($procs | Select-Object -ExpandProperty ProcessId)
$listens = @()
if ($pids.Count -gt 0) {
    $listens = Get-NetTCPConnection -State Listen | Where-Object { $pids -contains $_.OwningProcess }
}
if ($listens) { $listens | Format-Table -AutoSize } else { Write-Host 'ScreenTime 监听端口: 0' }
$p9222 = @(Get-NetTCPConnection -State Listen -LocalPort 9222)
if ($p9222) { Write-Host '警告: 9222 端口仍在监听'; $p9222 | Format-Table -AutoSize } else { Write-Host '9222 端口: 未监听' }

Write-Host '=== 3. 桌面快捷方式 ==='
foreach ($n in @('ScreenTime.lnk', '屏幕使用时间.lnk', '屏幕使用时间面板.lnk')) {
    $p = Join-Path $desk $n
    if (Test-Path $p) {
        $ws = New-Object -ComObject WScript.Shell
        $lnk = $ws.CreateShortcut($p)
        Write-Host ("残留: {0} -> {1} {2}" -f $n, $lnk.TargetPath, $lnk.Arguments)
    } else {
        Write-Host "$n : 不存在"
    }
}

Write-Host '=== 4. 开始菜单 ==='
$smHits = @(Get-ChildItem $startMenu -Recurse -Filter '*.lnk' | Where-Object { $_.Name -match '屏幕使用时间|ScreenTime' })
if ($smHits.Count -gt 0) { $smHits | Select-Object FullName } else { Write-Host '开始菜单项: 0' }

Write-Host '=== 5. 自启项 ==='
$keys = @(
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run',
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run',
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
)
$hit = @()
foreach ($k in $keys) {
    $props = Get-ItemProperty -Path $k
    foreach ($name in @($props.PSObject.Properties.Name)) {
        if ($name -notmatch '^PS') {
            $val = $props.$name
            if ("$name $val" -match 'ScreenTime|屏幕使用时间') { $hit += "$k :: $name = $val" }
        }
    }
}
if ($hit) { $hit } else { Write-Host '自启项: 0' }

Write-Host '=== 6. 数据目录 ==='
$dataRoot = Join-Path $env:LOCALAPPDATA 'ScreenTimeData'
$pointer = $null
if (Test-Path 'HKCU:\Software\ScreenTime') {
    $reg = Get-ItemProperty -Path 'HKCU:\Software\ScreenTime' -ErrorAction SilentlyContinue
    if ($reg -and $reg.DataDir) {
        $pointer = [string]$reg.DataDir
        Write-Host "数据目录指针 DataDir: $pointer"
    } else {
        Write-Host '数据目录指针 DataDir: 不存在'
    }
    Write-Host '注册表键 HKCU:\Software\ScreenTime: 存在'
} else {
    Write-Host '数据目录指针 DataDir: 不存在'
    Write-Host '注册表键 HKCU:\Software\ScreenTime: 不存在'
}
$paths = @($dataRoot)
if ($pointer -and $pointer -notin $paths) { $paths = @($pointer) + $paths }
$paths += @(
    (Join-Path $env:LOCALAPPDATA 'com.liyi.screentime'),
    (Join-Path $env:APPDATA 'com.liyi.screentime')
)
foreach ($d in $paths) {
    if (Test-Path $d) {
        Write-Host "残留: $d"
        Get-ChildItem $d -Recurse | Select-Object FullName, Length | Format-Table -AutoSize
    } else {
        Write-Host "$d : 不存在"
    }
}
$tmpHits = @(Get-ChildItem $env:TEMP -Filter 'screentime_uninstall_*.cmd')
if ($tmpHits.Count -gt 0) { $tmpHits | Select-Object FullName } else { Write-Host '临时清理脚本: 0' }

Write-Host '=== 7. 卸载项 ==='
$uninstallKeys = @(
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
)
$found = @()
foreach ($k in $uninstallKeys) {
    Get-ItemProperty -Path $k | Where-Object { $_.DisplayName -match '屏幕使用时间|ScreenTime' } | ForEach-Object {
        $found += "$($_.PSPath) => $($_.DisplayName) $($_.DisplayVersion)"
    }
}
if ($found) { $found } else { Write-Host '卸载项: 0' }

Write-Host '=== 8. 安装目录 ==='
$installDirs = @(
    (Join-Path $env:LOCALAPPDATA 'ScreenTime'),
    (Join-Path $env:LOCALAPPDATA '屏幕使用时间'),
    (Join-Path $env:LOCALAPPDATA 'Programs\屏幕使用时间'),
    (Join-Path $env:LOCALAPPDATA 'Programs\ScreenTime'),
    'D:\Program Files\ScreenTime',
    'D:\Apps\ScreenTime'
)
foreach ($inst in $installDirs) {
    if (Test-Path $inst) { Write-Host "残留: $inst" } else { Write-Host "$inst : 不存在" }
}

Write-Host '=== 9. schema / 备份目录 ==='
$dbPath = Join-Path $dataRoot 'screentime.db'
if (-not (Test-Path $dbPath) -and $pointer) {
    $dbPath = Join-Path $pointer 'screentime.db'
}
if (Test-Path $dbPath) {
    Write-Host "数据库: $dbPath"
    if (Get-Command python -ErrorAction SilentlyContinue) {
        python -c 'import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); print("user_version:", c.execute("PRAGMA user_version").fetchone()[0]); print("tables:", ",".join(r[0] for r in c.execute("select name from sqlite_master where type=''table'' order by name")))' $dbPath
    } else {
        Write-Host 'python 不可用，跳过 schema 检查'
    }
} else {
    Write-Host 'screentime.db: 不存在'
}
$backupsDir = Join-Path (Split-Path -Parent $dbPath) 'backups'
if (Test-Path $backupsDir) {
    Get-ChildItem $backupsDir | Select-Object Name, Length | Format-Table -AutoSize
} else {
    Write-Host 'backups: 不存在'
}

Write-Host '=== 10. 通知 AUMID ==='
$aumidKey = 'HKCU:\Software\Classes\AppUserModelId\com.liyi.screentime'
if (Test-Path $aumidKey) {
    Write-Host "残留: $aumidKey"
    Get-ItemProperty -Path $aumidKey | Format-List
} else {
    Write-Host "$aumidKey : 不存在"
}
