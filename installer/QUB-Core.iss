#ifndef MyAppConfig
#define MyAppConfig "mainnet"
#endif

#if MyAppConfig == "testnet"
#define MyAppName "QUB Core Testnet"
#define MyLegacyAppName "Qubit Coin Core Testnet"
#define MyAppDirName "QUB Core Testnet"
#define MyAppGroupName "QUB Core Testnet"
#define MyAppShortcutName "QUB Core Testnet"
#define MyAppId "{{2D0E5C31-5E3E-4B1C-9C9C-0B3F3A000110}"
#else
#define MyAppName "QUB Core"
#define MyLegacyAppName "Qubit Coin Core"
#define MyAppDirName "QUB Core"
#define MyAppGroupName "QUB Core"
#define MyAppShortcutName "QUB Core"
#define MyAppId "{{8E24D6B6-51BE-4C5C-9C01-0B3F3A000100}"
#endif

#define MyAppVersion "1.8.9"
#define MyAppPublisher "Alexander Proestakis"

; Private installer fixtures exercise this same script with a separate identity.
; No runtime switch changes the production identity or installed application.
#ifdef QubPrivateReview
  #ifndef QubReviewNonce
    #error QubReviewNonce is required for a private fixture
  #endif
  #ifndef QubReviewDefaultDir
    #error QubReviewDefaultDir is required for a private fixture
  #endif
  #undef MyAppId
  #define MyAppId "QUB-Core-Private-Review-" + QubReviewNonce
  #undef MyLegacyAppName
  #define MyLegacyAppName "QUB Legacy Review " + QubReviewNonce
  #undef MyAppName
  #ifdef QubReviewBaseline
    #define MyAppName MyLegacyAppName
    #undef MyAppVersion
    #define MyAppVersion "1.8.8"
  #else
    #define MyAppName "QUB Core Review " + QubReviewNonce
  #endif
  #undef MyAppDirName
  #define MyAppDirName MyAppName
  #undef MyAppGroupName
  #define MyAppGroupName MyAppName
  #undef MyAppShortcutName
  #define MyAppShortcutName MyAppName
#endif
#ifndef MyAppSource
#define MyAppSource "..\dist\QUB-Core-v1.8.9-windows-x64-mainnet"
#endif

[Setup]
AppId={#MyAppId}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
; Stable AppId + previous directory preserve existing wallets/settings during upgrades.
UsePreviousAppDir=yes
#ifdef QubPrivateReview
DefaultDirName={#QubReviewDefaultDir}
#else
DefaultDirName={localappdata}\Programs\{#MyAppDirName}
#endif
UsePreviousGroup=no
DefaultGroupName={#MyAppGroupName}
DisableProgramGroupPage=yes
AppVerName={#MyAppName} {#MyAppVersion}
VersionInfoVersion={#MyAppVersion}
VersionInfoProductVersion={#MyAppVersion}
VersionInfoProductName={#MyAppName}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Installer
SetupLogging=yes
CloseApplications=yes
RestartApplications=no
OutputDir=..\dist\installer
OutputBaseFilename=QUB-Core-v{#MyAppVersion}-Windows-x64-{#MyAppConfig}-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
UninstallDisplayIcon={app}\QUB-Core.exe

[Files]
Source: "{#MyAppSource}\QUB-Core.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyAppSource}\README-MINER-WINDOWS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyAppSource}\README-RPC-MINER.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#MyAppSource}\RELEASE_NOTES-v1.8.9.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyAppSource}\README-FAST-CHAIN-ENGINE.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#MyAppSource}\SHA256SUMS.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyAppSource}\config\*"; DestDir: "{app}\config"; Flags: onlyifdoesntexist recursesubdirs createallsubdirs
Source: "{#MyAppSource}\assets\*"; DestDir: "{app}\assets"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#MyAppSource}\tools\*"; DestDir: "{app}\tools"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#MyAppShortcutName}"; Filename: "{app}\QUB-Core.exe"; Tasks: startmenuicon
Name: "{autodesktop}\{#MyAppShortcutName}"; Filename: "{app}\QUB-Core.exe"; Tasks: desktopicon

[Tasks]
Name: "startmenuicon"; Description: "Create a Start menu shortcut"; GroupDescription: "Shortcuts:"; Flags: checkedonce
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Run]
#ifndef QubPrivateReview
Filename: "{app}\QUB-Core.exe"; Description: "Run {#MyAppName}"; Flags: nowait postinstall skipifsilent unchecked
#endif


[Code]
// Retire only old brand shortcuts that still point at this exact installation.
// This never removes an application directory, wallet, config, or another install's link.
procedure RemoveReplacedLegacyShortcut(OldPath, NewPath: String);
var
  Shell, OldLink, NewLink: Variant;
  Expected, OldTarget, NewTarget: String;
begin
  if (CompareText(OldPath, NewPath) = 0) or
     (not FileExists(OldPath)) or (not FileExists(NewPath)) then Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    OldLink := Shell.CreateShortcut(OldPath);
    NewLink := Shell.CreateShortcut(NewPath);
    OldTarget := OldLink.TargetPath;
    NewTarget := NewLink.TargetPath;
    Expected := ExpandFileName(ExpandConstant('{app}\QUB-Core.exe'));
    if (CompareText(ExpandFileName(OldTarget), Expected) = 0) and
       (CompareText(ExpandFileName(NewTarget), Expected) = 0) then
    begin
      if DeleteFile(OldPath) then Log('Removed replaced legacy shortcut: ' + OldPath)
      else Log('Could not remove legacy shortcut: ' + OldPath);
    end;
  except
    Log('Legacy shortcut retained because its target could not be verified.');
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    RemoveReplacedLegacyShortcut(
      ExpandConstant('{autodesktop}\{#MyLegacyAppName}.lnk'),
      ExpandConstant('{autodesktop}\{#MyAppShortcutName}.lnk'));
    RemoveReplacedLegacyShortcut(
      ExpandConstant('{autoprograms}\{#MyLegacyAppName}\{#MyLegacyAppName}.lnk'),
      ExpandConstant('{group}\{#MyAppShortcutName}.lnk'));
  end;
end;
