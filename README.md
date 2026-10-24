# 🦀 CrabPad — 轻量文本编辑器（Rust 原生宿主 · wgpu 自绘 · Vue 运行时）

Notepad++ 简化版：**Rust 原生宿主（winit + wgpu + cosmic-text + Taffy）+ QuickJS 中的
Vue 3 运行时渲染 + Monarch 语法内核移植**，Windows 优先、单文件 exe。
低内存、秒启动、老电脑可用。

> **2026-10-19 工程融合**：`gui/` 原生方案已定为最终形态并上提为仓库根工程
> （原 `gui/src` → `src/`、`gui/tools` → `tools/`、`gui/assets` → `assets/`）。
> 旧 WebView2 宿主（WebHost COM + 编辑器全量前端）已退出主干，源码仅存于 Git 历史
> （冻结前 HEAD `e19fb49`；仓库外快照已于 2026-10-20 删除，需要时从 Git 取）。

## 架构

```
Rust 原生宿主（src/，单 exe）
 ├─ main.rs          无边框窗口 / 单消息循环 / 启动链 / 会议管线线程
 ├─ appshell.rs      桥命令白名单分发（与 ui/src/bridge/protocol 镜像）
 ├─ appstore.rs      settings.json 持久化（editor 子树）
 ├─ surface.rs       wgpu 绘制表面（字体图集 + 内容渲染）
 ├─ vline/           V 线：CSS 规则表 → Taffy 布局 → 图元绘制
 ├─ edit/            编辑内核：doc/rope、find、diff、monarch 语法、窗口调度
 ├─ large.rs         大文件切片模式   workspace_find.rs  跨文件查找替换
 ├─ format.rs        JSON·SQL·Markdown·XML 等格式化
 └─ meeting.rs       会议纪要：状态机 / 存储树 / 转写与纪要 / 存储根迁移
QuickJS 运行时（rquickjs）承载 Vue 3 组件树（ui/native/entries/vline.js → vue-bundle.cjs）
JS 桥：ui/native/** → *.cjs bundle（esbuild 产物，落 target/bundles）
语法内核：Monarch 移植（编译器 + 16 语言定义，自 ui/public/plugins 装载）
```

## 旧 WebView2 方案对照（已冻结）

| 维度 | 旧 WebView2 宿主 | 现最终方案 |
| --- | --- | --- |
| 渲染 | WebView2/Chromium DOM | 自绘（wgpu Vulkan 后端 + cosmic-text） |
| 前端 | Vite 打包 HTML/JS，浏览器渲染 | QuickJS 内 Vue 运行时 → V 线盒模型自绘 |
| 编辑内核 | 第三方编辑器全量 | Monarch 语法内核移植 + 自研 doc/find/diff |
| 运行时依赖 | 系统 WebView2 Runtime | 无外部运行时依赖 |

## 功能总览

> **口径说明（融合后）**：下面列的是**产品功能面**（旧 WebView2 版本已全量实现，原生版正在按
> 台账 `docs/superpowers/specs/2026-10-14-gui-poc-parity-ledger.md` 逐项对齐）。
> 原生侧**桥命令面已 75/75 全分派**，会议域命令面全对齐；但**组件面仍有两处桩**：
> 宿主原生大文件窗口入口（`fileLarge` 已发出、前端窗口 UI 未接线，故「大文件模式」当前
> 不可用）与 `EditorHost` / `PreviewPane` 两个桩（编辑器宿主、预览管线未接线，
> 故「预览」与「截图粘贴」当前不可用）。插件系统只保留静态贡献解析，第三方
> `main.js` 的 `activate(ctx)` 执行形态未实现。
> 会议存储：在会议设置里改存储路径会由**宿主自动发起整根迁移**（迁移完成后旧根清空，
> 失败源保留在 `editor.meetingStorageHistory` 并可重试，见台账 §1.9）。

