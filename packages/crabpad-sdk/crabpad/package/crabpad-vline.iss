; CrabPad（V 线原生渲染 · 预览包）Inno Setup 6 安装脚本
; 构建：packages\crabpad-sdk\crabpad\package\build-installer-vline.cjs（npm run release：build-ui → seal → verify → package-app → ISCC → publish-release）
;
; 与老版（WebView2 架构）**共存**是有意设计：AppId / AppName / DefaultDirName 全部独立，
; 两套可以并排装着对比。数据根同样独立——无 marker 时落 `%APPDATA%\CrabPadVline`
; （热修 §6.2 改判：原本与老版同源，但两边用同一组文件名 settings.json/session.json，
; 预览版一启动就覆盖用户在用老版的设置与会话快照，属用户数据面破坏性副作用）。
; 安装包**不带** package-app 产出的 `Data\portable.marker`（见 [Files] Excludes）——
; 装到 Program Files 的包应当写用户目录，写 exe 同目录会撞上「程序目录不可写」。
;
; 成品文件名统一由 packages\crabpad-sdk\crabpad\lib\release-names.cjs 决定（crabpad-app-v<版本>.exe；
; 解压包同名 .zip），版本号单一来源 = Cargo.toml `version`，由构建脚本经 /DMyAppVersion 传入
; （老仓「三处手抄」的做法在这里没有必要：V 线 exe 资源里没有 VERSIONINFO 要同步）。
;
; 图标由构建脚本经 /DCrabpadIcon 传绝对路径；单独手工编译时回落到仓库根 assets\crabpad.ico
; （相对本脚本目录上四级）。
#ifndef CrabpadIcon
  #define CrabpadIcon "..\..\..\..\assets\crabpad.ico"
#endif

[Setup]
AppId={{9C4E7A31-2F6B-4D18-8A55-7E0B1D6C2F4A}
AppName=CrabPad V-line
; 显示名带「预览」，避免与老版在「添加/删除程序」里看起来是同一个产品
AppVersion={#MyAppVersion}
AppPublisher=CrabPad
DefaultDirName={autopf}\CrabPadVline
DefaultGroupName=CrabPad V-line
UninstallDisplayIcon={app}\crabpad.exe
UninstallDisplayName=CrabPad V-line（原生渲染预览）
SetupIconFile={#CrabpadIcon}
OutputDir={#InstallerDir}
OutputBaseFilename=crabpad-app-v{#MyAppVersion}
; 高熵语音模型权重（asr\，~277 MB）几乎不可压缩：用 lzma2/fast + 非固实，并对 asr\ 关闭压缩，
; 避免 ISCC 单进程字典吃满 1 GB+ 内存与 ~166s 耗时，同时保持其余程序/文本资产压缩率。
Compression=lzma2/fast
SolidCompression=no
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible
; 预览包：允许 per-user 安装（无管理员权限也能装），命令行可覆盖
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ChangesAssociations=no

[Languages]
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加选项:"

[Files]
; 整包外置资产作为载荷编进单个 Setup exe：exe + 三档 bundle + assets.manifest.json + README + fonts\ + plugins\ + asr\
; 排除 Data\（便携标记只属于解压即跑的测试包，安装版不随包带，运行期写 %APPDATA%\CrabPadVline）。
; 载荷清单由 build-installer-vline.cjs::verifyInstallerPayload 对照包目录树核对，
; 静默安装逐文件比对由 verify-installer-vline.cjs 执行。
Source: "{#PackageDir}\*"; DestDir: "{app}"; \
  Excludes: "Data\*,asr\*"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#PackageDir}\asr\*"; DestDir: "{app}\asr"; \
  Flags: ignoreversion recursesubdirs createallsubdirs nocompression

[Icons]
Name: "{group}\CrabPad V-line"; Filename: "{app}\crabpad.exe"; WorkingDir: "{app}"
Name: "{group}\卸载 CrabPad V-line"; Filename: "{uninstallexe}"
Name: "{autodesktop}\CrabPad V-line"; Filename: "{app}\crabpad.exe"; WorkingDir: "{app}"; \
  Tasks: desktopicon

[Run]
Filename: "{app}\crabpad.exe"; Description: "装完就打开 CrabPad V-line"; \
  Flags: nowait postinstall skipifsilent

[UninstallDelete]
; 卸载时清掉运行期落在程序目录里的东西（只可能来自用户手工放了 portable.marker 的场景）
Type: filesandordirs; Name: "{app}\Data"
