[Setup]
AppId=AI-Mate-{#Edition}
AppName=AI Mate {#Edition}
AppVersion={#MateVersion}
AppPublisher=Kapusta3
DefaultDirName={localappdata}\Programs\AI Mate {#Edition}
UninstallFilesDir={localappdata}\AI Mate\uninstall\{#Edition}
UninstallDisplayIcon={app}\mate-desktop.exe
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
DisableDirPage=no
WizardStyle=modern
SetupIconFile=..\desktop\icons\icon.ico
OutputBaseFilename=AI-Mate-{#Edition}-Setup
Compression=lzma2/fast
SolidCompression=no
RestartApplications=no
#if Edition == "Full"
LicenseFile={#Bundle}\tts\LICENSE
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Bundle}\WebView2.exe"; Flags: dontcopy nocompression
Source: "{#Bundle}\AI Mate\*"; DestDir: "{app}"; Excludes: "voices\*,VRM-editor\scene.json,VRM-editor\config.json,VRM-editor\engine.json,VRM-editor\mods\*,VRM-editor\assets\*"; Flags: ignoreversion recursesubdirs createallsubdirs
#if Edition == "Full"
Source: "{#Bundle}\AI Mate\voices\*"; DestDir: "{app}\voices"; Flags: onlyifdoesntexist uninsneveruninstall
Source: "{#Bundle}\AI Mate\VRM-editor\*.json"; DestDir: "{app}\VRM-editor"; Flags: onlyifdoesntexist uninsneveruninstall
Source: "{#Bundle}\AI Mate\VRM-editor\mods\*"; DestDir: "{app}\VRM-editor\mods"; Flags: recursesubdirs onlyifdoesntexist uninsneveruninstall
Source: "{#Bundle}\AI Mate\VRM-editor\assets\*"; DestDir: "{app}\VRM-editor\assets"; Flags: recursesubdirs onlyifdoesntexist uninsneveruninstall
Source: "{#Bundle}\tts\*"; DestDir: "{localappdata}\AI Mate\tts\supertonic-3"; Flags: ignoreversion recursesubdirs uninsneveruninstall
#endif

[Icons]
Name: "{autoprograms}\AI Mate {#Edition}"; Filename: "{app}\mate-desktop.exe"
Name: "{autodesktop}\AI Mate {#Edition}"; Filename: "{app}\mate-desktop.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\mate-desktop.exe"; Description: "{cm:LaunchProgram,AI Mate}"; Flags: nowait postinstall skipifsilent

[Code]
function HasWebView(Root: Integer): Boolean;
var V: String;
begin
  Result := RegQueryStringValue(Root, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', V) and (V <> '') and (V <> '0.0.0.0');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var Code: Integer;
begin
  Result := '';
  if HasWebView(HKLM32) or HasWebView(HKCU) then exit;
  ExtractTemporaryFile('WebView2.exe');
  if not Exec(ExpandConstant('{tmp}\WebView2.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, Code)
     or not (HasWebView(HKLM32) or HasWebView(HKCU)) then
    Result := 'Microsoft Edge WebView2 Runtime installation failed (' + IntToStr(Code) + ').';
end;