### 编辑
- **多标签页**：新建 / 关闭 / Ctrl+Tab 切换、脏标记圆点、标签类型图标（Lucide SVG）
- **编码自动检测与写回**：UTF-8 / GBK / UTF-16LE / UTF-16BE（BOM 优先 → chardetng 启发式）
- **格式识别**：JSON / SQL / Markdown / XML / YAML / INI / 脚本 / 主流编程语言语法高亮（Monarch）
- **大文件模式**：超阈值进入只读窗口，切片编辑（偏移写回）、流式全文查找、滚动驱动自动换窗
- **列模式**：编辑器列选择（Alt+Shift+Insert）+ Alt+滚轮纵向列选择；自动换行开关
- **同文件分屏对照**（双视图）、彩虹括号

### 行操作与编辑增强（IDEA 键位）
- 注释：行注释 / 块注释（Ctrl+/、Ctrl+Shift+/）
- 大小写：大写 / 小写 / 标题（Ctrl+Shift+U/L/T）
- 行变换：排序（数字感知）/ 去重 / 删空行 / 行转置（Alt+Shift+S/D/R/E/T）
- 复制 / 删除 / 上下移动行（Ctrl+D / Ctrl+Y / Alt+Shift+↑↓）
- 右键上下文菜单（含 JSON 压缩 / escape / unescape）

### 格式化（经桥调 lang.rs，不重复前端实现）
- **JSON**：格式化 / 压缩 / escape / unescape（serde 快路径 + JSONC 容错）
- **SQL**：CASE WHEN 缩进、子查询跟随式、多字符运算符修正
- **Markdown**：格式化
- **XML**：格式化

### 查找与替换
- 单文件查找/替换（区分大小写、正则、命中全量高亮、失败反馈）
- **多条件查找面板**：包含/开头/结尾/整词 × 并且/或者/排除，汉字规则组合
- 查找历史、深浅主题
- **跨文件查找/替换**：工作区根目录 + 通配过滤 + 全词匹配 + 部分成功语义

### 预览
- **Markdown 预览**：分屏 + 滚动同步，本地图片 base64、远程图片懒加载，GFM 表格/任务列表/嵌套列表折叠
- **SVG 预览**：img + data URL，实时刷新，残缺 SVG 错误占位
- **截图粘贴落盘**：微信/QQ 截图 Ctrl+V → 自动存 `assets\截图-时间戳.png` 并插入 Markdown 链接

### 工作区
- 打开文件夹为工作区、侧栏目录树（懒加载展开）
- 最近的工作区子菜单（置顶去重截断 10，可单条删除，重启自动恢复上次工作区）

### 会话与安全
- 自动保存（可配间隔）+ 会话恢复
- 定时备份（.bak）+ 崩溃恢复横幅（逐个恢复/忽略清除）
- 文件丢失保存守卫（fileSaveMissing 确认重建）

### UI 与设置
- 单行标题栏菜单（文件/编辑/视图/运行/帮助）
- 状态栏（编码 / 格式 / 光标 / 大文件徽标 / 列模式徽标）
- 设置面板：字体 / 中文字体 / 界面字体 / 行间距四档 / 深浅主题 / 快捷键录制（冲突检测）/ 大文件阈值 / 远程图片直载
- 深浅主题三处同步（chrome / 编辑器 / 预览）、界面语言中英文
- 运行外部命令（宏替换）
- 原生启动画面（消除白屏）

### 分发与平台
- 交付形态 = **exe + 同目录外置资产**（bundle / lang / fonts / `assets.manifest.json`）；
  exe 本体约 15.6 MB，整包约 36.7 MB（含随包 CJK 兜底字体 20 MB + 16 语言包）
- 数据根：**便携** = `Data\portable.marker` 存在 → `<包>\Data`；**安装版**（无 marker）→
  独立 `%APPDATA%\CrabPadVline`（不与老架构同名共根，见设计规格 §6.5 改判）
