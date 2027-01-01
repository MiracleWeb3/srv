#ifndef AppVersion
  #define AppVersion "2.1.0"
#endif
#ifndef DesktopExe
  #define DesktopExe "..\..\dist\srv-desktop-windows-amd64.exe"
#endif
#ifndef CliExe
  #define CliExe "..\..\dist\srv-windows-amd64.exe"
#endif
#ifndef OutDir
  #define OutDir "..\..\dist"
#endif

[Setup]
AppId={{8E9B7D4F-5F2C-4E91-9A3B-7F2D1C8A4B10}
AppName=SRV
AppVersion={#AppVersion}
AppVerName=SRV {#AppVersion}
AppPublisher=SRV
AppPublisherURL=https://github.com/MiracleWeb3/srv
AppSupportURL=https://github.com/MiracleWeb3/srv/issues
AppUpdatesURL=https://github.com/MiracleWeb3/srv/releases
DefaultDirName={localappdata}\SRV
DefaultGroupName=SRV
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutDir}
OutputBaseFilename=SRV-Desktop-Setup-x64
SetupIconFile=..\..\desktop\assets\srv-desktop.ico
UninstallDisplayIcon={app}\srv-desktop.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "addpath"; Description: "Add srv CLI to User PATH"; GroupDescription: "CLI Integration:"

[Files]
Source: "{#DesktopExe}"; DestDir: "{app}"; DestName: "srv-desktop.exe"; Flags: ignoreversion
Source: "{#CliExe}"; DestDir: "{app}"; DestName: "srv.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\SRV"; Filename: "{app}\srv-desktop.exe"; Comment: "Native GPU Remote AI Agent Workspace"
Name: "{autodesktop}\SRV"; Filename: "{app}\srv-desktop.exe"; Tasks: desktopicon; Comment: "Native GPU Remote AI Agent Workspace"

[Registry]
Root: HKCU; Subkey: "Software\Classes\srv"; ValueType: string; ValueName: ""; ValueData: "URL:SRV Workspace Invite"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\srv"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\srv\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\srv-desktop.exe"",0"
Root: HKCU; Subkey: "Software\Classes\srv\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\srv-desktop.exe"" ""%1"""

[Run]
Filename: "{app}\srv-desktop.exe"; Description: "{cm:LaunchProgram,SRV}"; Flags: nowait postinstall skipifsilent

[Code]
const
  EnvKey = 'Environment';

procedure EnvAddPath(Path: string);
var
  Paths: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, EnvKey, 'Path', Paths) then
    Paths := '';
  if Pos(';' + Uppercase(Path) + ';', ';' + Uppercase(Paths) + ';') > 0 then
    exit;
  if (Length(Paths) > 0) and (Paths[Length(Paths)] <> ';') then
    Paths := Paths + ';';
  Paths := Paths + Path;
  RegWriteExpandStringValue(HKEY_CURRENT_USER, EnvKey, 'Path', Paths);
end;

procedure EnvRemovePath(Path: string);
var
  Paths: string;
  P: Integer;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, EnvKey, 'Path', Paths) then
    exit;
  P := Pos(';' + Uppercase(Path) + ';', ';' + Uppercase(Paths) + ';');
  if P = 0 then
    exit;
  Delete(Paths, P, Length(Path) + 1);
  if (Length(Paths) > 0) and (Paths[Length(Paths)] = ';') then
    Delete(Paths, Length(Paths), 1);
  RegWriteExpandStringValue(HKEY_CURRENT_USER, EnvKey, 'Path', Paths);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addpath') then
    EnvAddPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    EnvRemovePath(ExpandConstant('{app}'));
end;
