; The installer kills every process of the app, and gives up when one ends by
; itself meanwhile: the filtering process does as soon as the app is killed.
; Ask the running app to quit first, and wait until both have ended.
!macro QUIT_RUNNING_APP
  nsis_tauri_utils::FindProcessCurrentUser "${MAINBINARYNAME}.exe"
  Pop $R0
  ${If} $R0 = 0
    Exec '"$INSTDIR\${MAINBINARYNAME}.exe" --quit'
    ${For} $R1 1 50
      Sleep 100
      nsis_tauri_utils::FindProcessCurrentUser "${MAINBINARYNAME}.exe"
      Pop $R0
      ${If} $R0 <> 0
        ${Break}
      ${EndIf}
    ${Next}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro QUIT_RUNNING_APP
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro QUIT_RUNNING_APP
!macroend