- `--shot-app-full` 全帧表截图回归基建（当前 42 帧：三主题 / 字号（settings 直写 + **菜单路径
  增减**） / settings+find 几何 / 下拉选中 / 六菜单 / 二级与三级子菜单 / SIF / 容器滚动 /
  会议域五帧 / 大小写变换 / **真鼠标拖选** / 窗口描边像素对账 + 任务栏图标档位）
- 打包：`tools\build-all.ps1 -Checks -Installer` → `target\dist-app\crabpad-vline` + zip +
  `target\installer\CrabPad-VLine-Setup-<ver>.exe`（Inno Setup 6，V 线自有脚本
  `tools\crabpad-vline.iss`，与老版 AppId 独立可并排共存）
- **资产对账**：exe 启动时（建窗之前）校验当前 bundle 与 `assets.manifest.json` 的 sha256，
  不符一次性弹窗拒绝加载；清单缺席（源码树/`cargo run`/`--shot`）跳过校验
- 可选双层代码签名（`CRABPAD_SIGNTOOL_CMD`）

## 快捷键（默认，可自定义）

| 快捷键 | 功能 |
| ------ | ---- |
| Ctrl+N / O / S / Shift+S | 新建 / 打开 / 保存 / 另存为 |
| Ctrl+W / Ctrl+Tab | 关闭标签 / 下一个标签 |
| Ctrl+F / Shift+F | 查找 / 跨文件查找 |
| Ctrl+Alt+L | 格式化文档 |
| Ctrl+Shift+V | 预览 |
| Ctrl+G | 跳转到行 |
| Ctrl+Z / Y | 撤销 / 重做 |
| Ctrl + / - | 放大 / 缩小字号 |
| Alt+Shift+Insert | 列模式 |
| Alt+滚轮 / Alt+Z | 列选择 / 自动换行 |
| Ctrl+(Shift+)/ | 行注释 / 块注释 |

全部可自定义动作见 `ui/src/keys.ts` 的 `DEFAULT_KEYS`。

## 构建

```sh
# 需要 rustup stable-x86_64-pc-windows-msvc + Node 22+（仅用于重打 JS bundle）
rustup default stable-x86_64-pc-windows-msvc
cargo build --release --offline   # 生产构建（依赖已缓存可 --offline）
target\release\gui-poc.exe [file...]
```

JS bundle 的产出与入库口径：五档 bundle 全是构建产物，**一律落 `target/bundles/`、不入库**
（全新克隆先打一次；未构建时宿主按「bundle 缺失」可读地 fatal，不会静默回退）。仓库根的
`crabpad.js` 是**唯一入口**（缺省整壳）；其余四档开发/中间态入口住 `ui/native/entries/`，
共享渲染器与宿主 shim 住 `ui/native/components/`。改动任一处都要重打（在仓库根执行）：

```sh
node tools/build-ui.cjs            # 五档入口 → target/bundles/*.cjs + build-id.txt
npm run bundle                     # 等价（同一脚本）
```

## 目录

```
src/            Rust 宿主（appshell/appstore/surface/view/vline/edit/large/format/meeting…）
  bin/k0.rs     K0 渲染基线对照工具
tools/          检查器与回归工具（verify.cjs 一条命令、probe-*.cjs、
                check-coverage-tools.py、package-app.ps1、build-all.ps1）
  tests/        Node 检查器自测（node --test）
src/tools/      覆盖率/台账/CSS 规则表/字体与 sha256 对账 + 装载预检五档 + 批次证据归档的
                **实现**（控制台壳 `src/bin/crabpad-tools.rs` → `target\release\crabpad-tools.exe`）
ui/             组件与协议真源（ui/src/**）、插件资源 ui/public/plugins、原生 JS 渲染器 ui/native/**
assets/         字体 + 窗口图标
testdata/       测试样本与 golden 基线
docs/           设计规格 / 计划 / 台账（docs/ 被 .gitignore 忽略，改动需 git add -f）
crabpad.js      唯一 JS 入口（esbuild 源；其余入口在 ui/native/entries/）
target/bundles/ 五档 JS bundle（构建产物，不入库）
```

