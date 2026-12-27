; Installs OCD for all users. It goes to Program Files, because the helper that runs
; as administrator must be where only administrators can change it.
; usage: iscc /DVersion=1.2.3 /DFrom=folder-with-the-programs ocd.iss
#define Name "OCD"
#ifndef Version
  #error Say /DVersion=1.2.3
#endif
#ifndef From
  #error Say /DFrom=folder
#endif

[Setup]
AppId={{8E0B5F63-3C0D-4C52-9B7E-6B1F0C9C2D11}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name}
AppPublisher={#Name}
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
DisableDirPage=auto
DisableReadyPage=yes
PrivilegesRequired=admin
; Windows 10, version 1809
MinVersion=10.0.17763
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=ocd-setup
SetupIconFile=..\crates\ocd.ico
UninstallDisplayIcon={app}\ocd-window.exe
VersionInfoVersion={#Version}
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes
; The notes about apps belong to the person who installs and uninstalls OCD.
UsedUserAreasWarning=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "{#From}\ocd-window.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#From}\ocd-catcher.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#From}\ocd-admin.exe"; DestDir: "{app}"; Flags: ignoreversion
; Without it, Windows cannot pass our questions on to winget.
Source: "{#From}\Microsoft.Management.Deployment.winmd"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#From}\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\ocd-window.exe"

[Registry]
; A double click on a backup opens it.
Root: HKA; Subkey: "Software\Classes\.ocdbackup"; ValueType: string; ValueName: ""; ValueData: "{#Name}.Backup"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\{#Name}.Backup"; ValueType: string; ValueName: ""; ValueData: "{#Name} backup"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\{#Name}.Backup\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\ocd-window.exe,0"
Root: HKA; Subkey: "Software\Classes\{#Name}.Backup\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\ocd-window.exe"" --open ""%1"""

[Run]
; After an update, the catcher goes on if it was on before.
Filename: "{app}\ocd-catcher.exe"; Flags: nowait runasoriginaluser; Check: IsNoticing
Filename: "{app}\ocd-window.exe"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[Code]
const
  Run = 'Software\Microsoft\Windows\CurrentVersion\Run';
  RunOnce = 'Software\Microsoft\Windows\CurrentVersion\RunOnce';
  Notes = 'Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{#Name}';

function IsNoticing(): Boolean;
begin
  Result := RegValueExists(HKCU, Run, '{#Name}');
end;

{ 128 means that no such program runs. }
function Kill(Words: String): Integer;
begin
  if not Exec(ExpandConstant('{sys}\taskkill.exe'), Words, '', SW_HIDE, ewWaitUntilTerminated, Result) then
    Result := 128;
end;

{ The catcher has no window that could be asked to close. What does not listen, or
  belongs to somebody else who is signed in, is ended. Otherwise its file would stay. }
procedure StopCatcher();
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\ocd-catcher.exe')) then
    if Exec(ExpandConstant('{app}\ocd-catcher.exe'), '--stop', '', SW_HIDE, ewWaitUntilTerminated, Code) then
      if Code = 0 then
        Sleep(300);
  if Kill('/f /im ocd-catcher.exe') <> 128 then
    Sleep(300);
end;

{ Asks an open window to close, as the X in its corner does, and waits until it has
  ended. }
procedure CloseWindow();
var
  I: Integer;
begin
  for I := 1 to 20 do
  begin
    if Kill('/im ocd-window.exe') = 128 then
      exit;
    Sleep(500);
  end;
  Log('A window did not close by itself.');
  Kill('/f /im ocd-window.exe');
  Sleep(300);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopCatcher();
  Result := '';
end;

{ Windows notes for itself which programs somebody has used. Only values that name
  a program of this folder go. }
procedure ForgetUse(Key: String);
var
  Names: TArrayOfString;
  Data, App: String;
  I: Integer;
begin
  App := Lowercase(ExpandConstant('{app}\ocd-'));
  if RegGetValueNames(HKCU, Key, Names) then
    for I := 0 to GetArrayLength(Names) - 1 do
    begin
      Data := '';
      if not RegQueryMultiStringValue(HKCU, Key, Names[I], Data) then
        RegQueryStringValue(HKCU, Key, Names[I], Data);
      if (Pos(App, Lowercase(Names[I])) > 0) or (Pos(App, Lowercase(Data)) > 0) then
        RegDeleteValue(HKCU, Key, Names[I]);
    end;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  User, Machine: String;
  Forget: Boolean;
begin
  if Step = usUninstall then
  begin
    CloseWindow();
    StopCatcher();
  end;
  if Step <> usPostUninstall then
    exit;
  RegDeleteValue(HKCU, Run, '{#Name}');
  RegDeleteValue(HKCU, RunOnce, '{#Name}');
  RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\AppUserModelId\{#Name}');
  RegDeleteKeyIncludingSubkeys(HKCU, Notes);
  ForgetUse('Software\Microsoft\Windows\CurrentVersion\Search\JumplistData');
  ForgetUse('Software\Microsoft\Windows\CurrentVersion\UFH\SHC');
  ForgetUse('Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache');
  ForgetUse('Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store');
  User := ExpandConstant('{localappdata}\{#Name}');
  Machine := ExpandConstant('{commonappdata}\{#Name}');
  Forget := True;
  if DirExists(User + '\removed') or DirExists(Machine + '\removed') then
    Forget := SuppressibleMsgBox('There are still leftovers in the leftover trash of OCD, so that you can undo. Delete them permanently?' + #13#10#13#10 +
      'If you choose No, they stay until you install OCD again.', mbConfirmation, MB_YESNO, IDYES) = IDYES;
  if Forget then
  begin
    DelTree(User, True, True, True);
    DelTree(Machine, True, True, True);
  end;
end;
