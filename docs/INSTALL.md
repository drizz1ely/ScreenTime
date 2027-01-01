# ScreenTime 安装、卸载与便携版

> 适用当前分支（`feat/slint-ui`）：两个可执行文件 `ScreenTime.exe`（面板）与 `ScreenTimeDaemon.exe`（常驻后台）。

## 1. 构建产物

```powershell
cargo build --release --workspace
```

生成：

- `target\release\ScreenTime.exe`
- `target\release\ScreenTimeDaemon.exe`

两个文件必须位于同一目录（面板会自动拉起同目录 daemon，托盘会打开同目录面板）。

## 2. 安装包（NSIS）

- 脚本：`installer/ScreenTime.nsi`（独立脚本，不依赖 Tauri）。
- 构建：安装 NSIS 后执行 `powershell -ExecutionPolicy Bypass -File tools\build-installer.ps1 -Version 1.2.0`（会创建 `dist\` 并调用 `makensis`），输出 `dist\ScreenTime_1.2.0_x64-setup.exe`。也可在 `installer\` 目录直接执行 `makensis /DVERSION=1.2.0 ScreenTime.nsi`（需先存在 `dist\`）。可通过 `/DSRCDIR=...`、`/DOUTDIR=...` 覆盖输入输出目录。
- currentUser 安装，默认 `%LOCALAPPDATA%\ScreenTime`，安装向导可改目录；安装 `ScreenTime.exe`、`ScreenTimeDaemon.exe`、`LICENSE`、`uninstall.exe`。
- 许可页显示根 `LICENSE`（GPL-3.0-only）。
- 开始菜单创建中文「屏幕使用时间」快捷方式；桌面快捷方式名称固定为「屏幕使用时间.lnk」：
  - 交互安装：完成页「创建桌面快捷方式」默认不勾选；勾选时调用 `ScreenTimeDaemon.exe --install-shortcuts` 创建中文快捷方式并清掉英文 `ScreenTime.lnk` / 旧「屏幕使用时间面板.lnk」。
  - 静默安装：未传 `/NS` 且非 `/UPDATE` 时创建中文快捷方式；`/NS` 跳过快捷方式；`/UPDATE` 保留既有快捷方式与数据。
- 卸载：
  - 默认保留当前数据根（默认或自定义 `DataDir` 指针）与 AUMID 以外不主动删用户数据；勾选卸载页「删除应用程序数据」或传 `/DELETEAPPDATA` 时先弹出不可恢复警告（静默跳过提示），经 `ScreenTimeDaemon.exe --uninstall-cleanup` 删除快捷方式、自启、AUMID、数据根与指针；未勾选时调用 `--uninstall-cleanup --keep-data`。
  - 卸载器随后兜底清理三个桌面快捷方式名、AUMID、DataDir 指向的自定义目录与默认目录、卸载注册表项、开始菜单目录与安装目录（含 `LICENSE`、`uninstall.exe`），并刷新 shell 图标缓存。
- 说明：本机未安装 NSIS 时无法在本机构建安装包，需在具备 NSIS 的环境或 CI 验证；脚本行为按旧 `installer.nsh` 基线移植。

## 3. 便携版

```powershell
powershell -ExecutionPolicy Bypass -File tools\package-portable.ps1 -Version 1.2.0
```

生成 `dist\ScreenTime_1.2.0_x64-portable.zip`，显式包含：

- `ScreenTime/ScreenTime.exe`
- `ScreenTime/ScreenTimeDaemon.exe`
- `ScreenTime/LICENSE`

解压后运行 `ScreenTime.ScreenTime.exe` 即可（会按需拉起 `ScreenTimeDaemon.exe`）。便携版与安装版共用数据目录与指针；不自动开启开机自启。

## 4. 卸载残留验证

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\verify.ps1
```

只读检查本机真实路径：进程（`ScreenTime.exe` / `ScreenTimeDaemon.exe`）、桌面/开始菜单快捷方式、自启项、`HKCU\Software\ScreenTime\DataDir` 指针及自定义数据根、默认数据根、旧 WebView2 缓存目录、临时清理脚本、卸载项、安装目录、AUMID 注册表项。勾选删除数据卸载后应全部为 0；未勾选时指针与数据根保留属预期。

## 5. 命令行参数

- `ScreenTimeDaemon.exe --autostart`：静默启动后台（无额外 UI）。
- `ScreenTimeDaemon.exe --install-shortcuts`：创建中文桌面快捷方式并退出（目标固定为同目录 `ScreenTime.exe`）。
- `ScreenTimeDaemon.exe --uninstall-cleanup [--keep-data]`：停止运行中的 daemon/UI 并执行卸载清理；`--keep-data` 保留数据根、`DataDir` 指针与图标/日志目录。非开发隔离模式同时删除 AUMID。
- `ScreenTimeDaemon.exe --restart-after <pid>`：内部用于恢复备份后的自重启。
- `ScreenTime.exe --export [目录]`：无头导出到指定目录（默认文档目录下导出目录）。
- `ScreenTime.exe --snapshot <png> [--snapshot-view panel|settings|settings:<section>]`：调试用，加载后保存窗口截图并退出（仅截图模式）。
