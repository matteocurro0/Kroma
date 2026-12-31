; Kroma's Windows installer (NSIS 3, Unicode).
; Build: makensis -DVERSION=0.3.0.0 -DARCH=x64 -DEXE=path\to\kroma.exe -DLIB=libraries -DOUT=Kroma-setup.exe kroma.nsi
; Installs for the current user only, so no administrator prompt: into
; %LOCALAPPDATA%\Programs\Kroma, with a Start menu entry, an optional desktop shortcut and an
; entry in Settings > Apps for uninstalling. Settings and edits are never touched by the
; uninstaller (edits live beside the photos; settings in %APPDATA%\Kroma).

Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !error "Pass -DVERSION=w.x.y.z"
!endif
!ifndef ARCH
  !define ARCH "x64"
!endif
!ifndef EXE
  !error "Pass -DEXE=path to kroma.exe"
!endif
!ifndef LIB
  !error "Pass -DLIB=the folder tools/librerie_reti.py filled"
!endif
!ifndef OUT
  !define OUT "Kroma-${VERSION}-windows-${ARCH}-setup.exe"
!endif

!define ID "io.github.matteocurro0.kroma"
!define DISINSTALLA "Software\Microsoft\Windows\CurrentVersion\Uninstall\${ID}"

Name "Kroma"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Kroma"
InstallDirRegKey HKCU "Software\${ID}" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "Kroma ${VERSION}"

VIProductVersion "${VERSION}"
VIAddVersionKey /LANG=0 "ProductName" "Kroma"
VIAddVersionKey /LANG=0 "FileDescription" "Kroma installer"
VIAddVersionKey /LANG=0 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=0 "LegalCopyright" "MIT OR Apache-2.0"

!define MUI_ICON "..\..\app\icons\kroma.ico"
!define MUI_UNICON "..\..\app\icons\kroma.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\kroma.exe"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE-MIT"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; The app's languages that NSIS has (Bengali falls back to English).
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Italian"
!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "PortugueseBR"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "Hindi"
!insertmacro MUI_RESERVEFILE_LANGDLL

LangString SezApp ${LANG_ENGLISH} "Kroma"
LangString SezApp ${LANG_ITALIAN} "Kroma"
LangString SezApp ${LANG_SPANISH} "Kroma"
LangString SezApp ${LANG_FRENCH} "Kroma"
LangString SezApp ${LANG_PORTUGUESEBR} "Kroma"
LangString SezApp ${LANG_SIMPCHINESE} "Kroma"
LangString SezApp ${LANG_HINDI} "Kroma"
LangString SezDesktop ${LANG_ENGLISH} "Desktop shortcut"
LangString SezDesktop ${LANG_ITALIAN} "Collegamento sul desktop"
LangString SezDesktop ${LANG_SPANISH} "Acceso directo en el escritorio"
LangString SezDesktop ${LANG_FRENCH} "Raccourci sur le bureau"
LangString SezDesktop ${LANG_PORTUGUESEBR} "Atalho na área de trabalho"
LangString SezDesktop ${LANG_SIMPCHINESE} "桌面快捷方式"
LangString SezDesktop ${LANG_HINDI} "डेस्कटॉप शॉर्टकट"
LangString InEsecuzione ${LANG_ENGLISH} "Kroma is running. Close it, then press OK."
LangString InEsecuzione ${LANG_ITALIAN} "Kroma è aperto. Chiudilo, poi premi OK."
LangString InEsecuzione ${LANG_SPANISH} "Kroma está abierto. Ciérralo y pulsa Aceptar."
LangString InEsecuzione ${LANG_FRENCH} "Kroma est ouvert. Fermez-le, puis cliquez sur OK."
LangString InEsecuzione ${LANG_PORTUGUESEBR} "O Kroma está aberto. Feche-o e clique em OK."
LangString InEsecuzione ${LANG_SIMPCHINESE} "Kroma 正在运行。请先关闭它，然后点击“确定”。"
LangString InEsecuzione ${LANG_HINDI} "Kroma चल रहा है। इसे बंद करें, फिर OK दबाएँ।"

Function .onInit
  !insertmacro MUI_LANGDLL_DISPLAY
FunctionEnd

; kroma.exe is locked while it runs: ask instead of failing halfway.
!macro AttendiChiusura
  ClearErrors
  attendi:
    Delete "$INSTDIR\kroma.exe"
    IfErrors 0 +3
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "$(InEsecuzione)" IDOK attendi
      Abort
!macroend

Section "!$(SezApp)" SecApp
  SectionIn RO
  SetOutPath "$INSTDIR"
  IfFileExists "$INSTDIR\kroma.exe" 0 +2
    !insertmacro AttendiChiusura
  File "/oname=kroma.exe" "${EXE}"
  File "..\..\LICENSE-MIT"
  File "..\..\LICENSE-APACHE"
  File "..\..\NOTICE"
  ; What runs the neural networks, put there by tools/librerie_reti.py.
  File /r "${LIB}\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortcut "$SMPROGRAMS\Kroma.lnk" "$INSTDIR\kroma.exe"

  WriteRegStr HKCU "Software\${ID}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${DISINSTALLA}" "DisplayName" "Kroma"
  WriteRegStr HKCU "${DISINSTALLA}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${DISINSTALLA}" "DisplayIcon" "$INSTDIR\kroma.exe"
  WriteRegStr HKCU "${DISINSTALLA}" "Publisher" "Kroma"
  WriteRegStr HKCU "${DISINSTALLA}" "URLInfoAbout" "https://github.com/matteocurro0/kroma"
  WriteRegStr HKCU "${DISINSTALLA}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${DISINSTALLA}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${DISINSTALLA}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${DISINSTALLA}" "NoModify" 1
  WriteRegDWORD HKCU "${DISINSTALLA}" "NoRepair" 1
SectionEnd

Section "$(SezDesktop)" SecDesktop
  CreateShortcut "$DESKTOP\Kroma.lnk" "$INSTDIR\kroma.exe"
SectionEnd

Section "Uninstall"
  !insertmacro AttendiChiusura
  Delete "$INSTDIR\LICENSE-MIT"
  Delete "$INSTDIR\LICENSE-APACHE"
  Delete "$INSTDIR\NOTICE"
  Delete "$INSTDIR\onnxruntime.dll"
  Delete "$INSTDIR\onnxruntime_providers_webgpu.dll"
  Delete "$INSTDIR\dxcompiler.dll"
  Delete "$INSTDIR\D3D12\D3D12Core.dll"
  RMDir "$INSTDIR\D3D12"
  Delete "$INSTDIR\LICENSE-onnxruntime.txt"
  Delete "$INSTDIR\ThirdPartyNotices-onnxruntime.txt"
  Delete "$INSTDIR\ThirdPartyNotices-webgpu.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Kroma.lnk"
  Delete "$DESKTOP\Kroma.lnk"
  DeleteRegKey HKCU "${DISINSTALLA}"
  DeleteRegKey HKCU "Software\${ID}"
SectionEnd
