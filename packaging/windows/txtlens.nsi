; TxtLens Windows installer (NSIS MUI2, branded)
;
; Per-user install: no administrator rights needed, installs to
; %LOCALAPPDATA%\Programs\TxtLens. Silent install: TxtLens-Setup-x.y.z.exe /S
;
; Build (from repo root, after cargo build --release -p txtlens-gpui):
;   makensis /INPUTCHARSET UTF8 packaging\windows\txtlens.nsi
; Override version / source exe:
;   makensis /INPUTCHARSET UTF8 /DAPP_VERSION=1.2.3 /DSOURCE_EXE=C:\path\txtlens-gpui.exe packaging\windows\txtlens.nsi
; Since 0.4.0 the shipped exe is the GPUI build, installed as TxtLens.exe.
; Output: packaging\windows\output\TxtLens-Setup-<version>.exe
;
; Branding assets (regenerate with make_nsis_assets.py):
;   nsis-assets\welcome.bmp  164x314 welcome/finish side banner
;   nsis-assets\header.bmp   150x57  header icon + wordmark

Unicode True
!include "MUI2.nsh"
!include "LogicLib.nsh"

!define APP_NAME "TxtLens"
!ifndef APP_VERSION
  !define APP_VERSION "0.5.4"
!endif
!define APP_PUBLISHER "TxtLens Contributors"
!define APP_EXE "TxtLens.exe"
!ifndef SOURCE_EXE
  !define SOURCE_EXE "..\..\target\release\txtlens-gpui.exe"
!endif
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\TxtLens"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "output\TxtLens-Setup-${APP_VERSION}.exe"
InstallDir "$LOCALAPPDATA\Programs\TxtLens"
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "TxtLens — 大文件秒开的记事本"
VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey "ProductName" "TxtLens"
VIAddVersionKey "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey "FileDescription" "TxtLens Setup"
VIAddVersionKey "FileVersion" "${APP_VERSION}"

; ---------- MUI2 branding ----------
!define MUI_ICON "txtlens.ico"
!define MUI_UNICON "txtlens.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP "nsis-assets\header.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "nsis-assets\header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "nsis-assets\welcome.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "nsis-assets\welcome.bmp"
!define MUI_ABORTWARNING

!define MUI_WELCOMEPAGE_TITLE "欢迎安装 TxtLens ${APP_VERSION}"
!define MUI_WELCOMEPAGE_TEXT "TxtLens 是一款像记事本一样简单、但大文件秒开的文本编辑器：$\r$\n$\r$\n• GB 级日志瞬间打开，能搜、能改$\r$\n• GBK / UTF-8 / UTF-16 自动识别$\r$\n• 多标签页、Markdown 预览、SQL 高亮$\r$\n$\r$\n安装为当前用户目录，无需管理员权限。$\r$\n点击「下一步」继续。"
!define MUI_LICENSEPAGE_TEXT_TOP "TxtLens 以 MIT 许可证开源，请阅读以下许可协议。"
!define MUI_COMPONENTSPAGE_TEXT_TOP "选择要安装的组件。TxtLens 主程序为必选项。"
!define MUI_DIRECTORYPAGE_TEXT_TOP "TxtLens 将安装到以下文件夹。如需更改，请点击「浏览」。"
!define MUI_INSTFILESPAGE_FINISHHEADER_TEXT "安装完成"
!define MUI_INSTFILESPAGE_FINISHHEADER_SUBTEXT "TxtLens 已成功安装到您的电脑。"
!define MUI_FINISHPAGE_TITLE "TxtLens 安装完成"
!define MUI_FINISHPAGE_TEXT "感谢使用 TxtLens。右键任意文本文件，在「打开方式」中即可选择 TxtLens 打开。"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "立即运行 TxtLens"
!define MUI_FINISHPAGE_LINK "访问 TxtLens 开源仓库"
!define MUI_FINISHPAGE_LINK_LOCATION "https://github.com/w0520yb-cyber/txtlens"

!define MUI_UNWELCOMEPAGE_TITLE "卸载 TxtLens"
!define MUI_UNWELCOMEPAGE_TEXT "此向导将从您的电脑移除 TxtLens 及其文件关联注册。您的文档文件不受影响。$\r$\n$\r$\n点击「下一步」继续。"
!define MUI_UNFINISHPAGE_TITLE "TxtLens 已卸载"
!define MUI_UNFINISHPAGE_TEXT "TxtLens 已从您的电脑移除。感谢使用。"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_WELCOME
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

