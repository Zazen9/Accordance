; Windows installer for one user; needs no administrator rights.
; makensis /DVERSION=0.1.0 /DEXE=path\accordance.exe /DOUT=path\setup.exe accordance.nsi
; /DFFMPEG=path\ffmpeg adds FFmpeg's DLLs (get-ffmpeg.ps1), for NVENC screen sharing
;
; The app runs this with /S /RELAUNCH /WAITPID=<pid> as it quits.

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
VIAddVersionKey LegalCopyright ""

!define MUI_ICON "..\..\crates\app\assets\icons\accordance.ico"
!define MUI_UNICON "..\..\crates\app\assets\icons\accordance.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\accordance.exe"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Older versions pass no process ID. Keep checking until their tray window is
; gone and Windows permits writing to the executable.
!macro WaitForQuit notify
  StrCpy $1 0
  check:
  FindWindow $0 "AccordanceTray"
  StrCmp $0 0 0 busy
  IfFileExists "$INSTDIR\accordance.exe" 0 clear
  ; GENERIC_WRITE, FILE_SHARE_READ, OPEN_EXISTING. This does not modify the file.
  System::Call 'kernel32::CreateFileW(w "$INSTDIR\accordance.exe", i 0x40000000, i 1, p 0, i 3, i 0, p 0) p .r0'
  StrCmp $0 -1 busy
  System::Call 'kernel32::CloseHandle(p r0)'
  Goto clear
  busy:
  IfSilent 0 ask
  IntOp $1 $1 + 1
  IntCmp $1 60 0 0 give_up
  Sleep 500
  Goto check
  ask:
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Accordance is running. Right-click its tray icon, choose Quit Accordance, then choose Retry." /SD IDCANCEL IDRETRY check
  give_up:
  !if ${notify} == 1
    Call ShowUpdateFailure
  !endif
  SetErrorLevel 2
  Quit
  clear:
!macroend

Function .onInit
  ${GetParameters} $R0
  ${GetOptions} $R0 "/WAITPID=" $2
  IfErrors check_running
  ; SYNCHRONIZE. ERROR_INVALID_PARAMETER means the old process already exited.
  System::Call 'kernel32::OpenProcess(i 0x00100000, i 0, i r2) p .r0 ?e'
  Pop $1
  StrCmp $0 0 0 wait_for_process
  StrCmp $1 87 check_running wait_failed
  wait_for_process:
  System::Call 'kernel32::WaitForSingleObject(p r0, i 30000) i .r1'
  System::Call 'kernel32::CloseHandle(p r0)'
  StrCmp $1 0 check_running
  wait_failed:
  Call ShowUpdateFailure
  SetErrorLevel 2
  Quit
  check_running:
  !insertmacro WaitForQuit 1
FunctionEnd

Function un.onInit
  !insertmacro WaitForQuit 0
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
!ifdef FFMPEG
  ; loaded at run time for NVENC screen sharing (LGPL; see FFmpeg-LICENSE.txt)
  File "${FFMPEG}\bin\avutil-61.dll"
  File "${FFMPEG}\bin\avcodec-63.dll"
  File "${FFMPEG}\bin\avfilter-12.dll"
  File "${FFMPEG}\bin\avformat-63.dll"
  File "${FFMPEG}\bin\swresample-7.dll"
  File "${FFMPEG}\bin\swscale-10.dll"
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
  Exec '"$INSTDIR\accordance.exe"'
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
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Accordance.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Accordance"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
