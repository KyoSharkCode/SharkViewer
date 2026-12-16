; Instalador de SharkViewer para Windows (Inno Setup 6).
;
; Lo compila la integración continua (.github/workflows/build.yml) a partir de la carpeta
; con el ejecutable y sus licencias:
;   iscc /DAppVersion=0.1.0 /DSourceDir=<carpeta instalada> /DOutputDir=<salida> SharkViewer.iss
;
; Se instala para el usuario (sin permisos de administrador), así SharkTools puede instalarlo
; y actualizarlo sin avisos de Windows. Al terminar (también en una actualización silenciosa)
; vuelve a abrirlo.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\SharkViewer"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
; Identificador fijo: con él, una versión nueva sustituye a la anterior.
AppId={{C3794F28-84A7-48B8-8FE7-5E7473419F72}
AppName=SharkViewer
AppVersion={#AppVersion}
AppVerName=SharkViewer {#AppVersion}
AppPublisher=KyoSumiVT
AppCopyright=Copyright (C) 2026 KyoSumiVT
AppPublisherURL=https://kyosharkcode.github.io/SharkViewer/
AppSupportURL=https://github.com/KyoSharkCode/SharkViewer/issues
AppUpdatesURL=https://kyosharkcode.github.io/SharkViewer/
DefaultDirName={autopf}\SharkViewer
; Every Shark app goes into the "SharkApps" folder of the Start menu.
DefaultGroupName=SharkApps
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir={#OutputDir}
OutputBaseFilename=SharkViewer-{#AppVersion}-Setup
SetupIconFile=..\assets\icons\sharkviewer.ico
UninstallDisplayIcon={app}\SharkViewer.exe
UninstallDisplayName=SharkViewer
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Cierra SharkViewer si está abierto (al actualizar) y no lo reabre por su cuenta: lo hace
; la entrada de [Run].
CloseApplications=force
RestartApplications=no

[Languages]
; Spanish and English, like the app. The language dialog starts on the one of Windows; a
; silent install or update shows no dialog and uses it directly.
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
es.Escritorio=Crear un acceso directo en el escritorio
en.Escritorio=Create a desktop shortcut
es.Accesos=Accesos directos:
en.Accesos=Shortcuts:
es.Abrir=Abrir SharkViewer
en.Abrir=Open SharkViewer

[Tasks]
Name: "escritorio"; Description: "{cm:Escritorio}"; GroupDescription: "{cm:Accesos}"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[InstallDelete]
; Version 0.1.0 left a loose shortcut in the Start menu: it now lives in SharkApps.
Type: files; Name: "{autoprograms}\SharkViewer.lnk"

[Icons]
Name: "{group}\SharkViewer"; Filename: "{app}\SharkViewer.exe"; AppUserModelID: "KyoSumiVT.SharkViewer"
Name: "{autodesktop}\SharkViewer"; Filename: "{app}\SharkViewer.exe"; AppUserModelID: "KyoSumiVT.SharkViewer"; Tasks: escritorio

[Run]
; Sin skipifsilent: tras una actualización silenciosa también se vuelve a abrir.
Filename: "{app}\SharkViewer.exe"; Description: "{cm:Abrir}"; Flags: nowait postinstall