## 测试

```sh
cargo test --offline --release --lib     # 宿主全量单测（当前 532 passed / 0 failed / 1 ignored）
cargo check --offline                    # 最快编译校验
node tools/verify.cjs                    # ★ 全套闸门一条命令：14 项逐条打印退出码/verdict，
                                         #   任一红即 exit 1（= 下列 5 个装载预检 + 4 个工具壳
                                         #   对账 + 口径锁 + 检查器自测 + 三套 --shot* 截图回归）
                                         #   三套截图档退出码不对称（--shot-app-full / --shot-vline
                                         #   失败也退 0），故闸门按「exit=0 且 stdout verdict 为真」
                                         #   双闸收口；缺 release 二进制时截图档照记 FAIL
                                         #   同一入口也可作为 build 的一步：tools\build-all.ps1 -Checks
                                         #   ★ 每步原始输出留底 `target/verify/logs/<序号>-<闸门名>.txt`
                                         #     + 一张结论表 `target/verify/verdict.txt`

target\release\crabpad-tools.exe archive-evidence <批次标签>
                                         # 收口归档：把 target/verify 整棵（结论表 + 14 份日志 +
                                         #   三套截图）+ 打包对账搬到 docs/test-evidence/<批次标签>/
                                         #   并自列 sha256 清单。四条 fail-closed 判据：缺结论表 /
                                         #   日志数 ≠ 闸门行数 / 打包三件套不齐 / 批次目录已存在
                                         #   ——全都在归档**之前**拒绝（build-all ⓪ 步每次清空
                                         #   target/，不搬出来「本轮 32 帧 fails=0」就只剩一句话）

# —— 单项入口（只想跑其中一条时）——
#   ↓ 装载预检五档：2026-10-23 第十五批 D 起住 `src/tools/check.rs`，跑的是**产品真正
#     使用的 QuickJS**（原 `tools/check-*.cjs` 是 Node V8 替身，「预检绿、真机红」的
#     环境差就此消失）。需先有 bundle：node tools/build-ui.cjs
target\release\crabpad-tools.exe check-bridge
                                         # 桥通道：chrome.webview 收发语义（对象入队/保序/退订）
target\release\crabpad-tools.exe check-app
                                         # 真实 App.vue 整壳装载 + store 驱动重渲染
target\release\crabpad-tools.exe check-chrome
                                         # chrome 三件套装载 + 事件回流（末段依赖面 survey 只打印）
target\release\crabpad-tools.exe check-kernel
                                         # 内核桥两路：无 __kb 退化内存表 + 有 __kb 落 Rust rope
target\release\crabpad-tools.exe check-stores
                                         # documents store 驱动（含关闭确认结算；survey 只打印）
#   组件场景档不在这里：MessageBox/RecoveryBanner/FileIcon/AboutDialog 四场景的判据
#   由 --shot-ui 场景表逐条覆盖并附像素对账（`node tools/check-ui.cjs` 已随之删除）
node --test "tools/tests/*.test.cjs"     # 闸门判据自测（当前 7 项，含 verify.cjs 的 gate 区分力
                                         #   + 闸门表指向工具壳 + 日志留底文件名可复原）
#   ↓ 这四条 + styles/prepare-fonts/sha256-const 同住 src/tools/，共用一个控制台壳
#     （2026-10-23 第十五批 C 起；原 tools/*.py 与 tools/vue-nativec/* 已删）
target\release\crabpad-tools.exe ledger-complete
                                         # 台账完整性（无老架构 src/bridge.rs 时降级：只提示、不校验，见下）
#   融合后 src/bridge.rs 已归档到仓库外。要真做逐条核对：
#   git show HEAD:src/bridge.rs > <归档目录>/src/bridge.rs
#   target\release\crabpad-tools.exe ledger-complete <归档目录>   # → 75/75 命令在台账中逐一出现
#   A.27：显式传入的路径不可用 / 文件存在但解析不出 enum Inbound 时均非零退出，
#   不再把它们当「已归档」降级放行
target\release\crabpad-tools.exe coverage-bridge
                                         # 桥覆盖率（75 条命令，当前 75/75 已分派）
target\release\crabpad-tools.exe coverage-reach
                                         # UI 可达性（老侧降级：不校验老分母，末段有提示）
#   要真校验老侧分母（不必把归档文件拷回工作树）：
#   target\release\crabpad-tools.exe coverage-reach <归档目录>   # 或 CRABPAD_OLD_BRIDGE=<归档目录|文件>
#   注意：文件**存在但提取不到命令**时工具会非零退出（解析口径失效 ≠ 文件已归档）
python tools/check-coverage-tools.py     # §0 口径自检（工具路径存在 + UTF-8 守卫 + 断言 C/C6–C15）
#   A.26b：C6 会真起子进程验证「外部指向入口」确实生效
#   A.27：C7–C12 核对**打印出来的老分母**确实取自给定归档（假归档 2 条臂 ⇒ 必须打印 2）、
#   解析失败必须非零退出、候选按 `fn parse_inbound` 挑、真缺失仍降级 exit=0、
#   非 UTF-8 二进制归档不得抛 traceback（须走同一 broken 归因）、
#   显式指定的归档路径不可用必须非零退出且不得套用「已归档到仓库外」（C12）
#   A.27 同族：C13 真跑 ledger-complete 三态——无参数且无文件⇒exit=0
#   并明示未校验；显式给不存在目录⇒非零（argv 与 CRABPAD_OLD_BRIDGE 双入口都要）；
#   文件存在但提取不到⇒非零
#   A.28：C14/C15 归档**不可读**（如 src/bridge.rs 是目录 ⇒ PermissionError）不得抛
#   #   traceback，须走 broken 归因并先打印「读取失败：<原因>」；而「读得到但无命令臂」
#   #   绝不能也自称「读取失败」（exists() 只说明名字有东西，不说明能读出内容）
target\release\crabpad-tools.exe coverage-sheet
                                         # sheet.rs 手写注册 vs CSS 声明 class 对账
                                         # （读 target/native-styles.json，先跑 … styles 生成）

cd ui && node --test                    # 前端单测（当前 83 passed / 0 failed，12 个 mjs）
cd ui && node --test "tests/*.test.mjs" # 同上（显式 glob，等价）
```