; ---------- Sections ----------
Section "TxtLens 主程序（必选）" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"

  ; Close a running TxtLens before overwriting (upgrade in place).
  nsExec::ExecToLog 'taskkill /IM ${APP_EXE} /F'
  Sleep 300

  File "/oname=${APP_EXE}" "${SOURCE_EXE}"
  File "txtlens.ico"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\TxtLens"
  CreateShortcut "$SMPROGRAMS\TxtLens\TxtLens.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\txtlens.ico"
  CreateShortcut "$SMPROGRAMS\TxtLens\卸载 TxtLens.lnk" "$INSTDIR\Uninstall.exe"

  ; Uninstall entry (per-user, shows in Settings > Apps).
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "TxtLens"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\txtlens.ico"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1

  ; --- Right-click "Open with" registration (always, per-user HKCU).
  ; Only joins the Open-with list; never steals the chosen default app.
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}" "FriendlyAppName" "TxtLens"
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\DefaultIcon" "" "$INSTDIR\txtlens.ico"
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\shell\open\command" "" '"$INSTDIR\${APP_EXE}" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".txt" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".log" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".md" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".markdown" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".json" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".xml" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".csv" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".ini" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".conf" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".cfg" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".yaml" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".yml" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".toml" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".rs" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".py" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".js" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".ts" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".html" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".css" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".sh" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".bat" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".ps1" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".dml" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".ddl" ""
  WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\SupportedTypes" ".sql" ""
  WriteRegStr HKCU "Software\Classes\TxtLens.TextFile" "" "TxtLens Text File"
  WriteRegStr HKCU "Software\Classes\TxtLens.TextFile\DefaultIcon" "" "$INSTDIR\txtlens.ico"
  WriteRegStr HKCU "Software\Classes\TxtLens.TextFile\shell\open\command" "" '"$INSTDIR\${APP_EXE}" "%1"'
  WriteRegStr HKCU "Software\Classes\.txt\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.log\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.md\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.markdown\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.json\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.xml\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.csv\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.ini\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.conf\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.cfg\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.yaml\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.yml\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.toml\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.rs\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.py\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.js\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.ts\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.html\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.css\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.sh\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.bat\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.ps1\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.dml\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.ddl\OpenWithProgids" "TxtLens.TextFile" ""
  WriteRegStr HKCU "Software\Classes\.sql\OpenWithProgids" "TxtLens.TextFile" ""
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd

Section "桌面快捷方式" SecDesktop
  CreateShortcut "$DESKTOP\TxtLens.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\txtlens.ico"
SectionEnd

Section /o "默认用 TxtLens 打开 .txt / .log / .md" SecAssoc
  ; Optional (unchecked by default): write extension defaults.
  ; A user's explicit UserChoice still wins on Windows 10/11.
  WriteRegStr HKCU "Software\Classes\.txt" "" "TxtLens.TextFile"
  WriteRegStr HKCU "Software\Classes\.log" "" "TxtLens.TextFile"
  WriteRegStr HKCU "Software\Classes\.md" "" "TxtLens.TextFile"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd

LangString DESC_SecMain ${LANG_SIMPCHINESE} "TxtLens 编辑器主程序、开始菜单快捷方式与右键「打开方式」注册。"
LangString DESC_SecDesktop ${LANG_SIMPCHINESE} "在桌面创建 TxtLens 快捷方式。"
LangString DESC_SecAssoc ${LANG_SIMPCHINESE} "将 .txt、.log、.md 的默认打开方式设为 TxtLens（默认不勾选）。"
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} $(DESC_SecMain)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} $(DESC_SecDesktop)
  !insertmacro MUI_DESCRIPTION_TEXT ${SecAssoc} $(DESC_SecAssoc)
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; ---------- Uninstaller ----------
Section "Uninstall"
  nsExec::ExecToLog 'taskkill /IM ${APP_EXE} /F'
  Sleep 300

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\txtlens.ico"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$DESKTOP\TxtLens.lnk"
  Delete "$SMPROGRAMS\TxtLens\TxtLens.lnk"
  Delete "$SMPROGRAMS\TxtLens\卸载 TxtLens.lnk"
  RMDir "$SMPROGRAMS\TxtLens"

  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\Classes\Applications\${APP_EXE}"
  DeleteRegKey HKCU "Software\Classes\TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.txt\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.log\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.md\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.markdown\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.json\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.xml\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.csv\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.ini\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.conf\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.cfg\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.yaml\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.yml\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.toml\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.rs\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.py\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.js\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.ts\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.html\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.css\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.sh\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.bat\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.ps1\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.dml\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.ddl\OpenWithProgids" "TxtLens.TextFile"
  DeleteRegValue HKCU "Software\Classes\.sql\OpenWithProgids" "TxtLens.TextFile"
  ; Remove optional default associations only if they still point to us.
  ReadRegStr $0 HKCU "Software\Classes\.txt" ""
  ${If} $0 == "TxtLens.TextFile"
    DeleteRegValue HKCU "Software\Classes\.txt" ""
  ${EndIf}
  ReadRegStr $0 HKCU "Software\Classes\.log" ""
  ${If} $0 == "TxtLens.TextFile"
    DeleteRegValue HKCU "Software\Classes\.log" ""
  ${EndIf}
  ReadRegStr $0 HKCU "Software\Classes\.md" ""
  ${If} $0 == "TxtLens.TextFile"
    DeleteRegValue HKCU "Software\Classes\.md" ""
  ${EndIf}
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
SectionEnd
