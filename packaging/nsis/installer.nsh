; ALEMBIC assisted installer integration using the stock Modern UI2 wizard.
;
; The custom frameless window (packaging/installer-ui) is archived and not used.
; Everything here relies on standard NSIS/MUI pages so the installer keeps the
; native look, the project icon and predictable behaviour.

!include "nsDialogs.nsh"
!include "LogicLib.nsh"
!include "WinMessages.nsh"

; Same values as electron-builder's multiUser.nsh, declared early because this
; include is processed before that file.
!define /IfNDef INSTALL_REGISTRY_KEY "Software\${APP_GUID}"
!define /IfNDef UNINSTALL_REGISTRY_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${UNINSTALL_APP_KEY}"

; Paths written by the post-install script (derived from the executable name,
; so the dev build's "开发版" names are handled without duplication).
!define /IfNDef ALEMBIC_UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCT_FILENAME}"
!define /IfNDef ALEMBIC_INSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\App Paths\${PRODUCT_FILENAME}.exe"

!ifdef COMPANY_NAME
  !define ALEMBIC_PUBLISHER "${COMPANY_NAME}"
!else
  !define ALEMBIC_PUBLISHER "Garki"
!endif

!ifndef BUILD_UNINSTALLER
Var NsisDesktopShortcutState
Var NsisStartMenuShortcutState
Var NsisDesktopCheckbox
Var NsisStartMenuCheckbox

Function AlembicPrepareInstall
  ; Never remove a user-selected directory or kill unrelated sidecars.
  FindFirst $0 $1 "$INSTDIR\*.*"
alembic_check_entry:
  StrCmp $1 "" alembic_empty
  StrCmp $1 "." alembic_next
  StrCmp $1 ".." alembic_next
  FindClose $0
  Goto alembic_check_existing
alembic_next:
  FindNext $0 $1
  Goto alembic_check_entry
alembic_empty:
  FindClose $0
  Goto alembic_target_ready
alembic_check_existing:
  IfFileExists "$INSTDIR\install.json" alembic_check_payload
  ; 安装后脚本失败时尚未生成收据，只有已解压 Rust 桌面资源的目录才允许重试。
  IfFileExists "$INSTDIR\resources\app.asar" 0 alembic_target_invalid
  IfFileExists "$INSTDIR\resources\install\nsis-postinstall.ps1" 0 alembic_target_invalid
  IfFileExists "$INSTDIR\resources\backend\rust-notices.txt" 0 alembic_target_invalid
alembic_check_payload:
  IfFileExists "$INSTDIR\${PRODUCT_FILENAME}.exe" 0 alembic_target_invalid
  IfFileExists "$INSTDIR\resources\backend\alembic-backend.exe" 0 alembic_target_invalid
  Goto alembic_target_ready
alembic_target_invalid:
  MessageBox MB_OK|MB_ICONSTOP "请选择空目录或已有的 ALEMBIC 安装目录。" /SD IDOK
  Abort
alembic_target_ready:

  CreateDirectory "$INSTDIR"
FunctionEnd

; Shown right after the standard directory page.
Function NsisOptionsPageCreate
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}

  ; MUI_HEADER_TEXT cannot be used here: this include is preprocessed before
  ; MUI2.nsh is loaded, so the title is drawn as a normal label instead.
  ${NSD_CreateLabel} 0 0 100% 14u "安装选项"
  Pop $0
  CreateFont $1 "Microsoft YaHei UI" "12" "700"
  SendMessage $0 ${WM_SETFONT} $1 1

  ${NSD_CreateLabel} 0 18u 100% 34u "安装器将安装 ALEMBIC 主程序、Rust 后端与内置运行时（Node、Python、pnpm）。$\r$\n运行时是必需组件，不能取消安装。"
  Pop $0

  ${NSD_CreateCheckbox} 0 60u 100% 12u "创建桌面快捷方式"
  Pop $NsisDesktopCheckbox
  ${NSD_SetState} $NsisDesktopCheckbox 1

  ${NSD_CreateCheckbox} 0 78u 100% 12u "创建开始菜单快捷方式"
  Pop $NsisStartMenuCheckbox
  ${NSD_SetState} $NsisStartMenuCheckbox 1

  nsDialogs::Show
