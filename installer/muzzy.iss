#ifndef PayloadDir
  #define PayloadDir "..\..\muzzy-package-minimal"
#endif

#define AppVersion "0.2.0"

[Setup]
AppId={{60680536-4AE4-4BDF-A731-C964C58EE5B2}
AppName=Muzzy
AppVersion={#AppVersion}
AppPublisher=Muzzy
DefaultDirName={localappdata}\Programs\Muzzy
DisableDirPage=no
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\assets\muzzy.ico
UninstallDisplayIcon={app}\muzzy.exe
OutputDir=..\..
OutputBaseFilename=Muzzy-{#AppVersion}-Setup-Windows-x64
WizardStyle=modern
Compression=lzma2/ultra64
SolidCompression=yes
RestartApplications=no

[Tasks]
Name: desktopicon; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#PayloadDir}\muzzy.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PayloadDir}\media\*"; DestDir: "{app}\media"; Flags: ignoreversion recursesubdirs
Source: "..\docs\guide.md"; DestDir: "{app}"; DestName: "Muzzy Guide.md"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Muzzy"; Filename: "{app}\muzzy.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\Muzzy"; Filename: "{app}\muzzy.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\muzzy.exe"; WorkingDir: "{app}"; Description: "Open Muzzy"; Flags: nowait postinstall skipifsilent
