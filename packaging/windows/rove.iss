; The Windows installer, for Inno Setup 6. build.ps1 passes Version, Build and OutputDir.
; It installs for the current user alone, so Windows asks for no administrator.

[Setup]
; Never change this: it is how an update finds the installed version.
AppId={{FACC7685-F42B-43EB-BFAB-0CA910D58C33}
AppName=Rove
AppVersion={#Version} (build {#Build})
AppPublisher=Rove
AppPublisherURL=https://github.com/Barknwoof/rove
VersionInfoVersion={#Version}.{#Build}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Rove
DisableProgramGroupPage=yes
DisableDirPage=auto
MinVersion=10.0.17763
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SourceDir=..\..
OutputDir={#OutputDir}
OutputBaseFilename=Rove-{#Version}-build{#Build}-windows-x64-setup
SetupIconFile=packaging\icon\rove.ico
UninstallDisplayIcon={app}\rove.exe
UninstallDisplayName=Rove
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; Ends a running Rove before it is replaced.
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "target\windows-package\rove.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "target\notices\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Rove"; Filename: "{app}\rove.exe"
Name: "{autodesktop}\Rove"; Filename: "{app}\rove.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\rove.exe"; Description: "{cm:LaunchProgram,Rove}"; Flags: nowait postinstall skipifsilent

; Nothing removes the library in %LOCALAPPDATA%\Rove: uninstalling must not cost anyone their play history.
