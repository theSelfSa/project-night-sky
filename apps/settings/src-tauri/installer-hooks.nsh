; Project Night Sky installer: the settings app plus the background app (nightskyd.exe) and
; the command line tool (nightsky.exe). `nightsky setup` makes the scheduled task
; that starts the background app, and `nightsky quit` lets it hand the dial back.

; A newer version goes straight over the one that's there. Tauri's installer would
; ask whether to uninstall that first, with yes chosen, which reads as if your
; settings would go. So leaving the Welcome page goes past that question, two pages
; on. It's still asked for the same version (install again, or uninstall) and an older one.
!ifndef NIGHTSKY_LISTED
  !define NIGHTSKY_LISTED "Software\Microsoft\Windows\CurrentVersion\Uninstall\Project Night Sky"
!endif
; The first page takes this, which is Welcome.
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE NightSkyWelcomeLeave
Function NightSkyWelcomeLeave
  ReadRegStr $0 HKCU "${NIGHTSKY_LISTED}" "DisplayVersion"
  StrCmp $0 "" nightsky_ask
  ${GetFileVersion} "$EXEPATH" $1
  ${VersionCompare} "$1" "$0" $2
  StrCmp $2 1 0 nightsky_ask
    SendMessage $HWNDPARENT 0x408 2 0
    Abort
  nightsky_ask:
FunctionEnd

!macro NIGHTSKY_STOP
  IfFileExists "$INSTDIR\nightsky.exe" nightsky_quit nightsky_wait
  nightsky_quit:
    nsExec::Exec '"$INSTDIR\nightsky.exe" quit'
  nightsky_wait:
  StrCpy $1 0
  nightsky_check:
    nsis_tauri_utils::FindProcessCurrentUser "nightskyd.exe"
    Pop $0
    IntCmp $0 0 0 nightsky_gone nightsky_gone
    IntOp $1 $1 + 1
    IntCmp $1 20 nightsky_force
    Sleep 250
    Goto nightsky_check
  nightsky_force:
    nsExec::Exec 'taskkill /F /IM nightskyd.exe'
    Sleep 500
    ; The guard has the same name and went too, so its job falls to this.
    IfFileExists "$INSTDIR\nightsky.exe" 0 nightsky_gone
      nsExec::Exec '"$INSTDIR\nightsky.exe" restore'
  nightsky_gone:
  ; The live wallpaper host leaves when nightskyd's channel closes; this is for
  ; one caught between the two, so its file is free to replace.
  nsExec::Exec 'taskkill /F /IM nightsky-live.exe'
  nsExec::Exec 'taskkill /F /IM nightsky-index.exe'
  nsExec::Exec 'taskkill /F /IM nightsky-look.exe'
  ; A design being tried. The one set up in Program Files isn't this file.
  nsExec::Exec 'taskkill /F /IM nightsky-lock.exe'
  ; The menu helper leaves with nightskyd too, unless it has a window open.
  nsExec::Exec 'taskkill /F /IM nightsky-menu.exe'
  ; Its windows close first, which keeps how they were left, and a copy or
  ; move it has under way is waited for: Windows shows how far it is.
  IfFileExists "$INSTDIR\nightsky-files.exe" 0 +2
    nsExec::Exec '"$INSTDIR\nightsky-files.exe" --leave'
  Sleep 300
  nsExec::Exec 'taskkill /F /IM nightsky-files.exe'
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; Windows 10 lacks what the dock, the desktop and the menus are drawn with.
  ReadRegStr $0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuildNumber"
  IntCmp $0 22000 nightsky_windows11 0 nightsky_windows11
    MessageBox MB_OK|MB_ICONINFORMATION "Project Night Sky needs Windows 11. This PC has an older Windows, so nothing was installed." /SD IDOK
    Abort
  nightsky_windows11:
  !insertmacro NIGHTSKY_STOP
  ; Glass for other apps, in the early builds. Quitting gave every window its own look back.
  RMDir /r "$INSTDIR\glass"
  Delete "$INSTDIR\nightsky-glass.dll"
  Delete "$INSTDIR\glass-off.txt"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  nsExec::Exec '"$INSTDIR\nightsky.exe" setup'
  nsExec::Exec '"$INSTDIR\nightsky.exe" native-host install'
  nsExec::Exec '"$INSTDIR\nightsky.exe" keys refresh'
  nsExec::Exec '"$INSTDIR\nightsky.exe" lock refresh'
  nsExec::Exec '"$INSTDIR\nightsky.exe" start'
!macroend

; An upgrade runs the old uninstaller in place, from the install folder itself.
; A real uninstall runs it from a temporary copy. Upgrades keep what you set up.
!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro NIGHTSKY_STOP
  StrCmp $EXEDIR $INSTDIR nightsky_upgrading
  StrCmp $UpdateMode 1 nightsky_upgrading
    nsExec::Exec '"$INSTDIR\nightsky.exe" native-host uninstall'
    nsExec::Exec '"$INSTDIR\nightsky.exe" keys remove'
    nsExec::Exec '"$INSTDIR\nightsky.exe" lock remove'
    nsExec::Exec '"$INSTDIR\nightsky.exe" setup remove'
    ; The copies of nightsky-shell.dll explorer loaded; one it still holds stays.
    RMDir /r "$INSTDIR\shell"
    StrCmp $DeleteAppDataCheckboxState 1 0 nightsky_keep_secrets
      nsExec::Exec '"$INSTDIR\nightsky.exe" setup forget'
    nightsky_keep_secrets:
    RMDir /r "$LOCALAPPDATA\Project Night Sky\pointers"
  nightsky_upgrading:
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  StrCmp $EXEDIR $INSTDIR nightsky_kept
  StrCmp $UpdateMode 1 nightsky_kept
  StrCmp $DeleteAppDataCheckboxState 1 0 nightsky_kept
    RMDir /r "$APPDATA\Project Night Sky"
    RMDir /r "$LOCALAPPDATA\Project Night Sky"
  nightsky_kept:
!macroend
