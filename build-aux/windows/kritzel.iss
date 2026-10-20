; Inno Setup script for the Windows installer of Kritzel.
;
; Build the folder first with build-aux/windows/bundle.sh, then, from the
; repository root:
;   iscc /DVersion=0.0.0 build-aux/windows/kritzel.iss
; The installer is written to dist-installer/.
;
; Inno Setup is free software (modified BSD license). Not tested on a real
; Windows machine yet.

#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
; Identifies the installation for updates and uninstalling. Never change it.
AppId={{587E4D57-B531-4BA9-8746-73A749978D7F}
AppName=Kritzel
AppVersion={#Version}
AppPublisher=Kritzel contributors
AppPublisherURL=https://github.com/datend3nker/Kritzel
DefaultDirName={autopf}\Kritzel
DefaultGroupName=Kritzel
; Installs for the current user unless the user picks all users.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\..\dist\LICENSE
OutputDir=..\..\dist-installer
OutputBaseFilename=kritzel-{#Version}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\bin\kritzel.exe

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\..\dist\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{group}\Kritzel"; Filename: "{app}\bin\kritzel.exe"
Name: "{autodesktop}\Kritzel"; Filename: "{app}\bin\kritzel.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\bin\kritzel.exe"; Description: "{cm:LaunchProgram,Kritzel}"; Flags: nowait postinstall skipifsilent
