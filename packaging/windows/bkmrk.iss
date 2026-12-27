[Setup]
AppId={{DD118EFF-80F4-4BCD-B3DE-777251F62D54}
AppName=bkmrk
AppVersion={#AppVersion}
DefaultDirName={autopf}\bkmrk
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\icon.ico
UninstallDisplayIcon={app}\bkmrk.exe
OutputDir=..\..\dist
OutputBaseFilename=bkmrk-setup-{#AppVersion}-x64

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "..\..\target\release\bkmrk.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\bkmrk"; Filename: "{app}\bkmrk.exe"
Name: "{autodesktop}\bkmrk"; Filename: "{app}\bkmrk.exe"; Tasks: desktopicon
