[Setup]
AppId=native.Flow
AppName=Flow
AppVersion=0.1.0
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
OutputBaseFilename=Flow-Setup-0.1.0-x64
Compression=lzma2
[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
[Files]
Source: "target\release\Flow.exe"; DestDir: "{app}"; Flags: ignoreversion
[Icons]
Name: "{autoprograms}\native.\Flow"; Filename: "{app}\Flow.exe"
[Run]
Filename: "{app}\Flow.exe"; Parameters: "--native-register"; Flags: runhidden waituntilterminated
Filename: "{app}\Flow.exe"; Description: "Открыть Flow"; Flags: nowait postinstall skipifsilent
