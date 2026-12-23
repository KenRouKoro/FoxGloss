Unicode true
RequestExecutionLevel user
ManifestSupportedOS all
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "WinVer.nsh"
!include "x64.nsh"
!include "WordFunc.nsh"

!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\FoxGloss"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"
Name "FoxGloss"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\FoxGloss"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "FoxGloss"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "FoxGloss Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "FoxDenLab"
VIAddVersionKey "LegalCopyright" "FoxDenLab"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${LICENSE_RTF}"
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\FoxGloss.exe"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "Japanese"
!insertmacro MUI_LANGUAGE "Korean"
!insertmacro MUI_LANGUAGE "Russian"

!macro Messages LANG os msi newer busy
  LangString WrongOS ${LANG} "${os}"
  LangString HasMSI ${LANG} "${msi}"
  LangString NewerVersion ${LANG} "${newer}"
  LangString FileInUse ${LANG} "${busy}"
!macroend
!insertmacro Messages ${LANG_ENGLISH} "Requires 64-bit Windows 10 or later." "Uninstall the MSI version of FoxGloss first." "A newer version is installed." "Quit FoxGloss from the tray, then try again."
!insertmacro Messages ${LANG_SIMPCHINESE} "需要 64 位 Windows 10 或更高版本。" "请先卸载 MSI 版 FoxGloss。" "已安装更高版本。" "请从系统托盘退出 FoxGloss 后重试。"
!insertmacro Messages ${LANG_JAPANESE} "64 ビット版 Windows 10 以降が必要です。" "先に MSI 版 FoxGloss をアンインストールしてください。" "新しいバージョンがインストールされています。" "トレイから FoxGloss を終了して再試行してください。"
!insertmacro Messages ${LANG_KOREAN} "64비트 Windows 10 이상이 필요합니다." "먼저 MSI 버전의 FoxGloss를 제거하세요." "최신 버전이 이미 설치되어 있습니다." "트레이에서 FoxGloss를 종료한 후 다시 시도하세요."
!insertmacro Messages ${LANG_RUSSIAN} "Требуется 64-разрядная Windows 10 или новее." "Сначала удалите MSI-версию FoxGloss." "Уже установлена более новая версия." "Закройте FoxGloss в системном трее и повторите попытку."

!macro StopSetup message
  MessageBox MB_OK|MB_ICONSTOP "${message}" /SD IDOK
  SetErrorLevel 1
  Abort
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    !insertmacro StopSetup "$(WrongOS)"
  ${EndIf}
  SetRegView 64
  SetShellVarContext current
  ReadRegStr $0 HKCU "Software\FoxDenLab\FoxGloss" "MsiInstallLocation"
  ${If} $0 != ""
    !insertmacro StopSetup "$(HasMSI)"
  ${EndIf}
  ReadRegStr $0 HKCU "${ARP}" "InstallLocation"
  ${If} $0 != ""
    StrCpy $INSTDIR $0
    ReadRegStr $0 HKCU "${ARP}" "DisplayVersion"
    ${VersionCompare} "$0" "${VERSION}" $1
    ${If} $1 = 1
      !insertmacro StopSetup "$(NewerVersion)"
    ${EndIf}
  ${EndIf}
FunctionEnd

!macro CheckInUse
  ${If} ${FileExists} "$INSTDIR\FoxGloss.exe"
    ClearErrors
    FileOpen $0 "$INSTDIR\FoxGloss.exe" a
    ${If} ${Errors}
      !insertmacro StopSetup "$(FileInUse)"
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Section
  !insertmacro CheckInUse
  SetOutPath "$INSTDIR"
  File /r "${PAYLOAD}\*"
  !ifndef OFFLINE
    ReadRegDWORD $0 HKCU "${ARP}" "Offline"
    ${If} $0 = 1
      Delete "$INSTDIR\licenses\ThirdPartyNotices.txt"
    ${EndIf}
  !endif
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\FoxGloss.lnk" "$INSTDIR\FoxGloss.exe"
  WriteRegStr HKCU "${ARP}" "DisplayName" "FoxGloss"
  WriteRegStr HKCU "${ARP}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${ARP}" "Publisher" "FoxDenLab"
  WriteRegStr HKCU "${ARP}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${ARP}" "DisplayIcon" "$INSTDIR\FoxGloss.exe"
  WriteRegStr HKCU "${ARP}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${ARP}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKCU "${ARP}" "URLInfoAbout" "https://github.com/KenRouKoro/FoxGloss"
  WriteRegDWORD HKCU "${ARP}" "NoModify" 1
  WriteRegDWORD HKCU "${ARP}" "NoRepair" 1
  WriteRegDWORD HKCU "${ARP}" "EstimatedSize" ${SIZE_KIB}
  !ifdef OFFLINE
    WriteRegDWORD HKCU "${ARP}" "Offline" 1
  !else
    WriteRegDWORD HKCU "${ARP}" "Offline" 0
  !endif
SectionEnd

Section "Uninstall"
  SetRegView 64
  SetShellVarContext current
  ReadRegStr $0 HKCU "${ARP}" "InstallLocation"
  ${If} $0 != $INSTDIR
    SetErrorLevel 1
    Abort
  ${EndIf}
  !insertmacro CheckInUse
  ReadRegStr $0 HKCU "${RUN}" "FoxGloss.Desktop"
  ${If} $0 == '"$INSTDIR\FoxGloss.exe"'
    DeleteRegValue HKCU "${RUN}" "FoxGloss.Desktop"
  ${EndIf}
  Delete "$SMPROGRAMS\FoxGloss.lnk"
  !include "${DELETE_FILES}"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR\licenses\FoxUI-nsh"
  RMDir "$INSTDIR\licenses"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${ARP}"
SectionEnd
