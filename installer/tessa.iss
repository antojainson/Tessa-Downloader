; The Windows setup program. Build the app first:
;     cargo run --release --example package      (in the rust folder)
;     iscc installer\tessa.iss

[Setup]
AppId={{8B3E2B1C-6F0A-4C52-9D7E-2A61E5C4B9F3}
AppName=Tessa Downloader
AppVersion=1.2
AppPublisher=antojainson
AppPublisherURL=https://github.com/antojainson/Tessa-Downloader
; Installed for this user only, so no administrator is needed, and the app can
; keep its settings and update its downloader beside itself.
DefaultDirName={localappdata}\Programs\Tessa Downloader
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
LicenseFile=..\LICENSE
SetupIconFile=..\rust\assets\logo.ico
UninstallDisplayIcon={app}\Tessa Downloader.exe
OutputDir=..\release
OutputBaseFilename=Tessa-Downloader-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: desktopicon; Description: "Create a desktop shortcut"

[Files]
Source: "..\rust\dist\*"; DestDir: "{app}"; Excludes: "history.tsv,settings.txt"; Flags: recursesubdirs ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"

[Registry]
; The app adds these so the browser extension can open it. Removed with the app.
Root: HKCU; Subkey: "Software\Google\Chrome\NativeMessagingHosts\app.tessa.downloader"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Edge\NativeMessagingHosts\app.tessa.downloader"; Flags: dontcreatekey uninsdeletekey

Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Tessa Downloader"; Flags: dontcreatekey uninsdeletevalue

[Icons]
Name: "{autoprograms}\Tessa Downloader"; Filename: "{app}\Tessa Downloader.exe"
Name: "{autodesktop}\Tessa Downloader"; Filename: "{app}\Tessa Downloader.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Tessa Downloader.exe"; Description: "Open Tessa Downloader"; Flags: nowait postinstall skipifsilent
