; Preview package built with MinGW + NSIS. The MSVC release uses setup.iss.
Unicode true
!ifndef PREVIEW_VERSION
!define PREVIEW_VERSION "0.3.0"
!endif
RequestExecutionLevel user
ManifestDPIAware true
!ifdef NATIVE_BUNDLE
SetCompress off
!else
SetCompressor /SOLID lzma
!endif
!include "MUI2.nsh"
!include "x64.nsh"
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\native.Flow.Preview_is1"
!ifndef PROGRAM
!define PROGRAM "target\x86_64-pc-windows-gnu\release"
!endif
Name "Flow Preview"
Caption "native. / Flow"
OutFile "dist\Flow-Preview-Setup-${PREVIEW_VERSION}-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\native\Flow Preview"
!define MUI_ICON "assets\mark.ico"
!define MUI_UNICON "assets\mark.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "assets\setup-side.bmp"
!define MUI_WELCOMEPAGE_TITLE "Flow"
!define MUI_WELCOMEPAGE_TEXT "Копирование и перенос файлов для Windows 11.$\r$\n$\r$\nПриложение установится для текущего пользователя. $\r$\n$\r$\nПеред обновлением закройте Flow."
!define MUI_FINISHPAGE_RUN "$INSTDIR\Flow.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Открыть Flow"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "Нужна 64-разрядная версия Windows 11."
    Abort
  ${EndIf}
FunctionEnd
Section
  SetRegView 64
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File "${PROGRAM}\Flow.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  File /oname=gpui-apache.txt "vendor\native-desktop\LICENSE"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "${ARP}" "DisplayName" "Flow Preview"
  WriteRegStr HKCU "${ARP}" "DisplayVersion" "${PREVIEW_VERSION}"
  WriteRegStr HKCU "${ARP}" "DisplayIcon" "$INSTDIR\Flow.exe"
  WriteRegStr HKCU "${ARP}" "Publisher" "native."
  WriteRegStr HKCU "${ARP}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${ARP}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  CreateDirectory "$SMPROGRAMS\native."
  CreateShortcut "$SMPROGRAMS\native.\Flow Preview.lnk" "$INSTDIR\Flow.exe"
  ClearErrors
  ExecWait '"$INSTDIR\Flow.exe" --native-register' $0
  IfErrors failed
  StrCmp $0 0 ok
  failed:
    MessageBox MB_OK|MB_ICONSTOP "Не удалось подключить Flow. Проверьте установку приложения."
    Abort
  ok:
  CreateDirectory "$SENDTO"
  CreateShortcut "$SENDTO\Flow Preview.lnk" "$INSTDIR\Flow.exe" "--send-to"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\native.Flow.Preview" "" "Вставить через Flow"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\native.Flow.Preview" "Icon" "$INSTDIR\Flow.exe"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\native.Flow.Preview\command" "" '"$INSTDIR\Flow.exe" --paste-here "%V\."'
SectionEnd
Section "Uninstall"
  SetRegView 64
  SetShellVarContext current
  ClearErrors
  Delete "$INSTDIR\Flow.exe"
  IfErrors 0 +3
  MessageBox MB_OK|MB_ICONSTOP "Закройте Flow и повторите удаление."
  Abort
  Delete "$SENDTO\Flow Preview.lnk"
  DeleteRegKey HKCU "Software\Classes\Directory\Background\shell\native.Flow.Preview"
  Delete "$INSTDIR\gpui-apache.txt"
  Delete "$SMPROGRAMS\native.\Flow Preview.lnk"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${ARP}"
SectionEnd
