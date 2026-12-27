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

{ The catcher has no window that could be asked to close. }
procedure StopCatcher();
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\ocd-catcher.exe')) then
    if Exec(ExpandConstant('{app}\ocd-catcher.exe'), '--stop', '', SW_HIDE, ewWaitUntilTerminated, Code) then
      if Code = 0 then
        Sleep(500);
end;

{ Asks an open window to close, as the X in its corner does. }
procedure CloseWindow();
var
  Code: Integer;
begin
  if Exec(ExpandConstant('{sys}\taskkill.exe'), '/im ocd-window.exe', '', SW_HIDE, ewWaitUntilTerminated, Code) then
    if Code = 0 then
      Sleep(1500);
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
  ForgetUse('Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Compatibility Assistant\Store');
  User := ExpandConstant('{localappdata}\{#Name}');
  Machine := ExpandConstant('{commonappdata}\{#Name}');
  Forget := True;
  if DirExists(User + '\removed') or DirExists(Machine + '\removed') then
    Forget := SuppressibleMsgBox('OCD still keeps leftovers that it removed, so that you can undo that. Delete them for good?' + #13#10#13#10 +
      'If you choose No, they stay until you install OCD again.', mbConfirmation, MB_YESNO, IDYES) = IDYES;
  if Forget then
  begin
    DelTree(User, True, True, True);
    DelTree(Machine, True, True, True);
  end;
end;
