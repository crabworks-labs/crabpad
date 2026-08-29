; CrabPad Windows 安装包脚本（Inno Setup 6）
; 构建：执行 tools\build-installer.ps1（cargo release -> ISCC -> target\installer\）
; 中文语言文件取自 jrsoftware/issrc 官方简体中文翻译（Inno Setup 6.5.0+ 兼容），随仓库提交保证离线构建。

[Setup]
AppId={{B7F0C6E2-4A5D-4E3B-9C8A-1F2D3E4A5B6C}
AppName=CrabPad
AppVersion=2.0.0
AppPublisher=CrabPad
DefaultDirName={autopf}\CrabPad
DefaultGroupName=CrabPad
UninstallDisplayIcon={app}\crabpad.exe
SetupIconFile=..\assets\crabpad.ico
OutputDir=..\target\installer
OutputBaseFilename=CrabPad-Setup-2.0.0
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=commandline

[Languages]
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加选项:"

[Files]
Source: "..\target\release\crabpad.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\CrabPad"; Filename: "{app}\crabpad.exe"
Name: "{group}\卸载 CrabPad"; Filename: "{uninstallexe}"
Name: "{autodesktop}\CrabPad"; Filename: "{app}\crabpad.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\crabpad.exe"; Description: "立即启动 CrabPad"; Flags: nowait postinstall skipifsilent
