[Setup]
AppId=native.Flow
AppName=Flow
AppVersion=0.3.1
AppPublisher=native.
DefaultDirName={localappdata}\Programs\native\Flow
DefaultGroupName=native.
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
WizardStyle=modern
WizardImageFile=assets\setup-side.bmp
WizardSmallImageFile=assets\setup-mark.bmp
DisableWelcomePage=no
CloseApplications=yes
RestartApplications=no
SetupIconFile=assets\mark.ico
UninstallDisplayIcon={app}\Flow.exe
OutputDir=dist
OutputBaseFilename=Flow-Setup-0.3.1-x64
Compression=lzma2
[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
[Files]
Source: "vendor\native-ui\src\gpui_kit\INPUT-LICENSE"; DestDir: "{app}"; DestName: "gpui-apache.txt"; Flags: ignoreversion
Source: "vendor\native-ui\icons\LICENSE"; DestDir: "{app}"; DestName: "fluent-icons-mit.txt"; Flags: ignoreversion
Source: "target\release\Flow.exe"; DestDir: "{app}"; Flags: ignoreversion
[Icons]
Name: "{autoprograms}\native.\Flow"; Filename: "{app}\Flow.exe"
Name: "{userappdata}\Microsoft\Windows\SendTo\Flow"; Filename: "{app}\Flow.exe"; Parameters: "--send-to"
[Registry]
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\native.Flow"; ValueType: string; ValueData: "Вставить через Flow"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\native.Flow"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\Flow.exe"
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\native.Flow\command"; ValueType: string; ValueData: """{app}\Flow.exe"" --paste-here ""%V\."""
[Run]
Filename: "{app}\Flow.exe"; Parameters: "--native-register"; Flags: runhidden waituntilterminated
Filename: "{app}\Flow.exe"; Description: "Открыть Flow"; Flags: nowait postinstall skipifsilent
