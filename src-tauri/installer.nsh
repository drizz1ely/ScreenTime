; ScreenTime installer hooks (Tauri NSIS)
; Tauri compiles the generated NSIS script with UTF-8 input, so Chinese
; messages and shortcut names in this file are safe.

!macro NSIS_HOOK_POSTINSTALL
  ; Interactive installs create the desktop shortcut only from the finish-page
  ; checkbox callback below. Silent and passive installs skip the finish page,
  ; so Tauri creates its English shortcut in the install section; replace that
  ; one with the Chinese shortcut unless /NS or /UPDATE was requested.
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ${If} $NoShortcutMode <> 1
    ${AndIf} $UpdateMode <> 1
      nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --install-shortcuts'
      Delete "$DESKTOP\ScreenTime.lnk"
    ${EndIf}
  ${EndIf}
  ; Interactive installs: remove any shortcut left by an older version before
  ; the finish page. The checkbox callback recreates it only when checked.
  ${IfNot} $PassiveMode = 1
  ${AndIfNot} ${Silent}
  ${AndIf} $UpdateMode <> 1
    Delete "$DESKTOP\ScreenTime.lnk"
    Delete "$DESKTOP\屏幕使用时间.lnk"
    Delete "$DESKTOP\屏幕使用时间面板.lnk"
  ${EndIf}
  ; Keep the GPL license text next to the installed executable.
  SetOutPath $INSTDIR
  File /oname=LICENSE "${TAURIDIR}\..\LICENSE"
!macroend

!macro NSIS_HOOK_PREFINISHPAGE
  ; Replace Tauri's English desktop-shortcut callback with the Chinese one.
  ; The checkbox is handled by MUI: unchecking it must mean no shortcut.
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

  ; Older installers (<= v1.1.0) contain an uninstaller that deletes history
  ; even when the checkbox is unchecked. On an upgrade/downgrade, default the
  ; Tauri reinstall page to "don't uninstall" so accepting the default keeps
  ; user data; a fresh or same-version install keeps Tauri's default choice.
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
  ; /UPDATE is Tauri's in-place update path: preserve shortcuts, autostart and
  ; user data, and let Tauri's own restart-manager check stop the app.
  ${If} $UpdateMode <> 1
    ; Only warn and delete history when the app-data checkbox is checked.
    ; $DeleteAppDataCheckboxState is set by Tauri's uninstaller page.
    ${If} $DeleteAppDataCheckboxState = 1
      ; Warn before deleting history (silent uninstall skips the prompt).
      IfSilent +3
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "卸载将删除 ScreenTime 的全部历史数据，且不可恢复。$\r$\n建议先在应用「设置 → 数据」导出或备份。$\r$\n$\r$\n仍要继续卸载吗？" IDOK +2
      Abort
    ${EndIf}

    ; Stop only this installed executable (plus WebView2) via Tauri's Restart
    ; Manager helper, so another portable copy is never killed by image name.
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"

    ${If} $DeleteAppDataCheckboxState = 1
      nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --uninstall-cleanup'
    ${Else}
      nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --uninstall-cleanup --keep-data'
    ${EndIf}

    ; Fallback cleanup in case the installed exe is missing or PowerShell
    ; cleanup failed; --install-shortcuts creates the Chinese shortcut via
    ; the app, so remove all three names here defensively.
    Delete "$DESKTOP\ScreenTime.lnk"
    Delete "$DESKTOP\屏幕使用时间.lnk"
    Delete "$DESKTOP\屏幕使用时间面板.lnk"
    ; Notification AUMID registration is removed for both keep/delete data.
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\com.liyi.screentime"
    ${If} $DeleteAppDataCheckboxState = 1
      ; Delete custom data root (read pointer first), default data root,
      ; pointer registry key and WebView2 caches.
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
  ; Tauri removes the main executable and uninstaller but not the LICENSE file
  ; added by POSTINSTALL; clean it up so the install directory does not remain.
  Delete "$INSTDIR\LICENSE"
  RMDir "$INSTDIR"
  ; Refresh the shell icon cache so no ghost icon remains.
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
!macroend
