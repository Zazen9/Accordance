; Windows installer for one user; needs no administrator rights.
; makensis /DVERSION=0.1.0 /DEXE=path\accordance.exe /DOUT=path\setup.exe accordance.nsi
; /DFFMPEG=path\ffmpeg adds FFmpeg's DLLs (get-ffmpeg.ps1), for NVENC screen sharing
;
; The app runs this with /S /RELAUNCH /WAITPID=<pid> as it quits. The installer
; makes sure no Accordance from this installation still runs before copying.

Unicode true
!include MUI2.nsh
!include FileFunc.nsh

!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Accordance"

Name "Accordance"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Accordance"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Accordance"
VIAddVersionKey FileDescription "Accordance installer"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey LegalCopyright "Copyright (c) 2026 Zazen9"

!define MUI_ICON "..\..\crates\app\assets\icons\accordance.ico"
!define MUI_UNICON "..\..\crates\app\assets\icons\accordance.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\accordance.exe"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Stops every running Accordance for this user so its files can be replaced.
; First asks each one to quit through its tray window (0x8004 is WM_APP + 4,
; QUIT_REQUEST in crates/app/src/tray/windows.rs; versions before it ignore
; the message), then ends any process still running this installation's
; accordance.exe. The path goes through an environment variable so quotes in
; it cannot change the command.
!macro DefineStopAccordance un
Function ${un}StopAccordance
  StrCpy $4 0
  ask_window:
  FindWindow $0 "AccordanceTray"
  StrCmp $0 0 force
  System::Call 'user32::PostMessageW(p r0, i 0x8004, p 0, p 0)'
  ; the app ends itself 5 s after it starts quitting
  IntOp $4 $4 + 1
  IntCmp $4 16 force
  Sleep 500
  Goto ask_window
  force:
  System::Call 'kernel32::SetEnvironmentVariableW(w "ACCORDANCE_EXE", w "$INSTDIR\accordance.exe")'
  nsExec::Exec 'powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -Command "Get-Process -Name accordance -ErrorAction SilentlyContinue | Where-Object { $$_.Path -ieq $$env:ACCORDANCE_EXE } | Stop-Process -Force"'
  Pop $0
FunctionEnd
!macroend
!insertmacro DefineStopAccordance ""
!insertmacro DefineStopAccordance "un."

; Wait until no Accordance runs and Windows permits writing to the executable,
; stopping running copies if needed. A tray window left after a stop round
; belongs to a copy elsewhere (such as a development build), which does not
; block replacing these files.
!macro WaitForQuit un notify
  StrCpy $1 0
  StrCpy $5 0
  check:
  StrCmp $5 0 0 check_file
  FindWindow $0 "AccordanceTray"
  StrCmp $0 0 0 busy
  check_file:
  IfFileExists "$INSTDIR\accordance.exe" 0 clear
  ; GENERIC_WRITE, FILE_SHARE_READ, OPEN_EXISTING. This does not modify the file.
  System::Call 'kernel32::CreateFileW(w "$INSTDIR\accordance.exe", i 0x40000000, i 1, p 0, i 3, i 0, p 0) p .r0'
  StrCmp $0 -1 busy
  System::Call 'kernel32::CloseHandle(p r0)'
  Goto clear
  busy:
  ; a stop round at the start, after 10 s and after 20 s; give up after 30 s
  IntCmp $1 0 stop
  IntCmp $1 20 stop
  IntCmp $1 40 stop
  IntCmp $1 60 give_up 0 give_up
  IntOp $1 $1 + 1
  Sleep 500
  Goto check
  stop:
  IntCmp $1 0 0 stop_now stop_now
  IfSilent stop_now
  MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "Accordance is running. Choose OK to close it and continue. A call in progress will end." IDOK stop_now
  SetErrorLevel 2
  Quit
  stop_now:
  Call ${un}StopAccordance
  StrCpy $5 1
  IntOp $1 $1 + 1
  Goto check
  give_up:
  !if ${notify} == 1
    Call ShowUpdateFailure
  !else
    MessageBox MB_OK|MB_ICONEXCLAMATION "Accordance is still running. Restart Windows, then try again." /SD IDOK
  !endif
  SetErrorLevel 2
  Quit
  clear:
