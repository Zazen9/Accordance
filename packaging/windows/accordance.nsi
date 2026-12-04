; Windows installer for one user; needs no administrator rights.
; makensis /DVERSION=0.1.0 /DEXE=path\accordance.exe /DOUT=path\setup.exe accordance.nsi
; /DFFMPEG=path\ffmpeg adds FFmpeg's DLLs (get-ffmpeg.ps1), for NVENC screen sharing

Unicode true
!include MUI2.nsh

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

; a running copy stays in the tray after its window closes and locks the program file
!macro WaitForQuit
  check:
  FindWindow $0 "AccordanceTray"
  IntCmp $0 0 clear
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Accordance is running. Right-click its tray icon, choose Quit Accordance, then choose Retry." /SD IDCANCEL IDRETRY check
  SetErrorLevel 2
  Quit
  clear:
!macroend

Function .onInit
  !insertmacro WaitForQuit
FunctionEnd

Function un.onInit
  !insertmacro WaitForQuit
FunctionEnd

Section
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
SectionEnd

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
  DeleteRegKey HKCU "${KEY}"
SectionEnd
