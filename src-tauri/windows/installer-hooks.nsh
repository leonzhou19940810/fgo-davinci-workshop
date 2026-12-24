!include "LogicLib.nsh"
!define MASH_INSTALLER_HOOK_DIR "${__FILEDIR__}"

; The closed app can keep its executable locked for a moment, and an app
; started as administrator cannot be closed from here at all. Without this
; check NSIS shows only "cannot open file for writing".
!macro MASH_WAIT_FOR_EXECUTABLE DIR NAME
  Push $0
  Push $1
  StrCpy $1 0
  ${Do}
    ${IfNot} ${FileExists} "${DIR}\${NAME}"
      ${ExitDo}
    ${EndIf}
    ClearErrors
    FileOpen $0 "${DIR}\${NAME}" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    ${If} $1 < 20
      IntOp $1 $1 + 1
      Sleep 500
    ${ElseIf} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "无法替换旧版程序：$\r$\n${DIR}\${NAME}$\r$\n$\r$\n请先在任务管理器中结束 ${NAME}，再点「重试」。$\r$\n仍然失败时，请取消安装，右键安装包选择「以管理员身份运行」，或把软件装到其他文件夹。" /SD IDCANCEL IDRETRY`
      StrCpy $1 0
    ${Else}
      SetErrorLevel 1
      Abort
    ${EndIf}
  ${Loop}
  ClearErrors
  Pop $1
  Pop $0
!macroend

; This runs in the NEW installer, so it also fixes updates from older Mash
; versions which left their ADB daemon running after the app exited.
!macro NSIS_HOOK_PREINSTALL
  ; Tauri's default app check follows PREINSTALL. Do it first as well so an
  ; older app cannot restart ADB between cleanup and resource replacement.
  ; The check looks up which process holds the file, so it needs full paths.
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !insertmacro MASH_WAIT_FOR_EXECUTABLE "$INSTDIR" "${MAINBINARYNAME}.exe"
  ; Up to v0.40.2 the program was mash.exe. Tauri deletes that file and moves
  ; the shortcuts, but never closes a copy that is still running.
  !insertmacro CheckIfAppIsRunning "$INSTDIR\mash.exe" "${PRODUCTNAME}"
  !insertmacro MASH_WAIT_FOR_EXECUTABLE "$INSTDIR" "mash.exe"
  Push $0
  Push $1
  InitPluginsDir
  File "/oname=$PLUGINSDIR\mash-stop-adb.ps1" "${MASH_INSTALLER_HOOK_DIR}\stop-adb.ps1"
  nsExec::ExecToStack /TIMEOUT=15000 '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "$PLUGINSDIR\mash-stop-adb.ps1" -AdbPath "$INSTDIR\resources\adb\adb.exe"'
  Pop $0
  Pop $1
  ${If} $0 != 0
    DetailPrint "$1"
    MessageBox MB_OK|MB_ICONSTOP "无法停止 Mash 的 ADB 进程，请关闭设备连接程序后重试。$\r$\n$1" /SD IDOK
    SetErrorLevel 1
    Abort
  ${EndIf}
  Pop $1
  Pop $0
!macroend
