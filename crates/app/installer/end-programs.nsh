; Ends the programs of the app, and no others, for the installer and the uninstaller.
;
; Tauri's own macro asks the Restart Manager of Windows. That one names every process that has a file of the app open, and
; then ends all of them: a scanner, a backup, whatever looks at the file at that moment. A program without a window gets a
; console event, which reaches all that share its console. So this looks at what a process runs. Only one whose program lies
; in a folder of the app is ended, through the handle that its path was read from.
;
; `one-click.nsh` includes this after Tauri's macros and before its sections, so that theirs take it too. When Tauri renames
; its macro, `!macroundef` fails and with it the build.

; Set to 1, a look also ends what it finds.
Var EndThem
; What the last look found, and how many of those this installer may not end.
Var ProgramsFound
Var ProgramsRefused

!define PROCESS_END_AND_LOOK 0x101001
!define PROCESS_LOOK 0x101000

!macro ProgramsOfTheApp un
  Function ${un}LookForPrograms
    System::Store S
    StrCpy $ProgramsFound 0
    StrCpy $ProgramsRefused 0

    ; The folder as Windows itself writes it, because a process has its path without links and short names. One that is not
    ; there has no programs.
    System::Call 'kernel32::CreateFileW(w "$INSTDIR", i 0, i 7, p 0, i 3, i 0x02000000, p 0) p .r1'
    ${If} $1 P<> -1
      System::Call 'kernel32::GetFinalPathNameByHandleW(p r1, w .r2, i ${NSIS_MAX_STRLEN}, i 0) i .r3'
      System::Call 'kernel32::CloseHandle(p r1)'
      ${If} $3 = 0
      ${OrIf} $3 >= ${NSIS_MAX_STRLEN}
        StrCpy $2 ""
      ${EndIf}
      StrCpy $4 $2 8
      ${If} $4 == "\\?\UNC\"
        StrCpy $2 $2 "" 8
        StrCpy $2 "\\$2"
      ${Else}
        StrCpy $2 $2 "" 4
      ${EndIf}

      System::Call 'kernel32::GetCurrentProcessId() i .R1'
      ; Room for 16,384 processes.
      System::Alloc 65536
      Pop $R2
      System::Call 'kernel32::K32EnumProcesses(p R2, i 65536, *i .R3) i .r0'
      ${If} $2 == ""
      ${OrIf} $0 = 0
        StrCpy $R3 0
      ${EndIf}
      StrLen $9 "$2\"
      StrCpy $R4 0
      ${DoWhile} $R4 < $R3
        IntPtrOp $R5 $R2 + $R4
        System::Call '*$R5(i .R6)'
        IntOp $R4 $R4 + 4
        ${If} $R6 <> 0
        ${AndIf} $R6 <> $R1
          StrCpy $R7 1
          System::Call 'kernel32::OpenProcess(i ${PROCESS_END_AND_LOOK}, i 0, i R6) p .r5'
          ${If} $5 P= 0
            StrCpy $R7 0
            System::Call 'kernel32::OpenProcess(i ${PROCESS_LOOK}, i 0, i R6) p .r5'
          ${EndIf}
          ${If} $5 P<> 0
            StrCpy $6 ""
            System::Call 'kernel32::QueryFullProcessImageNameW(p r5, i 0, w .r6, *i ${NSIS_MAX_STRLEN} .r7) i .r0'
            ${If} $0 <> 0
              ; It was started by a short name, perhaps.
              System::Call 'kernel32::GetLongPathNameW(w r6, w .r8, i ${NSIS_MAX_STRLEN}) i .r0'
              ${If} $0 > 0
              ${AndIf} $0 < ${NSIS_MAX_STRLEN}
                StrCpy $6 $8
              ${EndIf}
              StrCpy $8 $6 $9
              ; Not all that lies below: the person may have put the app into a folder with others. An uninstaller goes on from
              ; a copy of itself, and the first one is about to end.
              ${If} $8 == "$2\"
              ${AndIf} $6 != "$2\uninstall.exe"
                ${GetParent} $6 $8
                ${If} $8 == $2
                ${OrIf} $8 == "$2\chromium"
                ${OrIf} $8 == "$2\conpty"
                  ; One that has ended can still have its number.
                  System::Call 'kernel32::WaitForSingleObject(p r5, i 0) i .r0'
                  ${If} $0 <> 0
                    IntOp $ProgramsFound $ProgramsFound + 1
                    ${If} $R7 = 0
                      IntOp $ProgramsRefused $ProgramsRefused + 1
                    ${ElseIf} $EndThem = 1
                      System::Call 'kernel32::TerminateProcess(p r5, i 1)'
                      System::Call 'kernel32::WaitForSingleObject(p r5, i 5000)'
                    ${EndIf}
                  ${EndIf}
                ${EndIf}
              ${EndIf}
            ${EndIf}
            System::Call 'kernel32::CloseHandle(p r5)'
          ${EndIf}
        ${EndIf}
      ${Loop}
      System::Free $R2
    ${EndIf}
    System::Store L
  FunctionEnd

  ; Asks first when the person sees the installer, with the words and the order of Tauri's macro.
  Function ${un}EndTheApp
    StrCpy $EndThem 0
    Call ${un}LookForPrograms
    ${If} $ProgramsFound = 0
      Return
    ${EndIf}
    nsis_tauri_utils::StrReplace "$(appRunning)" "{{product_name}}" "${PRODUCTNAME}"
    Pop $AppRunningMessage
    nsis_tauri_utils::StrReplace "$(appRunningOkKill)" "{{product_name}}" "${PRODUCTNAME}"
    Pop $AppRunningPrompt
    ${If} $ProgramsRefused = 0
      ${IfNot} ${Silent}
      ${AndIf} $PassiveMode <> 1
        MessageBox MB_OKCANCEL $AppRunningPrompt IDOK +2
        Abort $AppRunningMessage
      ${EndIf}
      ; A window whose core has ended starts another one, so it looks until there is none.
      StrCpy $EndThem 1
      ${For} $0 1 50
        Call ${un}LookForPrograms
        ${If} $ProgramsFound = 0
        ${OrIf} $ProgramsRefused <> 0
          ${Break}
        ${EndIf}
        Sleep 100
      ${Next}
      StrCpy $EndThem 0
      ${If} $ProgramsFound = 0
        ; Windows lets go of their files a moment later.
        Sleep 500
        Return
      ${EndIf}
    ${EndIf}
    ${If} $ProgramsRefused <> 0
      nsis_tauri_utils::StrReplace "$(noPermissionToCloseApp)" "{{product_name}}" "${PRODUCTNAME}"
    ${Else}
      nsis_tauri_utils::StrReplace "$(failedToKillApp)" "{{product_name}}" "${PRODUCTNAME}"
    ${EndIf}
    Pop $FailedToKillAppMessage
    ${If} ${Silent}
      !insertmacro WriteErrorToConsole "$FailedToKillAppMessage$\n"
    ${EndIf}
    Abort $FailedToKillAppMessage
  FunctionEnd
!macroend

!insertmacro ProgramsOfTheApp ""
!insertmacro ProgramsOfTheApp "un."

!macroundef CheckIfAppIsRunning
!macro CheckIfAppIsRunning executablePath productName
  !ifdef __UNINSTALL__
    Call un.EndTheApp
  !else
    Call EndTheApp
  !endif
!macroend
