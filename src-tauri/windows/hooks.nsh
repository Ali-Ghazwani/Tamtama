; NSIS hooks for Tamtama (Tauri 2 installerHooks).
; Kill a running app before anything is replaced, kill the tray process before
; files are removed, and ask Explorer to refresh shortcut icons. App data is
; never deleted here: the uninstaller's own "Delete the application data"
; checkbox is the only path that removes it.
;
; The autostart entry (HKCU ...\CurrentVersion\Run, value "Tamtama") is not
; handled here: the Tauri NSIS template's own Uninstall section deletes
; "${PRODUCTNAME}" from that key whenever it is not an update.

; A silent /S install over a running app exits 0 WITHOUT replacing
; files (field lesson) — the template's own
; app-running handling did not save that case. Kill first, then wait briefly
; for the process to actually exit so the file copy that follows is real.
!macro NSIS_HOOK_PREINSTALL
  nsExec::ExecToLog '$SYSDIR\taskkill.exe /F /IM tamtama.exe /T'
  Sleep 400
!macroend

!macro NSIS_HOOK_POSTINSTALL
  System::Call 'shell32::SHChangeNotify(i 0x8000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  nsExec::ExecToLog '$SYSDIR\taskkill.exe /F /IM tamtama.exe /T'
  Sleep 400
!macroend
