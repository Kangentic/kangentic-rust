; The original's installer is a one-click one: no pages, one question when the app still runs, and the app opens at
; the end. Tauri's shows six pages, and has a passive mode without them that asks nothing and opens nothing. So a
; person's double click becomes the passive mode here, with the question and the start put back.
;
; Over an installed app it is also an update. Without that the passive mode runs the uninstaller first when the
; version is the same, which ends a running app and asks nobody. As in the original, an update makes no shortcut
; that the person took away.
;
; `/P` and `/S` stay what Tauri made them.

Var OneClick
Var InstalledBefore

!macro NSIS_HOOK_PREFINISHPAGE
  !define MUI_CUSTOMFUNCTION_GUIINIT StartOneClick
  Function StartOneClick
    ${If} $PassiveMode <> 1
      StrCpy $OneClick 1
      StrCpy $PassiveMode 1
      ReadRegStr $InstalledBefore SHCTX "${UNINSTKEY}" "UninstallString"
      ${If} $InstalledBefore != ""
        StrCpy $UpdateMode 1
      ${EndIf}
    ${EndIf}
  FunctionEnd
!macroend

!macro NSIS_HOOK_PREINSTALL
  ${If} $OneClick = 1
    StrCpy $PassiveMode 0
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    StrCpy $PassiveMode 1
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $OneClick = 1
    ; With `/R` Tauri's own part starts the app after this.
    ${GetOptions} $InstallerArgs "/R" $0
    ${If} ${Errors}
      Call RunMainBinary
    ${EndIf}
  ${EndIf}
!macroend