!macroend

Function .onInit
  ${GetParameters} $R0
  ${GetOptions} $R0 "/WAITPID=" $2
  IfErrors check_running
  ; SYNCHRONIZE | PROCESS_TERMINATE. ERROR_INVALID_PARAMETER means the old
  ; process already exited; any other failure leaves it to the checks below.
  System::Call 'kernel32::OpenProcess(i 0x00100001, i 0, i r2) p .r0'
  StrCmp $0 0 check_running
  ; the app ends itself 5 s after it starts quitting; allow 15 s, then end it
  System::Call 'kernel32::WaitForSingleObject(p r0, i 15000) i .r1'
  StrCmp $1 0 closed
  System::Call 'kernel32::TerminateProcess(p r0, i 1)'
  System::Call 'kernel32::WaitForSingleObject(p r0, i 5000) i .r1'
  closed:
  System::Call 'kernel32::CloseHandle(p r0)'
  check_running:
  !insertmacro WaitForQuit "" 1
FunctionEnd

Function un.onInit
  !insertmacro WaitForQuit "un." 0
FunctionEnd

Function ShowUpdateFailure
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/RELAUNCH" $R1
  IfErrors done
  MessageBox MB_OK|MB_ICONEXCLAMATION "Accordance could not finish updating. Quit Accordance and try the update again, or run the new installer manually."
  done:
FunctionEnd

Function .onInstFailed
  Call ShowUpdateFailure
FunctionEnd

Section
  ClearErrors
  SetOutPath "$INSTDIR"
  File "/oname=accordance.exe" "${EXE}"
  File "/oname=Accordance-LICENSE.txt" "..\..\LICENSE"
!ifdef FFMPEG
  ; Loaded at run time for NVENC screen sharing.
  File "${FFMPEG}\bin\avutil-61.dll"
  File "${FFMPEG}\bin\avcodec-63.dll"
  File "${FFMPEG}\bin\avfilter-12.dll"
  File "${FFMPEG}\bin\avformat-63.dll"
  File "${FFMPEG}\bin\swresample-7.dll"
  File "${FFMPEG}\bin\swscale-10.dll"
  ; Accordance-LICENSE.txt also supplies GPLv3 as required by LGPLv3 section 4(b).
  File "/oname=FFmpeg-LICENSE.txt" "${FFMPEG}\LICENSE.txt"
!endif
  IfErrors install_failed
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Accordance.lnk" "$INSTDIR\accordance.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Accordance"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "Publisher" "Accordance"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\accordance.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  IfErrors install_failed
  Goto install_done
  install_failed:
  Abort "Could not install the Accordance files."
  install_done:
SectionEnd

Function .onInstSuccess
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/RELAUNCH" $R1
  IfErrors done
  SetOutPath "$INSTDIR"
  ; waits for the old copy's single-instance lock instead of deferring to it
  Exec '"$INSTDIR\accordance.exe" --wait-for-previous-instance'
  IfErrors 0 done
  SetErrorLevel 3
  MessageBox MB_OK|MB_ICONEXCLAMATION "Accordance was updated but could not reopen. Open Accordance from the Start menu."
  done:
FunctionEnd

; settings and the saved sign-in stay
Section Uninstall
  Delete "$INSTDIR\accordance.exe"
  Delete "$INSTDIR\avutil-61.dll"
  Delete "$INSTDIR\avcodec-63.dll"
  Delete "$INSTDIR\avfilter-12.dll"
  Delete "$INSTDIR\avformat-63.dll"
  Delete "$INSTDIR\swresample-7.dll"
  Delete "$INSTDIR\swscale-10.dll"
  Delete "$INSTDIR\FFmpeg-LICENSE.txt"
  Delete "$INSTDIR\Accordance-LICENSE.txt"
  Delete "$INSTDIR\FFmpeg-GPL-3.0.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Accordance.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Accordance"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
