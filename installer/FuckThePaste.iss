#define MyAppName "FuckThePaste"
#define MyAppPublisher "Msg-Lbo"
#define MyAppExeName "FuckThePaste.exe"
#ifndef MyAppVersion
  #define MyAppVersion "1.2.4"
#endif

[Setup]
AppId={{E23E4D88-91B2-43A1-A470-173F86BF6536}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL=https://github.com/Msg-Lbo/FuckThePaste
AppSupportURL=https://github.com/Msg-Lbo/FuckThePaste/issues
AppUpdatesURL=https://github.com/Msg-Lbo/FuckThePaste/releases
VersionInfoVersion={#MyAppVersion}.0
DefaultDirName={localappdata}\Programs\FuckThePaste
DefaultGroupName=FuckThePaste
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=FuckThePaste-Setup-{#MyAppVersion}-x64
SetupIconFile=..\assets\FuckThePaste.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
LicenseFile=..\LICENSE
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
SetupLogging=yes
AppMutex=Local\FuckThePaste.SingleInstance

[Languages]
Name: "chinesesimplified"; MessagesFile: "languages\ChineseSimplified.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加任务："; Flags: unchecked
Name: "startup"; Description: "登录 Windows 后自动启动 FuckThePaste"; GroupDescription: "附加任务："; Flags: unchecked

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\FuckThePaste"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\卸载 FuckThePaste"; Filename: "{uninstallexe}"
Name: "{autodesktop}\FuckThePaste"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "FuckThePaste"; ValueData: """{app}\{#MyAppExeName}"" --background"; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--background"; Description: "启动 FuckThePaste"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--restore-native-clipboard"; Flags: runhidden waituntilterminated; RunOnceId: "RestoreNativeClipboardSettings"
