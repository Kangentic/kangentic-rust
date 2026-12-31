; The original's installer is a one-click one: no pages, one question when the app still runs, and the app opens at
; the end. Tauri's shows six pages, and has a passive mode without them that asks nothing and opens nothing. So a
; person's double click becomes the passive mode here, with the question and the start put back.
;
; Over an installed app it is also an update. Without that the passive mode runs the uninstaller first when the
; version is the same, which ends a running app and asks nobody. As in the original, an update makes no shortcut
; that the person took away.
;
; It takes the place of the Electron app too: into the same folder, with the shortcuts of that app, which then lead to
; this one. Both apps start it for an update with `--updated /S`, and with `--force-run` when the app has to open again.
;
; `/P` and `/S` stay what Tauri made them. `crates/app/src/package/windows.rs` defines COMMAND and OLDAPP.

Var OneClick
Var InstalledBefore
Var OldFolder

!macro NSIS_HOOK_PREFINISHPAGE
  !define OLDAPPKEY "Software\${OLDAPP}"
  !define MUI_CUSTOMFUNCTION_GUIINIT StartOneClick
  !include "${TAURIDIR}\installer\end-programs.nsh"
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

  ; Where the app is already, or else where the Electron app is or would be.
  Function ChooseFolder
    ; Windows removes no folder that somebody stands in, and Tauri's part went into the one it chose.
    SetOutPath $TEMP
    ReadRegStr $OldFolder SHCTX "${OLDAPPKEY}" "InstallLocation"
    ${If} $CmdLineInstallDir != ""
      Return
    ${EndIf}
    Call GetPreviousInstallLocation
    ${If} $PreviousInstallDir != ""
      Return
    ${EndIf}
    ; Only when it is empty.
    RMDir $INSTDIR
    ${If} $OldFolder != ""
      StrCpy $INSTDIR $OldFolder
    ${Else}
      StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${COMMAND}"
    ${EndIf}
  FunctionEnd

  ; An app that starts its own update ends by itself. After half a minute nobody waits any longer.
  Function WaitForTheApp
    StrCpy $EndThem 0
    ${For} $R7 1 120
      Call LookForPrograms
      ${If} $ProgramsFound = 0
        ${Break}
      ${EndIf}
      Sleep 250
    ${Next}
  FunctionEnd

  ; Puts 1 into $R3 when a file of the folder $R1 that ends in $R2 cannot be written.
  Function LookAtFiles
    FindFirst $R4 $R5 "$R1\*.$R2"
    ${DoWhile} $R5 != ""
      ClearErrors
      FileOpen $R6 "$R1\$R5" a
      ${If} ${Errors}
        StrCpy $R3 1
      ${Else}
        FileClose $R6
      ${EndIf}
      FindNext $R4 $R5
    ${Loop}
    FindClose $R4
  FunctionEnd

  ; Somebody else can have a file of the app open so that nobody may write it. A silent installer would leave out that file and
  ; go on, and the app would be half old and half new. So nothing has changed yet when this gives up.
  Function WaitForTheFiles
    ${For} $R7 1 120
      StrCpy $R3 0
      ${For} $R8 1 3
        StrCpy $R1 $INSTDIR
        ${If} $R8 = 2
          StrCpy $R1 "$INSTDIR\chromium"
        ${ElseIf} $R8 = 3
          StrCpy $R1 "$INSTDIR\conpty"
        ${EndIf}
        StrCpy $R2 "exe"
        Call LookAtFiles
        StrCpy $R2 "dll"
        Call LookAtFiles
      ${Next}
      ${If} $R3 = 0
        Return
      ${EndIf}
      Sleep 250
    ${Next}
    nsis_tauri_utils::StrReplace "$(failedToKillApp)" "{{product_name}}" "${PRODUCTNAME}"
    Pop $FailedToKillAppMessage
    Abort $FailedToKillAppMessage
  FunctionEnd

  ; Its own uninstaller does it, called as its next installer would. It leaves the data of the person alone.
  Function RemoveOldApp
    ${If} $OldFolder == ""
      Return
    ${EndIf}
    ${If} ${FileExists} "$OldFolder\Uninstall ${PRODUCTNAME}.exe"
      InitPluginsDir
      ; Not from the folder that it removes.
      CopyFiles /SILENT "$OldFolder\Uninstall ${PRODUCTNAME}.exe" "$PLUGINSDIR\old-uninstaller.exe"
      StrCpy $R8 "/S /KEEP_APP_DATA /currentuser --updated"
      ReadRegStr $R9 SHCTX "${OLDAPPKEY}" "KeepShortcuts"
      ${If} $R9 == "true"
      ${AndIf} $OldFolder == $INSTDIR
        ; They lead to a program of the same name, and so does one that the person put on the taskbar.
        StrCpy $R8 "$R8 --keep-shortcuts"
        StrCpy $UpdateMode 1
      ${Else}
        StrCpy $UpdateMode 0
      ${EndIf}
      ${For} $R7 1 5
        ClearErrors
        ExecWait '"$PLUGINSDIR\old-uninstaller.exe" $R8 _?=$OldFolder' $R9
        ${IfNot} ${Errors}
        ${AndIf} $R9 = 0
          ${Break}
        ${EndIf}
        StrCpy $R9 1
        Sleep 1000
      ${Next}
      ${If} $R9 <> 0
        ; It has put everything back.
        Abort "$(unableToUninstall)"
      ${EndIf}
    ${EndIf}
    ; Without its uninstaller they would stay for ever.
    DeleteRegKey SHCTX "${OLDAPPKEY}"
    DeleteRegKey SHCTX "${WINDOWSUNINSTKEY}\${OLDAPP}"
  FunctionEnd
!macroend

!macro NSIS_HOOK_PREINSTALL
  Call ChooseFolder
  ${GetOptions} $InstallerArgs "--updated" $0
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
    Call WaitForTheApp
  ${ElseIf} $OneClick = 1
    StrCpy $PassiveMode 0
    Call EndTheApp
    StrCpy $PassiveMode 1
  ${EndIf}
  Call EndTheApp
  Call WaitForTheFiles
  Call RemoveOldApp
  SetOutPath $INSTDIR
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${GetOptions} $InstallerArgs "--force-run" $0
  ${IfNot} ${Errors}
    Call RunMainBinary
  ${ElseIf} $OneClick = 1
    ; With `/R` Tauri's own part starts the app after this.
    ${GetOptions} $InstallerArgs "/R" $0
    ${If} ${Errors}
      Call RunMainBinary
    ${EndIf}
  ${EndIf}
!macroend
