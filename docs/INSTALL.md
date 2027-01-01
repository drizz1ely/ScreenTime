# ScreenTime 安装与卸载

> 用途：描述 NSIS 安装、快捷方式、卸载清理与便携版的当前实现。  
> 相关文档：卸载后的验证步骤见 [TESTING.md](TESTING.md)；数据目录与迁移见 [DATA.md](DATA.md)；启动与自启行为见 [ARCHITECTURE.md](ARCHITECTURE.md)。

## 1. 安装与卸载


### 1.1 NSIS 配置

- `installMode: currentUser`
- 默认安装目录：`%LOCALAPPDATA%\ScreenTime`
- 安装向导包含「选择安装位置」页，可改到其他盘
- 支持静默安装 `/S`，可用 `/D=<path>` 指定目录
- 安装包名：`ScreenTime_<version>_x64-setup.exe`
- 「设置 → 应用」显示 `ScreenTime`
- 开始菜单显示 `ScreenTime`
- 桌面快捷方式中文「屏幕使用时间」；安装完成页可取消创建

### 1.2 快捷方式策略

- Tauri 生成安装完成页的「创建桌面快捷方式」复选框，默认勾选；原回调 `CreateOrUpdateDesktopShortcut` 创建的是英文 `$DESKTOP\ScreenTime.lnk`，本项目通过 `NSIS_HOOK_PREFINISHPAGE` 重新定义 `MUI_FINISHPAGE_SHOWREADME_FUNCTION` 为 `ScreenTimeInstallDesktopShortcut`：
  - 复选框未勾选：不执行回调，不创建桌面快捷方式；安装段会先清掉旧版本遗留的三个桌面快捷方式名，因此升级时取消勾选也不会残留旧快捷方式；
  - 复选框勾选：执行 `ScreenTime.exe --install-shortcuts` 创建中文快捷方式，并删除英文 `ScreenTime.lnk`；
  - 传 `/NS` 或 `/UPDATE` 时回调直接返回，不创建/覆盖快捷方式。
- `NSIS_HOOK_POSTINSTALL` 不再无条件创建桌面快捷方式。交互式安装先清理旧快捷方式，留给完成页复选框决定是否创建。静默/被动安装跳过完成页，Tauri 会在安装段创建英文快捷方式；hook 仅在 `$PassiveMode = 1` 或 `${Silent}` 且非 `/NS`、非 `/UPDATE` 时调用 `--install-shortcuts` 替换为中文快捷方式，并再次删除英文名兜底。
- `ScreenTime.exe --install-shortcuts` 内部：
  - 用 WScript.Shell 创建 `屏幕使用时间.lnk`；
  - 目标为当前 exe；
  - 工作目录为 exe 所在目录；
  - 图标为 `exe,0`；
  - 删除旧版 `屏幕使用时间面板.lnk`；
  - 删除英文 `ScreenTime.lnk`；
  - 刷新图标缓存。
- 卸载时删除三个名字：
  - `ScreenTime.lnk`
  - `屏幕使用时间.lnk`
  - `屏幕使用时间面板.lnk`
- 安装器/卸载器由 Tauri 以 UTF-8 输入编译，`installer.nsh` 可以直接包含中文路径与提示文案。

### 1.3 installer.nsh

