Unicode true

!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!ifndef VERSION
!define VERSION "1.2.0"
!endif
!ifndef SRCDIR
!define SRCDIR "..\target\release"
!endif
!ifndef OUTDIR
!define OUTDIR "..\dist"
!endif

!define APP_NAME "屏幕使用时间"
!define APP_EXE "ScreenTime.exe"
!define DAEMON_EXE "ScreenTimeDaemon.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\com.liyi.screentime"

Name "${APP_NAME}"
OutFile "${OUTDIR}\ScreenTime_${VERSION}_x64-setup.exe"
InstallDir "$LOCALAPPDATA\ScreenTime"
InstallDirRegKey HKCU "Software\ScreenTimeInstall" "InstallDir"
RequestExecutionLevel user
ShowInstDetails show
ShowUnInstDetails show

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${APP_NAME} 安装程序"
VIAddVersionKey "LegalCopyright" "drizz1ely"

Var UpdateMode
Var NoShortcutMode
Var DeleteData
Var Dialog
Var CheckboxDeleteData

!define MUI_ABORTWARNING
!define MUI_ICON "..\assets\icons\icon.ico"
!define MUI_UNICON "..\assets\icons\icon.ico"
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!define MUI_FINISHPAGE_SHOWREADME_TEXT "创建桌面快捷方式"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION ScreenTimeInstallDesktopShortcut

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
UninstPage custom un.DataPage un.DataPageLeave
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  StrCpy $UpdateMode 0
  StrCpy $NoShortcutMode 0
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/NS" $R1
  ${IfNot} ${Errors}
    StrCpy $NoShortcutMode 1
  ${EndIf}
FunctionEnd

Function ScreenTimeInstallDesktopShortcut
  ${If} $NoShortcutMode = 1
  ${OrIf} $UpdateMode = 1
    Return
  ${EndIf}
  ExecWait '"$INSTDIR\${DAEMON_EXE}" --install-shortcuts'
FunctionEnd

Function un.onInit
  StrCpy $DeleteData 0
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/DELETEAPPDATA" $R1
  ${IfNot} ${Errors}
    StrCpy $DeleteData 1
  ${EndIf}
FunctionEnd

Function un.DataPage
  !insertmacro MUI_HEADER_TEXT "卸载 ${APP_NAME}" "选择是否保留历史数据。"
  nsDialogs::Create 1018
  Pop $Dialog
  ${If} $Dialog == error
    Abort
  ${EndIf}
  ${NSD_CreateLabel} 0 0 100% 38u "卸载将移除 ${APP_NAME} 程序与快捷方式。默认保留本机历史数据；勾选下方选项将同时删除全部历史数据与设置，且不可恢复。"
  Pop $0
  ${NSD_CreateCheckbox} 0 46u 100% 22u "删除应用程序数据（历史记录、设置与自定义数据目录）"
  Pop $CheckboxDeleteData
  ${If} $DeleteData = 1
    ${NSD_SetState} $CheckboxDeleteData ${BST_CHECKED}
  ${Else}
    ${NSD_SetState} $CheckboxDeleteData ${BST_UNCHECKED}
  ${EndIf}
  nsDialogs::Show
FunctionEnd

Function un.DataPageLeave
  ${NSD_GetState} $CheckboxDeleteData $0
  ${If} $0 == ${BST_CHECKED}
    StrCpy $DeleteData 1
  ${Else}
    StrCpy $DeleteData 0
  ${EndIf}
FunctionEnd

Section "Install"
  SetOutPath "$INSTDIR"
  File "${SRCDIR}\${APP_EXE}"
  File "${SRCDIR}\${DAEMON_EXE}"
  File "..\LICENSE"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "Software\ScreenTimeInstall" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "drizz1ely"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE}"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1

  CreateDirectory "$SMPROGRAMS\屏幕使用时间"
  CreateShortCut "$SMPROGRAMS\屏幕使用时间\屏幕使用时间.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0

  Delete "$DESKTOP\ScreenTime.lnk"
  Delete "$DESKTOP\屏幕使用时间.lnk"
  Delete "$DESKTOP\屏幕使用时间面板.lnk"

  IfSilent do_silent_create
  Goto done_shortcuts
do_silent_create:
  ${If} $NoShortcutMode <> 1
  ${AndIf} $UpdateMode <> 1
    ExecWait '"$INSTDIR\${DAEMON_EXE}" --install-shortcuts'
  ${EndIf}
done_shortcuts:
SectionEnd

Section "Uninstall"
  ${If} $DeleteData = 1
    IfSilent do_cleanup
    MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "卸载将删除 ScreenTime 的全部历史数据，且不可恢复。$\r$\n建议先在应用「设置 → 数据」导出或备份。$\r$\n$\r$\n仍要继续卸载吗？" IDOK do_cleanup
    Abort
  ${EndIf}

do_cleanup:
  IfFileExists "$INSTDIR\${DAEMON_EXE}" 0 cleanup_fallback
  ${If} $DeleteData = 1
    ExecWait '"$INSTDIR\${DAEMON_EXE}" --uninstall-cleanup'
  ${Else}
    ExecWait '"$INSTDIR\${DAEMON_EXE}" --uninstall-cleanup --keep-data'
  ${EndIf}
  Sleep 800

cleanup_fallback:
  Delete "$DESKTOP\ScreenTime.lnk"
  Delete "$DESKTOP\屏幕使用时间.lnk"
  Delete "$DESKTOP\屏幕使用时间面板.lnk"
  RMDir /r "$SMPROGRAMS\屏幕使用时间"
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\com.liyi.screentime"
  ${If} $DeleteData = 1
    ReadRegStr $0 HKCU "Software\ScreenTime" "DataDir"
    RMDir /r "$LOCALAPPDATA\ScreenTimeData"
    ${If} $0 != ""
      RMDir /r "$0"
    ${EndIf}
    DeleteRegKey HKCU "Software\ScreenTime"
    RMDir /r "$LOCALAPPDATA\com.liyi.screentime"
    RMDir /r "$APPDATA\com.liyi.screentime"
  ${EndIf}
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\ScreenTimeInstall"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${DAEMON_EXE}"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd
