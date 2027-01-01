; Inno Setup 6 script for Rusty Dial.
; Build with installer\build-installer.ps1 (it passes AppVersion and IconFile).

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef IconFile
  #error IconFile must point to the generated rusty-dial.ico (run build-installer.ps1)
#endif

#define AppName "Rusty Dial"
#define AppExe "rusty-dial.exe"
#define AppId "RustyDial"
#define DaemonMutex "RustyDial.Daemon.6f1c2e"
#define SettingsMutex "RustyDial.Settings.6f1c2e"

[Setup]
AppId={{D43EB9E0-45E0-4E51-9645-B403CA86672A}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=The Rusty Dial contributors
AppPublisherURL=https://github.com/eladavron/rusty-dial
AppSupportURL=https://github.com/eladavron/rusty-dial/issues
AppUpdatesURL=https://github.com/eladavron/rusty-dial/releases
AppComments=Remaps the Logitech MX Creative Dialpad over HID++ 2.0. Unofficial; not affiliated with Logitech.
VersionInfoVersion={#AppVersion}
VersionInfoDescription={#AppName} Setup
; Per-user install into %LOCALAPPDATA%\Programs: no administrator rights needed.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
DefaultGroupName={#AppName}
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
WizardStyle=modern
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
OutputDir=..\dist
OutputBaseFilename=RustyDial-Setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
SetupLogging=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
english.AutoStartTask=Start {#AppName} automatically when I sign in to Windows
english.LaunchNow=Launch {#AppName} now
english.StoppingApp=Closing the running {#AppName} and releasing the dialpad...
english.StillRunning={#AppName} is still running. Quit it from its tray icon menu, then try again.
english.CloseSettings=Please close the {#AppName} Settings window, then click OK.
english.RemoveUserData=Also delete your {#AppName} settings (config.toml) and log files?

[Tasks]
Name: "autostart"; Description: "{cm:AutoStartTask}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\AI_NOTICE.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY-LICENSES.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; Comment: "Dialpad remapper (tray app and settings)"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; Same value the app's own "Start with Windows" toggle writes (auto-launch crate).
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#AppId}"; ValueData: """{app}\{#AppExe}"" --minimized"; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchNow}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}"

[Code]
procedure InitializeWizard();
begin
  { The modern wizard draws themed check boxes flush with the list edge, clipping their left border. }
  WizardForm.TasksList.Offset := WizardForm.TasksList.Offset + ScaleX(3);
  WizardForm.RunList.Offset := WizardForm.RunList.Offset + ScaleX(3);
end;

function WaitForExit(MutexName: String; TimeoutMs: Integer): Boolean;
var
  Waited: Integer;
begin
  Waited := 0;
  while CheckForMutexes(MutexName) and (Waited < TimeoutMs) do
  begin
    Sleep(200);
    Waited := Waited + 200;
  end;
  Result := not CheckForMutexes(MutexName);
end;

{ Asks a running tray app (or --listen session) to release the device and exit. }
function StopRunningApp(ExePath: String): Boolean;
var
  ResultCode: Integer;
begin
  if CheckForMutexes('{#DaemonMutex}') and FileExists(ExePath) then
    Exec(ExePath, '--quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := WaitForExit('{#DaemonMutex}', 10000);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if CheckForMutexes('{#DaemonMutex}') then
  begin
    WizardForm.PreparingLabel.Caption := CustomMessage('StoppingApp');
    WizardForm.PreparingLabel.Visible := True;
    if not StopRunningApp(ExpandConstant('{app}\{#AppExe}')) then
      Result := CustomMessage('StillRunning');
  end;
end;

function InitializeUninstall(): Boolean;
begin
  Result := StopRunningApp(ExpandConstant('{app}\{#AppExe}'));
  if not Result then
  begin
    MsgBox(CustomMessage('StillRunning'), mbError, MB_OK);
    Exit;
  end;
  while CheckForMutexes('{#SettingsMutex}') do
  begin
    if UninstallSilent then
      Break;
    if MsgBox(CustomMessage('CloseSettings'), mbInformation, MB_OKCANCEL) = IDCANCEL then
    begin
      Result := False;
      Exit;
    end;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    { The app's own toggle may have created these even if the installer task was unchecked. }
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#AppId}');
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', '{#AppId}');

    if (not UninstallSilent) and
       (MsgBox(CustomMessage('RemoveUserData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES) then
    begin
      DelTree(ExpandConstant('{userappdata}\{#AppId}'), True, True, True);
      DelTree(ExpandConstant('{localappdata}\{#AppId}'), True, True, True);
    end;
  end;
end;