```nsh
!macro NSIS_HOOK_POSTINSTALL
  ; 交互式安装交给完成页复选框；静默/被动安装把 Tauri 的英文快捷方式替换为中文
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ${If} $NoShortcutMode <> 1
    ${AndIf} $UpdateMode <> 1
      nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --install-shortcuts'
      Delete "$DESKTOP\ScreenTime.lnk"
    ${EndIf}
  ${Else}
    ; 交互式且非 /UPDATE：先清掉旧快捷方式，未勾选完成页就不创建
    ${If} $UpdateMode <> 1
      Delete "$DESKTOP\ScreenTime.lnk"
      Delete "$DESKTOP\屏幕使用时间.lnk"
      Delete "$DESKTOP\屏幕使用时间面板.lnk"
    ${EndIf}
  ${EndIf}
  SetOutPath $INSTDIR
  File /oname=LICENSE "${TAURIDIR}\..\LICENSE"
!macroend

!macro NSIS_HOOK_PREFINISHPAGE
  !undef MUI_FINISHPAGE_SHOWREADME_FUNCTION
  !define MUI_FINISHPAGE_SHOWREADME_FUNCTION ScreenTimeInstallDesktopShortcut

  Function ScreenTimeInstallDesktopShortcut
    ${If} $NoShortcutMode = 1
    ${OrIf} $UpdateMode = 1
      Return
    ${EndIf}
    nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --install-shortcuts'
    Delete "$DESKTOP\ScreenTime.lnk"
  FunctionEnd

  ; 有旧版本且版本号不同时，把重装页默认选项改为「请勿卸载」（第 2 项），
  ; 避免执行 v1.0.2–v1.1.0 旧卸载器时误删历史数据
  !define MUI_CUSTOMFUNCTION_GUIINIT ScreenTimeOnGuiInit
  Function ScreenTimeOnGuiInit
    ReadRegStr $0 SHCTX "${UNINSTKEY}" "DisplayVersion"
    ReadRegStr $1 SHCTX "${UNINSTKEY}" "UninstallString"
    ${If} $1 != ""
    ${AndIf} $0 != "${VERSION}"
      StrCpy $ReinstallPageCheck 2
    ${EndIf}
  FunctionEnd
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; /UPDATE 保留快捷方式/自启/数据，停进程交由 Tauri 的 Restart Manager
  ${If} $UpdateMode <> 1
    ; Tauri 卸载确认页的「删除应用程序数据」勾选框状态
    ${If} $DeleteAppDataCheckboxState = 1
      IfSilent +3
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "卸载将删除 ScreenTime 的全部历史数据，且不可恢复。..." IDOK +2
      Abort
    ${EndIf}
    ; 只停止当前安装目录的可执行文件，不误杀便携版
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    ${If} $DeleteAppDataCheckboxState = 1
      nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --uninstall-cleanup'
    ${Else}
      nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --uninstall-cleanup --keep-data'
    ${EndIf}
    ; 应用 exe 缺失或 PowerShell 清理失败时兜底
    Delete "$DESKTOP\ScreenTime.lnk"
    Delete "$DESKTOP\屏幕使用时间.lnk"
    Delete "$DESKTOP\屏幕使用时间面板.lnk"
    ; 通知 AUMID 注册随卸载清理（保留数据时同样移除）
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\com.liyi.screentime"
    ${If} $DeleteAppDataCheckboxState = 1
      ; 勾选删除数据时同时清理默认数据根、自定义数据根与注册表指针
      ReadRegStr $0 HKCU "Software\ScreenTime" "DataDir"
      RMDir /r "$LOCALAPPDATA\ScreenTimeData"
      ${If} $0 != ""
        RMDir /r "$0"
      ${EndIf}
      DeleteRegKey HKCU "Software\ScreenTime"
      RMDir /r "$LOCALAPPDATA\com.liyi.screentime"
      RMDir /r "$APPDATA\com.liyi.screentime"
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Tauri 不删除安装目录内的 LICENSE，这里删掉并再次尝试移除空目录
  Delete "$INSTDIR\LICENSE"
  RMDir "$INSTDIR"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
!macroend
```

卸载确认页由 Tauri 生成，`pages/uninstall-confirm.nsh` 将「删除应用程序数据」勾选框状态写入 `$DeleteAppDataCheckboxState`。静默卸载未传 `/DELETEAPPDATA` 时该状态为空，默认保留数据；传入 `/DELETEAPPDATA` 才删除。

顺序原因：

