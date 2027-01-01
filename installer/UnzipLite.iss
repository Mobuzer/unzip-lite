; UnzipLite Inno Setup installer script
; Build with: ISCC.exe installer\UnzipLite.iss
#define MyAppName "UnzipLite"
#define MyAppVersion "0.5.21"
#define MyAppPublisher "UnzipLite contributors"
#define MyAppExeName "UnzipLite.exe"
#define MyStageDir "..\dist\UnzipLite-v" + MyAppVersion + "-win-x64"

[Setup]
AppId={{FFF2F305-2CD1-478E-9215-104E8CDB0EAA}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
VersionInfoVersion={#MyAppVersion}
VersionInfoProductName={#MyAppName}
VersionInfoDescription=UnzipLite Setup
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=UnzipLite-v{#MyAppVersion}-installer
SetupIconFile=..\crates\unzip-app\assets\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no
CloseApplicationsFilter={#MyAppExeName}
ShowLanguageDialog=yes
LicenseFile=..\LICENSE

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"

[CustomMessages]
english.InstallContextMenu=Add "Extract with UnzipLite" to the Explorer right-click menu (current user)
chinesesimplified.InstallContextMenu=在资源管理器右键菜单中加入“用 UnzipLite 解压”（当前用户）
english.ThirdPartyNotices=Third-party license notices
chinesesimplified.ThirdPartyNotices=第三方许可清单

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "contextmenu"; Description: "{cm:InstallContextMenu}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#MyStageDir}\UnzipLite.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyStageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyStageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyStageDir}\第三方许可清单.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyStageDir}\scripts\install-context-menu.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "lang\en.txt"; DestDir: "{app}"; DestName: "language.txt"; Languages: english; Flags: ignoreversion
Source: "lang\zh.txt"; DestDir: "{app}"; DestName: "language.txt"; Languages: chinesesimplified; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\install-context-menu.ps1"" -ExePath ""{app}\{#MyAppExeName}"""; Tasks: contextmenu; Flags: runhidden waituntilterminated

[UninstallRun]
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\scripts\install-context-menu.ps1"" -Uninstall"; RunOnceId: "UnzipLiteContextMenu"; Flags: runhidden waituntilterminated