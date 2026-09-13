; CrabPad Windows 安装包脚本（Inno Setup 6）
; 构建：执行 tools\build-installer.ps1（cargo release -> ISCC -> target\installer\）
; 中文语言文件取自 jrsoftware/issrc 官方简体中文翻译（Inno Setup 6.5.0+ 兼容），随仓库提交保证离线构建。

[Setup]
AppId={{B7F0C6E2-4A5D-4E3B-9C8A-1F2D3E4A5B6C}
AppName=CrabPad
; 版本号三处同步：本文件 AppVersion/OutputBaseFilename、assets/crabpad.rc VERSIONINFO、
; tools/build-installer.ps1 产物文件名
AppVersion=1.0.0
AppPublisher=CrabPad
DefaultDirName={autopf}\CrabPad
DefaultGroupName=CrabPad
UninstallDisplayIcon={app}\crabpad.exe
SetupIconFile=..\assets\crabpad.ico
OutputDir=..\target\installer
OutputBaseFilename=CrabPad-Setup-1.0.0
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=commandline
; --- 代码签名（可选门控，无证书时零影响）---
; 仅当 ISCC 收到 /DSignToolName=crabpad_sign 定义时启用：tools\build-installer.ps1 检测到
; 环境变量 CRABPAD_SIGNTOOL_CMD 后自动传 /D 启用 + /S 命令行定义签名工具（占位符约定见
; 官方 isetup 文档 SignTool 主题：$q=字面引号、$f=带引号待签文件）。未传 /D 时本块整体
; 跳过，与历史无签名构建链路完全一致。ISCC 对签名产物自验，签名失败即中止编译。
#ifdef SignToolName
SignTool={#SignToolName}
#endif
; 文件关联注册（见 [Registry]）：安装/卸载后通知 Shell 刷新图标缓存
ChangesAssociations=yes

[Languages]
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "附加选项:"
; 文件关联（默认勾选可取消）：ProgID/OpenWithProgids 始终注册（保证「打开方式」列表可选、
; 手选后图标按类型显示）；「设为默认打开方式」仅对未自定义过关联的用户生效（Win10/11
; UserChoice 优先且受保护，已手动设置过的用户需在系统「默认应用」中重选）
Name: "assoc_txt"; Description: "将 .txt 默认用 CrabPad 打开"; GroupDescription: "文件关联:"
Name: "assoc_log"; Description: "将 .log 默认用 CrabPad 打开"; GroupDescription: "文件关联:"
Name: "assoc_sql"; Description: "将 .sql 默认用 CrabPad 打开"; GroupDescription: "文件关联:"
Name: "assoc_md"; Description: "将 .md 默认用 CrabPad 打开"; GroupDescription: "文件关联:"
Name: "assoc_json"; Description: "将 .json 默认用 CrabPad 打开"; GroupDescription: "文件关联:"
Name: "assoc_jsonc"; Description: "将 .jsonc 默认用 CrabPad 打开"; GroupDescription: "文件关联:"
Name: "assoc_xml"; Description: "将 .xml 默认用 CrabPad 打开"; GroupDescription: "文件关联:"
; .svg 双击预期是看图（浏览器），默认不抢占——需要者自行勾选；「打开方式」列表不受影响
Name: "assoc_svg"; Description: "将 .svg 默认用 CrabPad 打开"; GroupDescription: "文件关联:"; Flags: unchecked

[Files]
Source: "..\target\release\crabpad.exe"; DestDir: "{app}"; Flags: ignoreversion
; 本地语音识别随包资产（whisper.cpp 引擎 + ggml 模型，tools\prepare-asr.ps1 落盘；
; 宿主按 exe 同目录 asr\whisper\ 自动定位，开箱即用不需用户安装调试）
Source: "..\assets\asr\whisper\*"; DestDir: "{app}\asr\whisper"; Flags: ignoreversion recursesubdirs
; 双引擎（sherpa-onnx SenseVoice，M-A）：宿主按 exe 同目录 asr\sherpa\ 自动定位
Source: "..\assets\asr\sherpa\*"; DestDir: "{app}\asr\sherpa"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{group}\CrabPad"; Filename: "{app}\crabpad.exe"
Name: "{group}\卸载 CrabPad"; Filename: "{uninstallexe}"
Name: "{autodesktop}\CrabPad"; Filename: "{app}\crabpad.exe"; Tasks: desktopicon

; 文件类型关联（ProgID 模型，HKA = admin 装 HKLM / per-user 装 HKCU 自动适配）
; 类型图标 = exe 内嵌图标资源索引（assets/crabpad.rc 资源 ID - 1）：
;   txt=1 log=2 sql=3 md=4 json=5 jsonc=6 xml=7 svg=8（ID 1 主图标索引 0 保留）
; ProgID 描述/图标/命令 始终注册（与 task 无关）；.ext 默认值条目按 task 门控
[Registry]
; ---- .txt ----
Root: HKA; Subkey: "Software\Classes\CrabPad.txt"; ValueType: string; ValueData: "CrabPad 文本文档"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.txt\DefaultIcon"; ValueType: string; ValueData: """{app}\crabpad.exe"",1"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.txt\shell\open\command"; ValueType: string; ValueData: """{app}\crabpad.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\.txt\OpenWithProgids"; ValueType: none; ValueName: "CrabPad.txt"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.txt"; ValueType: string; ValueData: "CrabPad.txt"; Tasks: assoc_txt; Flags: uninsdeletevalue
; ---- .log ----
Root: HKA; Subkey: "Software\Classes\CrabPad.log"; ValueType: string; ValueData: "CrabPad 日志文件"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.log\DefaultIcon"; ValueType: string; ValueData: """{app}\crabpad.exe"",2"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.log\shell\open\command"; ValueType: string; ValueData: """{app}\crabpad.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\.log\OpenWithProgids"; ValueType: none; ValueName: "CrabPad.log"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.log"; ValueType: string; ValueData: "CrabPad.log"; Tasks: assoc_log; Flags: uninsdeletevalue
; ---- .sql ----
Root: HKA; Subkey: "Software\Classes\CrabPad.sql"; ValueType: string; ValueData: "CrabPad SQL 脚本"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.sql\DefaultIcon"; ValueType: string; ValueData: """{app}\crabpad.exe"",3"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.sql\shell\open\command"; ValueType: string; ValueData: """{app}\crabpad.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\.sql\OpenWithProgids"; ValueType: none; ValueName: "CrabPad.sql"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.sql"; ValueType: string; ValueData: "CrabPad.sql"; Tasks: assoc_sql; Flags: uninsdeletevalue
; ---- .md ----
Root: HKA; Subkey: "Software\Classes\CrabPad.md"; ValueType: string; ValueData: "CrabPad Markdown 文档"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.md\DefaultIcon"; ValueType: string; ValueData: """{app}\crabpad.exe"",4"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.md\shell\open\command"; ValueType: string; ValueData: """{app}\crabpad.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\.md\OpenWithProgids"; ValueType: none; ValueName: "CrabPad.md"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.md"; ValueType: string; ValueData: "CrabPad.md"; Tasks: assoc_md; Flags: uninsdeletevalue
; ---- .json ----
Root: HKA; Subkey: "Software\Classes\CrabPad.json"; ValueType: string; ValueData: "CrabPad JSON 文件"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.json\DefaultIcon"; ValueType: string; ValueData: """{app}\crabpad.exe"",5"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.json\shell\open\command"; ValueType: string; ValueData: """{app}\crabpad.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\.json\OpenWithProgids"; ValueType: none; ValueName: "CrabPad.json"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.json"; ValueType: string; ValueData: "CrabPad.json"; Tasks: assoc_json; Flags: uninsdeletevalue
; ---- .jsonc ----
Root: HKA; Subkey: "Software\Classes\CrabPad.jsonc"; ValueType: string; ValueData: "CrabPad 带注释 JSON 文件"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.jsonc\DefaultIcon"; ValueType: string; ValueData: """{app}\crabpad.exe"",6"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.jsonc\shell\open\command"; ValueType: string; ValueData: """{app}\crabpad.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\.jsonc\OpenWithProgids"; ValueType: none; ValueName: "CrabPad.jsonc"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.jsonc"; ValueType: string; ValueData: "CrabPad.jsonc"; Tasks: assoc_jsonc; Flags: uninsdeletevalue
; ---- .xml ----
Root: HKA; Subkey: "Software\Classes\CrabPad.xml"; ValueType: string; ValueData: "CrabPad XML 文档"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.xml\DefaultIcon"; ValueType: string; ValueData: """{app}\crabpad.exe"",7"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.xml\shell\open\command"; ValueType: string; ValueData: """{app}\crabpad.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\.xml\OpenWithProgids"; ValueType: none; ValueName: "CrabPad.xml"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.xml"; ValueType: string; ValueData: "CrabPad.xml"; Tasks: assoc_xml; Flags: uninsdeletevalue
; ---- .svg ----
Root: HKA; Subkey: "Software\Classes\CrabPad.svg"; ValueType: string; ValueData: "CrabPad SVG 矢量图"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.svg\DefaultIcon"; ValueType: string; ValueData: """{app}\crabpad.exe"",8"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\CrabPad.svg\shell\open\command"; ValueType: string; ValueData: """{app}\crabpad.exe"" ""%1"""; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\.svg\OpenWithProgids"; ValueType: none; ValueName: "CrabPad.svg"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.svg"; ValueType: string; ValueData: "CrabPad.svg"; Tasks: assoc_svg; Flags: uninsdeletevalue

; App Capabilities（Win10/11「设置→默认应用→按应用设置默认值」清单）：
; 注册后用户可在系统设置中按扩展名直接勾选 CrabPad，走正式 ProgID（图标/命令全对）；
; 避免「打开方式→浏览选择」生成临时 ProgID 落到 exe 主图标的机制缺陷
Root: HKA; Subkey: "Software\CrabPad\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "CrabPad"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\CrabPad\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "CrabPad 轻量文本编辑器"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\CrabPad\Capabilities\FileAssociations"; ValueType: string; ValueName: ".txt"; ValueData: "CrabPad.txt"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\CrabPad\Capabilities\FileAssociations"; ValueType: string; ValueName: ".log"; ValueData: "CrabPad.log"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\CrabPad\Capabilities\FileAssociations"; ValueType: string; ValueName: ".sql"; ValueData: "CrabPad.sql"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\CrabPad\Capabilities\FileAssociations"; ValueType: string; ValueName: ".md"; ValueData: "CrabPad.md"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\CrabPad\Capabilities\FileAssociations"; ValueType: string; ValueName: ".json"; ValueData: "CrabPad.json"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\CrabPad\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jsonc"; ValueData: "CrabPad.jsonc"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\CrabPad\Capabilities\FileAssociations"; ValueType: string; ValueName: ".xml"; ValueData: "CrabPad.xml"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\CrabPad\Capabilities\FileAssociations"; ValueType: string; ValueName: ".svg"; ValueData: "CrabPad.svg"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "CrabPad"; ValueData: "Software\CrabPad\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\crabpad.exe"; Description: "立即启动 CrabPad"; Flags: nowait postinstall skipifsilent
