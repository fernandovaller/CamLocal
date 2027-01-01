; Instalador do CamLocal (Inno Setup 6) — per-user, sem pedir admin.
; Compilar: ISCC.exe /DSourceDir=<pasta staged> /DMyAppVersion=<x.y.z> installer\CamLocal.iss
; A pasta staged (dist\CamLocal no CI) contém: camlocal.exe, ffmpeg.exe + DLLs do
; FFmpeg, LICENSE, ffmpeg-LICENSE.txt, config.example.toml, um config.toml mínimo
; e camlocal.ico (ícone do instalador/desinstalador).

#define MyAppName "CamLocal"
#ifndef MyAppVersion
  #define MyAppVersion "0.3.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\CamLocal"
#endif
#define MyAppExeName "camlocal.exe"

[Setup]
AppId={{2E17E05F-8E50-41D8-9554-E27DE424C25B}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=CamLocal
DefaultDirName={localappdata}\Programs\CamLocal
DefaultGroupName=CamLocal
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=CamLocal-Setup-x64-{#MyAppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
LicenseFile=..\LICENSE
SetupIconFile={#SourceDir}\camlocal.ico
UninstallDisplayIcon={app}\{#MyAppExeName}

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Criar atalho na área de trabalho"; GroupDescription: "Atalhos:"

[Files]
Source: "{#SourceDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\ffmpeg-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\config.example.toml"; DestDir: "{app}"; Flags: ignoreversion
; Só na 1ª instalação: upgrade nunca sobrescreve o config do usuário, e a
; desinstalação preserva o arquivo (IPs/senhas) na pasta do programa.
Source: "{#SourceDir}\config.toml"; DestDir: "{app}"; Flags: onlyifdoesntexist uninsneveruninstall

[Icons]
Name: "{group}\CamLocal"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"
Name: "{autodesktop}\CamLocal"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "Abrir o CamLocal agora"; Flags: nowait postinstall skipifsilent