截图/窗口回归：`<target>\release\gui-poc.exe --shot-app-full <out.png>`；
`tools\smoke-window.ps1 -Suite all`（活窗冒烟六例一条命令）；
`tools\probe-window.ps1 -What styles`（活窗样式/无边框判据）/ `-What content`（PrintWindow 取像，
只能判「在不在画」，UI 保真看 `--shot*`）；
打包一条命令 `tools\build-all.ps1 -Checks -Installer`（bundle → CSS 规则表 → cargo release →
全套闸门 `tools\verify.cjs` → `tools\package-app.ps1` → ISCC；产物 `target\dist-app\crabpad-vline`
（双击 `crabpad.exe` 即真实整壳，零参 == `--app-full`）+ zip +
`target\installer\CrabPad-VLine-Setup-<ver>.exe`）。闸门红了不组包。
脚本与打包按 `$env:CARGO_TARGET_DIR` 解析产物路径（未设则回退仓库内 `target`）。

## 环境备忘（本机）

1. 必须 MSVC 工具链（GNU 产物在本环境被拒绝执行）
2. 360 杀毒会锁编译产物 `target\`，构建期间需暂停防护
3. 排障：设 `CRABPAD_DIAG=1`，日志落盘至数据根 diag 文件
4. `target/` 可随时重建；2026-10-20 起构建缓存已回到仓库内 `target\`（原仓库外
   `D:\cache\code_agent\gui-build-cache\gui-target` 已整体搬入并删除该外部目录），
   直接 `cargo` 即可，无需再设 `CARGO_TARGET_DIR`
