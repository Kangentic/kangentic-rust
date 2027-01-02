; The original's installer is a one-click one: no pages, one question when the app still runs, and the app opens at
; the end. Tauri's shows six pages, and has a passive mode without them that asks nothing and opens nothing. So a
; person's double click becomes the passive mode here, with the question and the start put back.
;
; Over an installed app it is also an update. Without that the passive mode runs the uninstaller first when the
; version is the same, which ends a running app and asks nobody. As in the original, an update makes no shortcut
; that the person took away.
;
; It takes the place of the Electron app too: into the same folder, with the shortcuts of that app, which then lead to
; this one. Both apps start it for an update with `--updated /S`, and with `--force-run` when the app has to open again. An
; update that waited until the app was opened runs without `/S`, and its window is all that the person sees until then.
;
; `/P` and `/S` stay what Tauri made them. `crates/app/src/tooling/package/windows.rs` defines COMMAND and OLDAPP.

Var OneClick
Var InstalledBefore
Var OldFolder

!macro LookAtFilesIn folder names
  StrCpy $R1 "$INSTDIR${folder}"
  StrCpy $R2 "${names}"
  Call LookAtFiles
!macroend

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

  ; Two at once would write the same files. The installer of the Electron app takes a lock of this name too. Windows gives it
  ; back when the program ends.
  Function LetOnlyOneInstall
    System::Call 'kernel32::CreateMutexW(p 0, i 1, w "${OLDAPP}") p ?e'
    Pop $0
    ${If} $0 <> 183
      Return
    ${EndIf}
    ${IfNot} ${Silent}
      ; The other one has the same title.
      HideWindow
      StrCpy $1 0
      ${Do}
        FindWindow $1 "#32770" "" 0 $1
        ${If} $1 P= 0
          ${Break}
        ${EndIf}
        System::Call 'user32::GetWindowTextW(p r1, w .r2, i ${NSIS_MAX_STRLEN})'
        ${If} $1 P<> $HWNDPARENT
        ${AndIf} $2 == "$(^SetupCaption)"
          SendMessage $1 0x112 0xF120 0 /TIMEOUT=2000
          System::Call 'user32::SetForegroundWindow(p r1)'
          ${Break}
        ${EndIf}
      ${Loop}
    ${EndIf}
    SetErrorLevel 2
    Quit
  FunctionEnd

  ; Where the app is already, or else where the Electron app is or would be.
  Function ChooseFolder
    ; Windows removes no folder that somebody stands in, and Tauri's part went into the one it chose.
    SetOutPath $TEMP
    ReadRegStr $OldFolder SHCTX "${OLDAPPKEY}" "InstallLocation"
    ${If} $OldFolder == ""
      ; Its uninstaller lies in it: "<folder>\Uninstall <app>.exe" /currentuser
      ReadRegStr $0 SHCTX "${WINDOWSUNINSTKEY}\${OLDAPP}" "UninstallString"
      StrCpy $1 $0 1
      ${If} $1 == '"'
        StrCpy $0 $0 "" 1
        ${StrLoc} $1 $0 '"' ">"
        ${If} $1 <> 0
          StrCpy $0 $0 $1
          ${GetParent} $0 $OldFolder
        ${EndIf}
      ${EndIf}
    ${EndIf}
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

  ; Tauri's line reads like a first installation. Its script holds English alone, so this asks for the language of Windows, whose
  ; lowest ten bits name it without the country.
  Function NameTheUpdate
    System::Call 'kernel32::GetUserDefaultUILanguage() i .r0'
    IntOp $0 $0 & 0x3FF
    ${Select} $0
      ${Case} 4 ; Chinese
        StrCpy $1 "正在更新 ${PRODUCTNAME}..."
      ${Case} 12 ; French
        StrCpy $1 "Mise à jour de ${PRODUCTNAME}..."
      ${Case} 7 ; German
        StrCpy $1 "${PRODUCTNAME} wird aktualisiert..."
      ${Case} 16 ; Italian
        StrCpy $1 "Aggiornamento di ${PRODUCTNAME}..."
      ${Case} 10 ; Spanish
        StrCpy $1 "Actualizando ${PRODUCTNAME}..."
      ${Case} 17 ; Japanese
        StrCpy $1 "${PRODUCTNAME} を更新しています..."
      ${Case} 18 ; Korean
        StrCpy $1 "${PRODUCTNAME} 업데이트 중..."
      ${Case} 25 ; Russian
        StrCpy $1 "Обновление ${PRODUCTNAME}..."
      ${Case} 22 ; Portuguese
        StrCpy $1 "Atualizando o ${PRODUCTNAME}..."
      ${Case} 31 ; Turkish
        StrCpy $1 "${PRODUCTNAME} güncelleniyor..."
      ${Case} 21 ; Polish
        StrCpy $1 "Aktualizowanie ${PRODUCTNAME}..."
      ${Case} 5 ; Czech
        StrCpy $1 "Aktualizace ${PRODUCTNAME}..."
      ${Case} 14 ; Hungarian
        StrCpy $1 "A ${PRODUCTNAME} frissítése..."
      ${CaseElse}
        StrCpy $1 "Updating ${PRODUCTNAME}..."
    ${EndSelect}
    !insertmacro MUI_HEADER_TEXT "$1" ""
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

  ; Puts 1 into $R3 when a file of the folder $R1 whose name is like $R2 cannot be written.
  Function LookAtFiles
    FindFirst $R4 $R5 "$R1\$R2"
    ${DoWhile} $R5 != ""
      ${IfNot} ${FileExists} "$R1\$R5\*.*"
        ClearErrors
        FileOpen $R6 "$R1\$R5" a
        ${If} ${Errors}
          StrCpy $R3 1
        ${Else}
          FileClose $R6
        ${EndIf}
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
      ; Beside the program the person may have files of their own.
      !insertmacro LookAtFilesIn "" "*.exe"
      !insertmacro LookAtFilesIn "" "*.dll"
      !insertmacro LookAtFilesIn "\chromium" "*.*"
      !insertmacro LookAtFilesIn "\chromium\locales" "*.*"
      !insertmacro LookAtFilesIn "\conpty" "*.*"
      !insertmacro LookAtFilesIn "\search" "*.*"
      !insertmacro LookAtFilesIn "\speech" "*.*"
      ${If} $R3 = 0
        Return
      ${EndIf}
      Sleep 250
    ${Next}
    nsis_tauri_utils::StrReplace "$(failedToKillApp)" "{{product_name}}" "${PRODUCTNAME}"
    Pop $FailedToKillAppMessage
    Abort $FailedToKillAppMessage
  FunctionEnd

  ; The browser starts no page when it finds a right of a single store app on this folder and none for all of them. `Program Files`
  ; has that one, and a folder of the person has not. A new folder has lost it, so each update gives it again. It matters on few
  ; computers, so an installation goes on without it.
  ; Without a plugin: the build signs only the ones it knows, and a package with an unsigned one goes nowhere.
  Function LetTheBrowserRead
    ClearErrors
    ExecShellWait "open" "$SYSDIR\icacls.exe" '"$INSTDIR" /grant *S-1-15-2-1:(OI)(CI)(RX)' SW_HIDE
    ${If} ${Errors}
      DetailPrint "Could not grant ALL APPLICATION PACKAGES read access to $INSTDIR"
    ${EndIf}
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
        ${If} ${Errors}
          ; A rule of the computer can forbid a program to start from there.
          ClearErrors
          ExecWait '"$OldFolder\Uninstall ${PRODUCTNAME}.exe" $R8 _?=$OldFolder' $R9
        ${EndIf}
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
  Call LetOnlyOneInstall
  Call ChooseFolder
  ${GetOptions} $InstallerArgs "--updated" $0
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
    ${IfNot} ${Silent}
      Call NameTheUpdate
    ${EndIf}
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
  Call LetTheBrowserRead
  ${GetOptions} $InstallerArgs "--force-run" $0
  ${IfNot} ${Errors}
    Call RunMainBinary
  ${Else}
    ; The app was opened while it was updated after its end. It left this empty file beside the installer and ended, because it
    ; would have been in the way. Who opens it after this line opens nothing, and the next click opens the new version.
    ${GetOptions} $InstallerArgs "--updated" $0
    ${IfNot} ${Errors}
    ${AndIf} ${FileExists} "$EXEDIR\reopen-after-update"
      Delete "$EXEDIR\reopen-after-update"
      Call RunMainBinary
    ${ElseIf} $OneClick = 1
      ; With `/R` Tauri's own part starts the app after this.
      ${GetOptions} $InstallerArgs "/R" $0
      ${If} ${Errors}
        Call RunMainBinary
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend

; The app has copies of two programs in its data folder, which go on while an update replaces the app. All else there is the
; person's.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    RMDir /r "$LOCALAPPDATA\${DATAFOLDER}\terminal-host"
    RMDir /r "$LOCALAPPDATA\${DATAFOLDER}\agent-hooks"
  ${EndIf}
!macroend
