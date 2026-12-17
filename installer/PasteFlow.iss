#define MyAppName "PasteFlow"
#define MyAppPublisher "Msg-Lbo"
#define MyAppExeName "PasteFlow.exe"
#ifndef MyAppVersion
  #define MyAppVersion "1.2.2"
#endif

[Setup]
AppId={{E23E4D88-91B2-43A1-A470-173F86BF6536}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL=https://github.com/Msg-Lbo/PasteFlow
AppSupportURL=https://github.com/Msg-Lbo/PasteFlow/issues
AppUpdatesURL=https://github.com/Msg-Lbo/PasteFlow/releases
VersionInfoVersion={#MyAppVersion}.0
DefaultDirName={localappdata}\Programs\PasteFlow
DefaultGroupName=PasteFlow
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=PasteFlow-Setup-{#MyAppVersion}-x64
SetupIconFile=..\assets\PasteFlow.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
LicenseFile=..\LICENSE
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
SetupLogging=yes
AppMutex=Local\PasteFlow.SingleInstance

[Languages]
Name: "chinesesimplified"; MessagesFile: "languages\ChineseSimplified.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加任务："; Flags: unchecked
Name: "startup"; Description: "登录 Windows 后自动启动 PasteFlow"; GroupDescription: "附加任务："; Flags: unchecked

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\PasteFlow"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\卸载 PasteFlow"; Filename: "{uninstallexe}"
Name: "{autodesktop}\PasteFlow"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "PasteFlow"; ValueData: """{app}\{#MyAppExeName}"" --background"; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--background"; Description: "启动 PasteFlow"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--restore-native-clipboard"; Flags: runhidden waituntilterminated; RunOnceId: "RestoreNativeClipboardSettings"
