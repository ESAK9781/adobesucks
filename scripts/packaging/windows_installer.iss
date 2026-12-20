; Inno Setup installer wizard script for adobesucks (Windows x86_64)
; Compiled in CI with: iscc /DAppVersion=0.1.0 /DBinPath=... /DOutDir=... scripts\packaging\windows_installer.iss

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

[Setup]
AppId={{8F6E1D94-7C2E-4E91-9A3A-6B9F32AD0BE5}
AppName=adobesucks
AppVersion={#AppVersion}
AppPublisher=adobesucks
AppPublisherURL=https://esak9781.github.io/adobesucks/
AppSupportURL=https://github.com/ESAK9781/adobesucks/issues
DefaultDirName={localappdata}\Programs\adobesucks
DefaultGroupName=adobesucks
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#OutDir}
OutputBaseFilename=adobesucks-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "addtopath"; Description: "Add adobesucks CLI to user PATH"; GroupDescription: "CLI & Shortcuts:"
Name: "desktopicon"; Description: "Create a Desktop shortcut"; GroupDescription: "CLI & Shortcuts:"; Flags: unchecked
Name: "ctx_open"; Description: "Open with adobesucks (auto-converts Adobe XFA XML)"; GroupDescription: "Windows File Explorer PDF right-click actions:"
Name: "ctx_merge"; Description: "Merge PDFs with adobesucks (auto-converts Adobe XFA XML)"; GroupDescription: "Windows File Explorer PDF right-click actions:"
Name: "ctx_nuke"; Description: "Nuke PDF with adobesucks (clean rasterize + restore fields)"; GroupDescription: "Windows File Explorer PDF right-click actions:"
Name: "ctx_unlock"; Description: "Remove Locks with adobesucks (strip DRM & read-only flags)"; GroupDescription: "Windows File Explorer PDF right-click actions:"

[Files]
Source: "{#BinPath}"; DestDir: "{app}"; DestName: "adobesucks.exe"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\adobesucks"; Filename: "{app}\adobesucks.exe"
Name: "{autodesktop}\adobesucks"; Filename: "{app}\adobesucks.exe"; Tasks: desktopicon

[Registry]
; User PATH update
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addtopath; Check: NeedsAddPath(ExpandConstant('{app}'))

; File Explorer .pdf context menu actions (per-user HKCU, no admin required)
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_open"; ValueType: string; ValueName: ""; ValueData: "Open with adobesucks"; Tasks: ctx_open; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\adobesucks.exe"" ""%1"""; Tasks: ctx_open

Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_merge"; ValueType: string; ValueName: ""; ValueData: "Merge PDFs with adobesucks"; Tasks: ctx_merge; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_merge\command"; ValueType: string; ValueName: ""; ValueData: """{app}\adobesucks.exe"" merge ""%1"""; Tasks: ctx_merge

Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_nuke"; ValueType: string; ValueName: ""; ValueData: "Nuke PDF with adobesucks"; Tasks: ctx_nuke; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_nuke\command"; ValueType: string; ValueName: ""; ValueData: """{app}\adobesucks.exe"" nuke ""%1"""; Tasks: ctx_nuke

Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_unlock"; ValueType: string; ValueName: ""; ValueData: "Remove Locks with adobesucks"; Tasks: ctx_unlock; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\SystemFileAssociations\.pdf\shell\adobesucks_unlock\command"; ValueType: string; ValueName: ""; ValueData: """{app}\adobesucks.exe"" strip ""%1"""; Tasks: ctx_unlock

[Run]
Filename: "{app}\adobesucks.exe"; Description: "Launch adobesucks"; Flags: nowait postinstall skipifsilent

[Code]
function NeedsAddPath(Param: string): boolean;
var
  OrigPath: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(Param) + ';', ';' + Uppercase(OrigPath) + ';') = 0;
end;
