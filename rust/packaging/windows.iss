; Windows installer for Polaris Rust, built with Inno Setup 6:
;   ISCC.exe /DAppVersion=0.1.0 /DArchLabel=x86_64 /DArchitectures=x64compatible packaging\windows.iss
; ArchLabel ends up in the file name (x86_64 or aarch64); Architectures is
; x64compatible for x64 and arm64 for the ARM64 build.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef ArchLabel
  #define ArchLabel "x86_64"
#endif
#ifndef Architectures
  #define Architectures "x64compatible"
#endif

[Setup]
AppId={{6D3F9C2E-8A1B-4E7D-9F0C-2B5A7D1E4C83}
AppName=Polaris Rust
AppVersion={#AppVersion}
AppVerName=Polaris Rust {#AppVersion}
AppPublisher=staraepp
AppPublisherURL=https://github.com/staraepp/polaris
AppSupportURL=https://github.com/staraepp/polaris/issues
AppUpdatesURL=https://github.com/staraepp/polaris/releases
VersionInfoVersion={#AppVersion}
VersionInfoProductName=Polaris Rust
VersionInfoDescription=Polaris Rust installer
DefaultDirName={autopf}\Polaris Rust
DefaultGroupName=Polaris Rust
DisableProgramGroupPage=yes
; Per-user by default (no admin prompt); the account dialog can pick all users.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed={#Architectures}
ArchitecturesInstallIn64BitMode={#Architectures}
MinVersion=10.0
OutputDir=..\..\dist
OutputBaseFilename=Polaris-windows-{#ArchLabel}-setup
SetupIconFile=..\polaris-app\assets\polaris.ico
UninstallDisplayIcon={app}\polaris.exe
UninstallDisplayName=Polaris Rust
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\polaris.exe"; DestDir: "{app}"; DestName: "polaris.exe"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Polaris Rust"; Filename: "{app}\polaris.exe"
Name: "{autodesktop}\Polaris Rust"; Filename: "{app}\polaris.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\polaris.exe"; Description: "{cm:LaunchProgram,Polaris Rust}"; Flags: nowait postinstall skipifsilent
