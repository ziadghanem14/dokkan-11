; Self-update installs silently while the app may be running: close the
; app and its sidecars first so no file (postgres DLLs included) is
; locked. Shop data lives in %APPDATA%\com.dokkan.app\data and is not
; touched by the installer.
!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'taskkill /IM Dokkan.exe /F'
  nsExec::Exec 'taskkill /IM dokkan-server.exe /F'
  nsExec::Exec 'taskkill /IM dokkan-standalone.exe /F'
  nsExec::Exec 'taskkill /IM postgres.exe /F'
  Sleep 1500
!macroend