FunctionEnd

Function NsisOptionsPageLeave
  Call AlembicPrepareInstall
  ${NSD_GetState} $NsisDesktopCheckbox $0
  ${If} $0 == 1
    StrCpy $NsisDesktopShortcutState "1"
  ${Else}
    StrCpy $NsisDesktopShortcutState "0"
  ${EndIf}

  ${NSD_GetState} $NsisStartMenuCheckbox $0
  ${If} $0 == 1
    StrCpy $NsisStartMenuShortcutState "1"
  ${Else}
    StrCpy $NsisStartMenuShortcutState "0"
  ${EndIf}
FunctionEnd

!macro customInit
  ; Preserve /D and electron-builder's computed install directory.
  ${If} $INSTDIR == ""
    StrCpy $INSTDIR "$PROGRAMFILES64\${PRODUCT_FILENAME}"
  ${EndIf}
  ${If} $INSTDIR == "$PROGRAMFILES64\alembic-desktop"
    StrCpy $INSTDIR "$PROGRAMFILES64\${PRODUCT_FILENAME}"
  ${EndIf}

  ${If} $NsisDesktopShortcutState == ""
    StrCpy $NsisDesktopShortcutState "1"
  ${EndIf}
  ${If} $NsisStartMenuShortcutState == ""
    StrCpy $NsisStartMenuShortcutState "1"
  ${EndIf}

  IfSilent alembic_silent_prepare
  Goto alembic_prepare_done
alembic_silent_prepare:
  Call AlembicPrepareInstall
alembic_prepare_done:
!macroend

; electron-builder inserts this hook right before MUI_PAGE_INSTFILES, i.e. after
; the directory page that allowToChangeInstallationDirectory enables.
!macro customPageAfterChangeDir
  Page custom NsisOptionsPageCreate NsisOptionsPageLeave
!macroend

!macro customInstall
  ; electron-builder's stub uninstaller and its uninstall entry are replaced by
  ; the application uninstaller written by nsis-postinstall.ps1.
  Delete "$INSTDIR\Uninstall ${PRODUCT_FILENAME}.exe"
  DeleteRegKey HKLM "${UNINSTALL_REGISTRY_KEY}"
  !ifdef UNINSTALL_REGISTRY_KEY_2
    DeleteRegKey HKLM "${UNINSTALL_REGISTRY_KEY_2}"
  !endif

  DetailPrint "验证 Rust 后端与内置运行时…"
  ; NSIS is a 32-bit process, so "$SYSDIR\WindowsPowerShell" would start the
  ; 32-bit PowerShell and redirect HKLM\SOFTWARE to Wow6432Node. Sysnative
  ; addresses the 64-bit PowerShell from a 32-bit process.
  StrCpy $2 "$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
  IfFileExists "$2" alembic_powershell_ready
  StrCpy $2 "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe"
alembic_powershell_ready:
  nsExec::ExecToStack '"$2" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\resources\install\nsis-postinstall.ps1" -InstallDir "$INSTDIR" -AppExe "${PRODUCT_FILENAME}.exe" -Version "${VERSION}" -Publisher "${ALEMBIC_PUBLISHER}" -DesktopShortcut "$NsisDesktopShortcutState" -StartMenuShortcut "$NsisStartMenuShortcutState" -LogFile "$TEMP\alembic-install.log"'
  Pop $0
  Pop $1
  ${If} $0 != 0
    MessageBox MB_ICONSTOP|MB_OK "安装配置失败。$\r$\n$1"
    ; Preserve existing files for manual recovery on failed upgrades.
    Abort
  ${EndIf}
!macroend
!endif
