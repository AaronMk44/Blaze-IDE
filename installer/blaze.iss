; Inno Setup 6 script for Blaze's Windows setup file. Build it with build.cmd in the repo
; root, which passes the version from Cargo.toml as /DAppVersion=... and the blaze.exe
; cargo just built as /DBlazeExe=...
;
; Per-user install: no admin prompt, files go to %LOCALAPPDATA%\Programs\Blaze, one Start
; menu entry. Uninstall leaves %APPDATA%\blaze\config.toml alone.

#ifndef AppVersion
  #error Pass the version: ISCC /DAppVersion=x.y.z blaze.iss (build.cmd does this)
#endif
#ifndef BlazeExe
  #error Pass the exe to package: ISCC /DBlazeExe=path\to\blaze.exe (build.cmd does this)
#endif

[Setup]
; Never change the AppId: a newer setup finds the old install by it and updates it.
AppId={{563A3494-C887-443B-8B02-584461EB1BA0}
AppName=Blaze
AppVersion={#AppVersion}
DefaultDirName={autopf}\Blaze
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Blaze holds this mutex while it runs (crates/blaze/src/running.rs). Setup and uninstall
; ask you to close Blaze first. They never close it themselves: that would end your
; running Claude sessions.
AppMutex=Blaze.Running
CloseApplications=no
OutputDir=..\dist
OutputBaseFilename=blaze-setup-{#AppVersion}
SetupIconFile=..\assets\blaze.ico
UninstallDisplayIcon={app}\blaze.exe
UninstallDisplayName=Blaze
WizardStyle=modern
Compression=lzma2
SolidCompression=yes

[Files]
Source: "{#BlazeExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
; The app ID lets Blaze's notifications show under its own name; crates/blaze/src/notify.rs
; (APP_ID) uses the same one. Change both together.
Name: "{autoprograms}\Blaze"; Filename: "{app}\blaze.exe"; AppUserModelID: "Blaze.IDE"

[Run]
Filename: "{app}\blaze.exe"; Description: "Launch Blaze"; Flags: nowait postinstall skipifsilent
