# CrabPad（V 线架构预览包 · R4）

新架构 CrabPad——Rust 宿主 + QuickJS×Vue3 真实前端 + 自研编辑内核
（rope 事务撤销 / Monarch 高亮 / 大文件窗口调度）+ wgpu 渲染。
**零 WebView2 依赖、零 Chromium 分发**。第三方编辑器引擎已按设计丢弃，文本编辑全自研。

## 运行

双击 `crabpad.exe` 即可（无参启动 = 真实 App.vue 整壳档，等价 `crabpad.exe --app-full`；
也可以直接把文件拖到 exe 上或经文件关联双击打开 `crabpad.exe <文件路径>`）。
要求 Windows 10+ 与 Vulkan 运行时。
窗口默认 `--app-full` = **真实 App.vue 整壳**：菜单栏/标签栏/状态栏都是主产品真实
组件（`ui/src/**` 源码零改动），经 `chrome.webview` 桥与宿主通信。

## 数据目录（重要）

本包带 `Data\portable.marker` = **便携隔离**：设置/会话/备份全部落在包内 `Data\`，
**不会碰你正在使用的老版 `%APPDATA%\CrabPad`**。

删掉 marker 后落 `%APPDATA%\CrabPadVline` —— V 线的非便携根是**独立目录**（热修 §6.2
改判）：两边用的本是同一组文件名（settings.json / session.json），同源会让预览版覆盖
你在用老版的设置与会话快照。要在老版数据上做对比，请把老版 `settings.json` 拷进
`CrabPadVline\`，不要删 marker 去共用根。

## 已对齐（R1–R4 + A.15–A.33，均有单测/截图断言实证）

- **真实 chrome**：MenuBar 六菜单 + TabBar + StatusBar + 空态（App.vue 零改动）
- **桥通道**：真实 `bridge/client.ts` 零改动经 shim 收发；ready/fileOpen/fileSave/
  fileSaveAs/settingsGet/settingsPut/recentFiles/sessionSave/工作区域/恢复域全部落地
- **文档模型**：真实 `documents` store（1003 行零改动），ITextModel 由 **Rust rope
  内核**承载（editor shim ↔ KernelBridge 同步通道）
- **编辑内核**：rope + 撤销/重做事务 + Monarch 16 语言高亮 + 大文件窗口调度
- **单一 rope（A.17）**：宿主编辑面与前端 model 共用一份文本（双向可见）
- **大文件窗口（A.18）**：> 32MB 走宿主流式窗口（fileLarge + readLines/writeSlice）
- **按指定编码重读（A.19）**：fileReinterpret（乱码修复）
- **文件 IO**：编码探测（UTF-8/BOM/UTF-16LE/GBK）、BOM 显式位、宿主文件对话框
- **格式化（A.20）**：JSON/JSONC 格式化·压缩·转义·去转义、SQL/Markdown/XML 格式化
  （`src/format.rs` 纯 Rust 移植，reqId 多路复用回包）
- **文件对比（A.20）**：diffPick 选目标文件（diffLoaded / diffCancelled / fileIOError）
- **运行外部命令（A.20）**：runCommand（CreateProcessW + DETACHED_PROCESS）
- **缓存与便携（A.20）**：cacheInfo（体积统计）/cacheSetUdf/cacheBrowse/cacheClean、
  portableSet（迁移 settings/session/backup/plugins + portable.marker）
- **插件管理（A.10/A.20）**：pluginList 即时应答、pluginSetEnabled、pluginUninstall
  （系统内置插件可禁用不可卸载）
- **原生插件体系（P-A）**：系统插件树 `plugins\<id>\`（清单校验 + 语言/图标/命令/预览器/
  主题贡献），16 个内置语言插件按语言拆分（C/C++、Java、Python、Rust、Go、C#、PHP、Lua、
  Web、Config、Shell、SQL、XML、SVG、Markdown、JSON）；`main.js` 经 QuickJS `<script>`
  通道执行（`window.CrabPadPlugin.activate(ctx)`），预览库 UMD 与主题 JSON 走同一资源通道
- **内存监控（A.20）**：memInfo（宿主 WS/私有，新架构零 WebView2 → web* 恒 0）、
  memRelease（修剪本进程工作集）
- **会议工作台骨架（A.21）**：会议模式开关、建草稿会（三级存储树
  `<存储根>\<项目>\<yyyymmdd>\<yyyymmdd-HHMMSS>\` + `meeting.json` 原子落盘）、
  状态机（暂停/继续/结束/取消，Stop 无采集即 done）、会议状态对账（meetingStatus 十一键）、
  笔记落盘、历史列表（十四键）、打开历史会话快照、主题改名（目录 + 落盘随迁）。
  **本包不含音频/ASR/LLM 组件**：录音/转写/总结/翻译类命令按老架构失败路径如实回报
  （不静默丢包）；`localEngine{bundled:false,running:false}`、`llmConfigured:false` 为如实上报
- **会议域第二批（A.22）**：
  - **转写段确认整理**（`meetingUpdateTranscript`）：改说话人/正文真实落盘 + `transcript` 事件
    收口，失败占位段经人工修正即转正，正文改写后旧译文自动清空
  - **归档**（`meetingArchive`）：未完结/草稿会话落 `cancelled` + 结束时刻 + 状态事件
  - **资源管理器定位**（`meetingReveal`）：`explorer /select` 精确选中会话产物（纯文件名 +
    目录内 canonicalize 双重校验，拒路径逃逸）
  - **完整录音合并回放**（`meetingAudioMerge`）：切片按序拼接为 `recording-full.wav`
    （规范 44 字节头逐片校验、载荷总量缓存复用、补片自动重建、256MB 上限、并发门控）
  - **会议全文检索**（`meetingSearch`）：纯 Rust 词法扫描（新架构零 SQLite）命中
    标题/笔记/纪要/转写段四类来源；`semantic` 如实降级（无向量索引，不伪造结果），
    `hybrid` 按 lexical 执行并标降级
  - **LLM/ASR 三条命令已接线并如实回包**（`meetingSummarize`/`meetingTranslateSeg`/
    `meetingRetrySeg`）：守卫链与前置半段逐字移植（总结的笔记/标题/参会人**已真实落盘**），
    末段回老架构自身「LLM 未配置」/「ASR 未配置」文案 —— 与老版**未配置状态**行为一致
- **Vue RendererOptions 全量对齐**（11 必需 + 3 可选 nodeOp）：含 `insertStaticContent`
  的 HTML 片段真解析（`renderer-ops.js`，原 `dom-ops.js` 已折入）——查找面板首挂即炸的根因
- **设置面板（R2）**：真实 SettingsDialog 渲染 + 主题切换 + 键位表；settings.json 真实落盘
- **查找面板（R3）**：真实 FindPanel 浮层（多条件/连接词/大小写），sheet.rs 样式逐条对齐
- **工作区侧栏（R4）**：打开文件夹 / 懒加载目录树 / 最近工作区 + 别名 / 重启自动恢复
- **会话与崩溃恢复（R4）**：session.json 快照往返（含 BOM 位）、backup\.bak 全周期
  （写入/读回/候选检出/保存后单清/忽略全清）、启动横幅
- **跨文件查找替换（A.12–A.14）**：searchInFiles / replaceInFiles / searchCancel
- 中文 IME 内联组合；高 DPI 随系统缩放
- **会议域命令面（A.23–A.25）**：会议设置/参会人档案五条、跨根迁移、自动迁移接线全部落地
- **渲染保真 M1–M3.2（2026-10-21）**：布局引擎按 CSS 语义达标（display/position/overflow/
  scissor 裁剪，规则生效率 655/656 = 99.8%）；主题/字号/行距/字体族接线；`:hover`/`:focus`/
  `:focus-within`/`:disabled` 状态注入；`<select>` 单行控件 + 原生下拉接层 + 点击选中回写
  （真实事件链：展开 → 选中 → `change` → `v-model` → 标签与落盘变化）

## 尚未对齐（后续轮次）

**表单输入与滚动（M3.3/M3.4）**：`input`/`textarea` 已可点击置焦，但键盘打字、Tab 焦点序、
IME 组合路由与 `:focus-visible` 焦点环未接；容器滚动（`overflow:auto` 记 `scroll_y` +
滚轮按命中容器路由）未做，选项长列表超视口时只换展开方向、不滚动。
另：Markdown/SVG 预览（`PreviewPane` 当前为桩；插件预览器渲染函数已注册）、大文件标签的
UI 交互（换窗/查找面板入口待 EditorHost 桩替换）、i18n 全量。
桥命令面：**75/75 = 100%（A.24 收口，见台账）**；其中录音/转写/总结/翻译类
（`meetingSummarize`/`meetingTranslateSeg`/`meetingRetrySeg` + 采集域）**命令面已接线、
功能面依赖本包不含的音频采集与 ASR/LLM 组件**，按老架构「未配置」路径如实回包，不静默丢包。

## 已知观感差异（不是渲染故障）

窗口大面积深色 = **dark 主题 + 空文档**（老架构同为深色）。

- **打开文件后标签栏会出现该文件标签**（A.16 起 `fileOpened` 已贯通；`--shot-app-full`
  的 `startup_tab` 断言与打包版实测均通过）。空文档时显示空态遮罩（「暂无打开的文件」
  + 打开文件/新建文件按钮），与老架构一致。
- **编辑区底色是否铺满视口**仍待观感复核（老架构编辑器会铺满；列 R5 候选）。
- 大文件标签、Markdown 预览暂无 UI 入口（见上「尚未对齐」）。

## 目录

- `crabpad.exe`            主程序（bundle 经相对路径加载）
- `app-full-bundle.cjs`    真实 App.vue 整壳（默认）
- `chrome-bundle.cjs`      真实三件套（`--chrome-real` 中间态对照）
- `app-bundle.cjs`         App 骨架期占位三件套（`--app` 回归基线）
- `plugins\`               系统插件树（16 个内置语言插件：清单/脚本/Monarch 资源）
- `fonts\`                 随包 Noto Sans SC（OFL，系统无 CJK 时兜底）
- `Data\`                  便携数据根（settings/session/backup）
- `third-party\\`            第三方许可证清单：inventory.json（Cargo 包表 + bundle 实际消费的 npm 包 + 组件表声明输入）、
                          许可原文 texts/、NOTICES.md；帮助菜单「第三方许可」可直接查看。清单不是再分发放行，未解析项如实列出。

许可：本包代码随主仓许可；Noto Sans SC 见 fonts\OFL.txt（OFL）。
本地语音转写（内嵌 sherpa-onnx × SenseVoice）随包：许可见 asruntime\…\LICENSE 与
asr\models\sensevoice-small\licenses\SENSEVOICE_MODEL_LICENSE.txt（FunASR 模型协议）。