1. 仅在勾选「删除应用程序数据」时显示删除警告；取消则 `Abort` 中止卸载。
2. 通过 Tauri 的 `CheckIfAppIsRunning` + Restart Manager 只停止 `$INSTDIR\ScreenTime.exe` 及其 WebView2 子进程，释放文件句柄，不按进程名误杀便携版。
3. 勾选时 `--uninstall-cleanup` 清快捷方式、自启、当前数据根（默认或自定义目录）、数据目录指针、AUMID 注册与 WebView2 缓存；未勾选时 `--uninstall-cleanup --keep-data` 只清快捷方式、自启与 AUMID，保留当前数据根、指针和 WebView2 缓存。
4. NSIS 再兜底删除桌面三个快捷方式与 AUMID 注册；仅勾选时由 NSIS 读取 `HKCU\Software\ScreenTime\DataDir`，兜底删除默认根、自定义数据根、数据指针与缓存目录。
5. NSIS 删除安装目录和卸载项；`NSIS_HOOK_POSTUNINSTALL` 删除 `$INSTDIR\LICENSE`、再次 `RMDir "$INSTDIR"` 并刷新图标缓存。
6. `/UPDATE` 模式跳过上述清理，沿用 Tauri 的更新语义（保留快捷方式、自启和数据）。

> v1.2.0 注意：NSIS 兜底读取注册表指针（`ReadRegStr $0 HKCU "Software\ScreenTime" "DataDir"`）后再删除自定义目录与指针；`--keep-data` 必须保留指针与自定义目录，不得删除 `HKCU\Software\ScreenTime`；便携版不经过卸载器，删除便携目录不影响数据根与指针。

### 1.4 运行中清理

`--uninstall-cleanup` 在应用运行中触发时：

- 调用 `cleanup::uninstall_running(app, keep_data)`；
- 清快捷方式/自启/AUMID 注册；
- 仅非 `--keep-data` 模式删除数据目录指针 `HKCU\Software\ScreenTime\DataDir`（必要时删除空键），并启动延迟清理脚本，目标包含当前数据根（默认或自定义）、默认 `%LOCALAPPDATA%\ScreenTimeData` 与 WebView2 缓存目录；
- `--keep-data` 模式保留当前数据根、注册表指针与 WebView2 缓存；
- `app.exit(0)`。

### 1.5 延迟清理脚本

如果数据/缓存目录因文件锁无法立即删除（仅勾选删除数据时）：

- 在 `%TEMP%` 生成 `screentime_uninstall_<pid>.cmd`；
- 脚本目标包含当前数据根（默认或自定义路径）、默认 `%LOCALAPPDATA%\ScreenTimeData` 与两个 WebView2 缓存目录；
- 该脚本：
  - 等待 2 秒；
  - 最多 20 次循环，每次删除上述目录（路径存在才删，不因单个路径为空/不存在报错）并等待 2 秒；
  - 目标目录都不存在时退出；
  - 最后删除脚本自身。
- 以 `CREATE_NO_WINDOW` 启动，不弹黑框；指针注册表在启动脚本前已删除，路径列表作为参数写入脚本。

### 1.6 便携版

- 由 `tools/package-portable.ps1 -Version <ver>` 生成 `dist/ScreenTime_<ver>_x64-portable.zip`。
- zip 内仅包含 `ScreenTime/ScreenTime.exe` 与 `ScreenTime/LICENSE`；不含安装器、卸载器、快捷方式、README 或源码。
- 运行数据默认写入 `%LOCALAPPDATA%\ScreenTimeData`，也可通过「设置 → 数据」更改；与安装版共用同一数据目录指针、单实例锁和数据根；同一时间只运行一个实例，建议二选一使用。
- 全新便携版不自动开启开机自启；仍可手动开启（写入当前 exe 路径到 HKCU Run），移动文件夹后需重新开启。
- 删除便携目录不会删除数据根与指针。
- 移除方式：先退出托盘、关闭开机自启，再删除 `ScreenTime/` 文件夹；如需删除数据，手动删除当前数据根并删除 `HKCU\Software\ScreenTime`（或在安装版卸载时勾选删除数据）。
