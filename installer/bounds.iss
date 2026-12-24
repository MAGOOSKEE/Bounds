; Bounds installer for Windows (Inno Setup 6.3 or newer).
; Build it with scripts\build_installer.ps1, which stages the files and passes the two values below.

#ifndef AppVersion
  #error AppVersion is not set: build with scripts\build_installer.ps1
#endif
#ifndef StageDir
  #error StageDir is not set: build with scripts\build_installer.ps1
#endif

; Which Windows this setup is for: x64 (also runs on ARM), arm64 or x86 (32-bit Windows only).
#ifndef Arch
  #define Arch "x64"
#endif
#if Arch == "x64"
  #define ArchName "x86_64"
#else
  #define ArchName Arch
#endif

[Setup]
; Never change AppId: it is how an update finds the installed copy.
AppId={{B0D4E5A2-6C1F-4B7E-9A38-5D2C71E0F4A6}
AppName=Bounds
AppVersion={#AppVersion}
AppPublisher=MAGOOSKEE
VersionInfoVersion={#AppVersion}
; Installs for the current user, so no administrator prompt.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Bounds
DisableProgramGroupPage=yes
#if Arch == "x64"
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#elif Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x86os
#endif
MinVersion=10.0
; The single-instance mutex in src\main.rs: Setup asks to close a running Bounds first.
AppMutex=Local\Bounds.SingleInstance
LicenseFile={#StageDir}\LICENSE
SetupIconFile={#StageDir}\bounds.ico
UninstallDisplayIcon={app}\bounds.exe
OutputDir=..\dist
OutputBaseFilename=Bounds-{#AppVersion}-windows-{#ArchName}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
; The desktop shortcut opens the settings window and is called "Configure Bounds".
Name: "desktopicon"; Description: "Put a ""Configure Bounds"" shortcut on the desktop"; GroupDescription: "{cm:AdditionalIcons}"
Name: "startup"; Description: "Start Bounds when I sign in"; GroupDescription: "Start-up:"
Name: "desktopmenu"; Description: "Add ""Configure Bounds"" to the desktop right-click menu"; GroupDescription: "Start-up:"

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Bounds"; Filename: "{app}\bounds.exe"
Name: "{autoprograms}\Configure Bounds"; Filename: "{app}\bounds-settings.exe"
Name: "{autoprograms}\Bounds Recovery (put my icons back)"; Filename: "{app}\bounds-recover.exe"
Name: "{autodesktop}\Configure Bounds"; Filename: "{app}\bounds-settings.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\bounds.exe"; Parameters: "--enable-startup"; Flags: runhidden; Tasks: startup
Filename: "{app}\bounds.exe"; Parameters: "--add-desktop-menu"; Flags: runhidden; Tasks: desktopmenu
Filename: "{app}\bounds.exe"; Description: "{cm:LaunchProgram,Bounds}"; Flags: nowait postinstall skipifsilent
; The app's own updater installs without questions and wants Bounds open again afterwards.
Filename: "{app}\bounds.exe"; Flags: nowait; Check: Relaunch

[UninstallRun]
; Close the running copy, put every desktop icon back, and remove what the app added to Windows.
Filename: "{app}\bounds.exe"; Parameters: "--quit"; Flags: runhidden; RunOnceId: "QuitBounds"
Filename: "{app}\bounds.exe"; Parameters: "--uninstall-cleanup"; Flags: runhidden; RunOnceId: "CleanupBounds"

[Code]
var
  WasRunning: Boolean;

// A running Bounds is closed by Setup and Uninstall themselves (it puts the icons back first), so
// that neither stops at "Bounds is running". True if it was running.
function CloseBounds(Dir: String): Boolean;
var
  Code, I: Integer;
  Window: HWND;
begin
  Result := False;
  Window := FindWindowByWindowName('Bounds Settings');
  if Window <> 0 then
    PostMessage(Window, $0010, 0, 0); // WM_CLOSE
  if CheckForMutexes('Local\Bounds.SingleInstance') and FileExists(AddBackslash(Dir) + 'bounds.exe') then
  begin
    Result := Exec(AddBackslash(Dir) + 'bounds.exe', '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
    for I := 1 to 40 do
    begin
      if not CheckForMutexes('Local\Bounds.SingleInstance') then
        Break;
      Sleep(150);
    end;
  end;
end;

function InitializeSetup: Boolean;
var
  Dir: String;
begin
  Result := True;
  if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{B0D4E5A2-6C1F-4B7E-9A38-5D2C71E0F4A6}_is1', 'InstallLocation', Dir) then
    WasRunning := CloseBounds(Dir);
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  CloseBounds(ExpandConstant('{app}'));
end;

// A silent install starts Bounds again if it closed it, or if asked to.
function Relaunch: Boolean;
begin
  Result := WizardSilent and (WasRunning or (ExpandConstant('{param:RELAUNCH|0}') = '1'));
end;
