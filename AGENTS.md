# AGENTS.md — CrabPad

本文件是给 AI 编码代理的工作说明。在 CrabPad 仓库改代码的任务，请先读本文件并遵守约定。

## 项目是什么（2026-10-19 融合后）

CrabPad 是一个 **Rust 原生宿主 + wgpu 自绘 + QuickJS 中的 Vue 3 运行时** 的轻量文本编辑器
（Windows 优先，单 exe，无外部运行时依赖）。

> **重大变更**：`gui/` 原生方案已定为最终形态并融合为仓库根工程（原 `gui/src`→`src/`、
> `gui/tools`→`tools/`、`gui/assets`→`assets/`）。**本文件下方「分期状态」P0–P7 记录的是
> 已冻结的旧 WebView2 宿主**（`WebHost COM + Monaco 全量前端`），其源码已退出主干，
> 仅存于 Git 历史（冻结前 HEAD `e19fb49`，仓库外快照已于 2026-10-20 删除，
> 内容可从 Git 逐字节恢复）。阅读旧分期记录时请按「历史背景」理解，
> 不要据其判断当前代码位置。
>
> **老架构留底分支 = `release/webview2`**（并入前的 `main`）：含 `src/webhost/`、
> `assets/webhost/HostApi.h` + HostLoader.dll、Monaco 全量前端工程与 Inno 安装脚本。
> 要跑老版本或对照老架构行为，直接检出该分支，不要往主干拷回。
>
> 需要老架构权威面时（如 `tools/coverage-reach.py` 的老分母校验）按需从 Git 取，
> **不要拷回工作树**（会变成可被误提交的未跟踪文件）：
> ```
> mkdir %TEMP%\oldsnap\src && git show e19fb49:src/bridge.rs > %TEMP%\oldsnap\src\bridge.rs
> python tools\coverage-reach.py %TEMP%\oldsnap
> ```
> 实测该路径输出与已删快照完全一致（老架构入站命令 75 / 新架构已分派 75，exit=0）。

- 窗口外壳：Rust + winit（无边框圆角窗口、边缘缩放、DPI 感知、单消息循环）
- UI 渲染：wgpu（Vulkan 后端）+ cosmic-text + Taffy，V 线把 CSS 规则表编译成盒模型自绘
- JS 运行时：rquickjs 承载 Vue 3 组件树（`vline-entry.js` → `vue-bundle.cjs` 等已提交 bundle）
- 编辑内核：Monarch 语法移植（`src/edit/monarch/`，16 语言）+ 自研 doc/find/diff/大文件切片
- Rust 宿主服务：桥命令分发（`src/appshell.rs`）、文件 IO/编码检测、格式化（`src/format.rs`）、
  设置持久化（`src/appstore.rs`，`settings.json`）、会议纪要全管线（`src/meeting.rs`）

### 当前工程约定（融合后）

- 根 `Cargo.toml` = 原生工程（package `gui-poc`），产物 `target\release\gui-poc.exe`
- `ui/` 仅保留**协议镜像**（`ui/src/bridge/protocol/`）、插件资源与 Monaco vendored 资源；
  Vite 前端不再是运行主体
- JS bundle 已提交；改动 `*-entry.js` 后在根跑 `node tools/build-ui.cjs` 重打
- 检查器：`node tools/check-{bridge,app,chrome,kernel,stores,ui}.cjs`、
  `python tools/{coverage-bridge,coverage-reach,check-ledger-complete,check-coverage-tools}.py`、
  `python tools/vue-nativec/coverage-sheet.py`；自测 `node --test "tools/tests/*.test.cjs"`
- 台账：`docs/superpowers/specs/2026-10-14-gui-poc-parity-ledger.md`（`docs/` 被忽略，改动用 `git add -f`）
- **A.26 工具降级态必须自曝**：融合后老架构 `src/bridge.rs` 归档到仓库外 ⇒ `coverage-reach.py`
  拿不到老分母。它现在会打印「老架构入站命令: 不可用（bridge.rs 已归档，未校验）」并跳过老侧
  比对——**降级态的「宿主臂」一列全为「有」属定义使然、不含信息**，不得当老侧校验结论引用。
  要恢复老侧校验（**不要把归档文件拷回工作树**，会变成可误提交的未跟踪文件）：
  `python tools/coverage-reach.py <归档目录>` 或 `python tools/coverage-reach.py <归档>/src/bridge.rs`
  或设 `CRABPAD_OLD_BRIDGE=<归档目录|文件>`（`_resolve_old_bridge()` 三级解析；已回测 75/75 无漂移）。
  `check-coverage-tools.py` **断言 C** 锁住这几处（降级记账 / 比对门控 / 读者提示 /
  外部指向入口 **C5** / 入口真的生效 **C5b** / 同族 `check-ledger-complete.py` 降级态明示
  「本次未做任何校验」），防「工具用自己的数自证自己」复发
- **A.26b 静态锁必须配行为探针（C6）**：C1–C5c 全是源码字面匹配，实测在
  `_resolve_old_bridge()` 首行插 `return <死路径>` 短路，三处字面标记仍在、**断言全绿而
  入口已死**。C6 起真子进程：临时归档目录 + argv/env 双入口 import 模块、读回 `OLD_BRIDGE`
  比对其真实解析结果（RED 注入短路 → 2 条问题，GREEN → 0，耗时 0.32s）。**凡新增静态锁，
  都要问一句「这个判据能不能被一行改动绕过而不改变字面」**
- **A.27 C6 只锁「解析到哪个文件」，不锁「打印的分母取自哪个文件」**：实测 `old_commands()`
  解析为空时 `return implemented_commands()`，则表头仍打「老架构入站命令: 75」（实为新架构数）、
  降级文案消失、**C1–C6 全绿 exit=0**。故补 **C7–C12 数据来源行为探针**（真跑工具核对打印数字
  与退出码）：C7 假归档 2 条臂 ⇒ 分母必须打印 2；C8 文件存在但提取不到命令 ⇒ 必须非零退出并
  说「存在，但从中提取不到任何入站命令」（`broken` 态，不能混成 `degraded`）；C9 归档内
  `src/bridge.rs` 是假的、顶层 `bridge.rs` 是真的 ⇒ 必须选能解析的那份；C10 真缺失（且未显式
  指定路径）⇒ 仍降级 exit=0 且标「不可用（未校验）」；C11 归档是非 UTF-8 二进制 ⇒ 须走同一
  `broken` 非零退出，不得抛 `UnicodeDecodeError` traceback（`region()` 严格解码曾如此）；
  C12 **显式**指定路径（argv/env）却不可用 ⇒ 必须非零退出且不得套用「已归档到仓库外」
  （实测旧实现 exit=0 静默降级，把误配置说成仓库事实）。七个变异体分别被 2/3/1/2/1/3/1 条断言抓住
- **A.27 C13 同族必须一起收**：`check-ledger-complete.py` 同样是「显式给路径」的工具，
  实测对显式传入的不存在目录 ⇒ exit=0 + 「已归档到仓库外」，对存在但解析不出
  `enum Inbound` 的文件也降级放行——与 C12 是同一缺陷的两个实例。C13 真跑三态（无参数无文件
  ⇒ exit=0 并明示未校验 / 显式路径不可用 ⇒ 非零 / 文件在但提取不到 ⇒ 非零）。
  教训：修了一处同族缺陷，必须把同族其余成员一起收，否则锁只锁住自己写的那份
- **A.27 三态记账**：`degraded`（未指定路径 + 工作树无文件 = 仓库事实）、`broken`（文件存在但
  解析不出 = 口径失效）、`typo`（显式指定却不可用 = 路径打错）三者互斥，任何「把不同原因说成
  同一个」都会让一次真实故障看起来像一次正常降级
- **A.27 候选按「含 `fn parse_inbound`」挑，不按存在性**：归档根目录里 `src/bridge.rs` 与
  顶层 `bridge.rs` 可能同时存在（真/假各一），只按 `os.path.exists` 取首个会拿到假的那份，
  然后误报「找不到老架构权威面」并降级放行
- **A.28 `exists()` 不等于「读得出来」（C14/C15）**：归档里 `src/bridge.rs` 是**目录**时
  `os.path.exists()` 仍为 True，`open()` 抛 `PermissionError`（Windows）——
  `check-ledger-complete.py` 直接崩栈，`coverage-reach.py` 则被 `region()` 的 `except` 吞掉、
  转而怪「提取口径失效」。**退出码都是非零，所以既有「非零退出」断言抓不住**，错的是归因方向。
  现在两工具都记账读失败原因（`READ_ERROR` / `READ_ERRORS[path]`），broken 分支先打印
  「读取失败：<原因>」。C14/C15 锁这条，并且**要求「读得到但没有命令臂」时不得出现「读取失败」**
  ——两种原因折叠会把「你给的是个目录」误导成「解析器坏了」。
  教训：`exists()` 只回答「这个名字有没有东西」，不回答「它是不是可读的文件句柄」
- 已验证基线（2026-10-21 M3.2 收口后）：`cargo test --offline --release --lib` **392 passed / 0 failed / 1 ignored**；
  `--shot-app-full` **十八帧 fails=0**（含 `theme-light/green/dark` + `fontsize-20` +
  `settings_geometry`/`find_geometry` + `pick`/`pick-applied`）；6 个 JS 检查 + 2 个工具自测 + 5 个 Python 工具 exit=0；
  `smoke-app-window.ps1` / `smoke-vline-window.ps1`（4 例）PASS；`package-app.ps1` 产出 31.9 MB 目录 + zip
- **原生基础盘 M2（A.29–A.31）**：`settings.editor.theme` → chrome 样式层 + 编辑器 token
  同源换肤（已开标签即时）；`Scale` 由 `fontSize/lineHeight/uiFontSize` 派生（8–40 / 1.0–3.0 /
  9–24 钳位）；`Style.font_family`（回退列表）贯通绘制与测量（view 四函数 + IME/命中）。
  根因修复：根节点 CSS key 的 tag 原为 `"ROOT"`，`body` 规则永不命中 ⇒ 字号/字体继承断链，
  现映射为 `"body"` 并保留 `:root`/`data-theme`。
- **原生基础盘 M1（A3.1–A3.3 + A.4）已完成 2026-10-21**：display/position/inset/overflow +
  缺省 Block + `display:none` 过滤 + scissor 裁剪/box-shadow；CSS 规则表切**权威层**
  （`apply_path` 覆盖 `sheet.rs`，逃生门 `CRABPAD_CSS_LAYER=0` / `CRABPAD_CSS_AUTHORITY=0`）；
  `calc/clamp/min/max` + `vw/vh/%` 按逻辑视口定值；规则生效率 655/656 = 99.8%；
  设置/查找几何断言入十五帧回归。执行记录见 `native-plan-v2.md` §6.2/§6.3。
- **原生基础盘 M3.1（2026-10-21 已完成）**：CSS 状态伪类注入——`:hover`（悬停链）/`:focus`/
  `:focus-within`/`:disabled` 作为 Key.attrs 标记参与匹配，`:not(...)` 参数在编译器保留；
  `hit_test_deep` 供非 clickable 控件命中与 hover 判定；AppShell 维护 mouse_inside/hover/
  focus/overlay_layout。执行记录见 `native-plan-v2.md` §6.4。
- **原生基础盘 M3.2（2026-10-21 已完成）**：`<select>` 单行控件 + `Overlay::Picker` 下拉接层 +
  真实点击回写。分工：**选项真相在 JS 假 DOM**（`selectInfo{id}` 取表 / `selectPick{id,index}`
  落位并合成 `input`/`change`，越界与禁用项拒绝），宿主只管渲染与几何；JS 每次 take 前推
  `__selectedLabel`/`__selectedIndex`/`__selectMaxLabel`，布局按**最宽选项**量宽（宽度不随选中抖动）
  并预留 `font_size×0.9` 给 paint 画的 ▾，option 子树不进布局。选中走
  `act('picker.pick') → drain_acts → selectPick → keep=None`（收层同时清 hover/overlay 布局缓存）。
  三条**血训**：① Vue 单选 `setSelected` 只改 `selectedIndex`、不回写 `option.selected`
  （浏览器由原生 DOM 联动），假 DOM 必须自己三级兜底，否则永远选中第一项；② overlay 挂载根
  （tag `OVL`）被映射成 `body` 以继承 CSS，于是 `body{background:var(--chrome)}` 把整片 chrome
  盖成不透明——只对 `OVL` 摘 `background`；`scale` 必须在 props **顶层**（`px()` 读
  `overlayProps.scale`），塞进子对象静默退化成 1（症状 = 行高/字号减半）；③ **布局测量与绘制
  必须同一套 `Attrs`**——measure 闭包曾不带 `font-family`，与 paint 量宽不一致（实测 171 vs 185），
  rect 按窄给而 paint 按宽折行，单行高容器把第二行裁掉 = 选项/hint/标题栏尾部消失；
  修复 = `paint::attrs_of` 提 `pub(crate)`，回归锁 `layout_measure_and_paint_use_same_font_family`。
  **取证手法**：`--shot-app-full` 写的是 **BMP**（PNG 另转，`target/bmp2png.ps1`）——判像素前务必
  转本轮产物，陈旧 PNG 会让人误判「修复没生效」；诊断须在 compose 同链路取
  （clone → resolve → layout → paint），直接 paint 未 resolve 的树会退回缺省 13px 得出假结论。
  执行记录见 `native-plan-v2.md` §6.5、台账 A.33。M3.3 input/textarea 键盘与 IME /
  M3.4 容器滚动已分别在后续批次完成（M3.4 见下方第十批条）
- **原生保真热修四批（2026-10-21，设计规格
  `docs/superpowers/specs/2026-10-21-native-fidelity-hotfix-and-packaging-design.md` §2–§13）**：
  缺省主题 / 菜单接层 / 帧调度 / 打包管线（§2–§7）→ 首屏底部黑条（§11）→ 编辑器层几何兜底
  （§12）→ 窗口描边 + 事件模型（§13）→ 应用图标 + 首屏落位（§12.5–§12.6）。**当前基线**：
  `cargo test --offline --release --lib` **419 passed / 0 failed / 1 ignored**；
  `--shot-app-full` **26 帧 fails=0**（新增
  `frame edge`（描边像素对账）与 `press miss_editor=true title_mousedown=true`（事件语义
  结构判据）两条闸）；`tools/package-app.ps1` 产出 32.6 MB 目录 + zip。四条**血训**：
  ① `clickable` 绝不能按「带任意 `on*` 属性」判——只挂 `@contextmenu` 的大容器会吞掉每一次
  左键，只有按压族（click/mousedown/mouseup/dblclick）参与命中，且 `tap` 必须**单事件 +
  带坐标**（无参全量派发 = 「点哪儿都开第一个菜单」，Vue 修饰符还因 `ev.target` 缺失静默失效）；
  ② 无边框窗的边界色不能复用 `--border`（那是按「贴在自己底色上」设计的分隔线色，light 下
  与 `--surface` 只差 23 档），要向 `--text` 混 45% 取中灰、画在**所有层之上**、最大化时不画；
  像素断言一律以 BitBlt 桌面真值为准，PrintWindow 会给无边框 winit 窗合成出假标题栏；
  ③ V 线工作树**必须有能跑的 build.rs**（本 worktree 是裁剪工作树：148 个 HEAD 跟踪文件
  不在盘上，`build.rs` 曾是其中之一）：winit 窗口类 `hIcon = 0`，exe 无资源表 ⇒ 任务栏与
  资源管理器双双退回通用图标，而「窗口内图形齐了」并不等于「图标实现了」。图标 ID 由
  `main_icon_id_is_first_rc_icon` 钉在 `crabpad.rc` 文本上——`LoadImageW` 失败是静默的。
  **回主干注意**：V 线这份 `build.rs` 不含主产品的「ui/dist → assets_table.rs」内嵌段
  （V 线 src 对它零引用，走外置 bundle），合并时勿整体覆盖；
  ④ 建窗**只给尺寸不给位置**会被 Windows 按层叠放置，200% DPI 高屏上实测把 1440 高的窗
  底边推到工作区外（状态栏整条被任务栏吃掉，且 26 帧回归全绿——它拍的是客户区不是屏幕）。
  落位要走 `appio::primary_work_area` + `place_in_work_area`（工作区内钳位居中），
  且尺寸按**请求值**算而非当场 `inner_size()`：建窗瞬间系统报 2160x1331、随后才纠正到 1440。
  M3.3 键盘/IME 与 M3.4 容器滚动已在后续批次完成（M3.4 见下方第十批条）
- **原生保真热修第五/六/七批（2026-10-22，设计规格 §14–§18）**：⑪ 浮层阴影由「4 层实心近似」
  改解析式模糊（一条阴影一个 quad，`uv.x=-3`）；⑫ 查找弹窗补三条 CSS 契约（`[type='text']`
  属性键、`uv.x=-4` 解析式边框环替代「填色+覆盖」、`align-self` 三态）；⑬ 菜单补
  `mouseenter/mouseleave` 链差集派发 + `<nav>` 移出立即收起；⑭ 标题栏三钮从 Unicode 字形改
  内联 SVG（字形按内容原点落墨，flex 只会居中盒子）；⑮ 二级菜单不可达——hover 命中改读
  compose 缓存的**解析副本**（live 树无 CSS `z-index`/`display`，下拉越出 nav 即 miss，
  nav 收 `mouseleave` 关菜单），标题悬停即开（Element UI 语义），`.submenu` 由无效的
  `calc(100% - 4px)` 改 `left:100%; margin-left:-4px`。
  **当前基线**：`cargo test --offline --release --lib` **428 passed / 0 failed / 1 ignored**；
  `--shot-app-full` **25 帧 fails=0**，新增 `window_icons PASS（三钮墨迹居中 ±2px）`、
  `menu_hover PASS（悬停切换 + 移出关闭）` 与 `menu_sub PASS=true` 三条闸。四条**血训**：
  ① **UI 真源在主工作树 `D:/cache/code_agent/workspace/te/ui/src`**——`app-full-entry.js`
  用 8 条绝对路径 import 它，本工作树 `ui/src` 只是镜像；只改镜像应用零变化，改完必须
  `node tools/build-ui.cjs` 重打 bundle（gitignore），`native-styles.tbl` 也从主工作树 CSS
  重新编译；② 原生壳 `host-shims.js` 的 `setTimeout` 是**计数桩**（回调永不执行），
  任何「宽限定时器」在真机上都会静默失效，菜单关闭必须即时；③ 窗口按钮像素闸门必须按
  每个 **button 自己的 rect** 量（不是容器宽 ÷3），且两端内缩 4px——最右按钮紧贴 2px
  窗口描边，不内缩会把描边当墨迹、中心假偏 17px；④ **绘制与命中必须消费同一份解析结果**：
  命中/层叠依赖的 `z-index`/`display`/`pointer-events` 只在解析副本里，用 live 树做
  `hit_test_deep` 会让越出导航矩形的下拉永远 miss；CSS 百分比 inset 写进 `calc()` 会整条
  静默失效（退化为 `auto`），偏移一律 `left:100%` + `margin-left`。
- **原生保真热修第八批（2026-10-22，设计规格 §19）**：⑯ 跨文件查找面板「全透明 + 无光标」。
  ① 几何根因：`editor_rect_from` 上缘原取标签条底缘，`.sif-panel` 在 `.editor-stack`
  之前占流高 → 编辑器层从面板内部起画，行号/文本/当前行色带整层盖住面板（视觉透明 +
  点击被编辑器层吃掉）。改取 `.editor-stack` 顶缘，stack 缺席回退旧口径（回归断言在
  `editor_rect_never_falls_back_to_titlebar`）；② 焦点：`focusPattern()` 的
  `querySelector` 在假 DOM 无选择器语义 → 改模板 ref；Enter 的 `instanceof HTMLElement`
  恒 false → 改 tagName；③ `patchProp` 同步 `__className` 供 `VLINE.inputs` 探针；
  ④ 视觉重做三行分组（查找 / 替换 / 目录+过滤，对齐 JetBrains Find in Path 与 VS Code
  search），焦点环 border+box-shadow，状态行 `flex:1` 推 × 到右缘（native 无
  `margin:auto`），主按钮禁用 dim（`opacity:.45`）。**当前基线**：432 lib 单测 /
  83 前端单测 / 28 帧 `fails=0` / 686 条样式规则 / `app-full-bundle.cjs` 434.8 KB。
  血训：面板「透明」先查编辑器层视口几何，别先怪背景色；UI 改完必须重打 bundle +
  重编 `native-styles.tbl`（两者都是构建产物，只改源码等于没改）。
- **原生保真热修第九批（2026-10-22，设计规格 §20）**：⑯ 续——SIF 按参考图一改为
  **单行浮动搜索卡 + 渐进披露**（560 逻辑 px 上限；主行 = 放大镜/输入/0-0 计数/Aa/
  整词/交换图标/查找/×；替换行与目录编辑行均由图标/chip 唤出、默认不存在；禁用主按钮
  改描边幽灵钮，输入即变实心白）。**P0 布局根因**：`v-if` 关闭分支的注释锚点被假 DOM
  建成零尺寸元素，flex `gap` 对每个注释照收一份（面板多出 56 物理 px 空白）——修复
  `create_nodes` 跳过 `Kind::Comment`，新增单测 `comment_nodes_do_not_consume_flex_gap`
  （影响所有含 `v-if` 的 flex 容器）。**基线**：433 lib 单测 / 29 帧 `fails=0`
  （新增 `sif-replace` 帧，`sif-closed` 顺延 28）/ 707 条样式规则 /
  `app-full-bundle.cjs` 439.8 KB（build-id `e19fb49+2026-10-22T03-11-00-239Z`）。
  血训：原生 flex 出现莫名空白，先查不可见节点是否仍占盒，别先调 gap/padding；
  静态 SVG 走 insertStaticContent 旁路，图标缺属性只能从 dom-ops 解析器查。
- **原生保真热修第十批（2026-10-22，设计规格 §21）**：M3.4 容器滚动 + DWM 圆角 +
  失焦描边 + SVG `fill` + 图形账目复核。**M3.4 契约三层**：① `VLayout::scrolls_y` /
  `scroll_ranges` 登记 `overflow-y:auto|scroll` 且内容超出的容器（`ScrollRange`
  client 取 content-box 高）；② `apply_scroll` 布局后把偏移加到容器全部后代 rect；
  ③ `child_clip_rect` + clip-aware `hit_test(_deep)` 让滚出视口的后代不参与命中
  （裁剪上缘 = `rect.y + padding.top`）。事件侧 `nearest_scroll_container` 向上归属 +
  `wheel_scroll` 行高换算/钳位；chrome/overlay 两套偏移表，换层清零。设置弹窗实测
  `content 3939 > client 974`，滚到底 `off=max=2965`；`--shot-app-full` 新增第 29/30 帧
  `settings-open` / `settings-scrolled`（末组尾缘对齐视口底、首组滚出、footer 不动），
  帧总数 **32**、`fails=0`。**其它**：`set_corner_preference(CornerPreference::Round)`
  走 winit 封装交 DWM 圆角（零新依赖/feature）；`frame_rgb_state` 失焦时把描边向
  `--surface` 退 45%，渲染与像素闸共用同一函数；`svg.rs` 重写为「描边 + 奇偶扫描线
  填充」共享 flatten（颜色/继承/`fill=none` 入单测 +6）；`.preview-body blockquote`
  去左侧色条改填充引用卡，重编 `native-styles.tbl`（**707 条**，`include_str!` 随
  release 烘进 exe）。**基线**：
  **441 lib 单测 / 0 failed / 1 ignored**；收口对**最终 release 二进制**重跑
  `--shot-app-full` 32 帧 `fails=0`，打包产物内 `crabpad.exe` 与该二进制 `cmp`
  逐字节相同、屏幕探针改打打包 exe 复测（§21.6 记 MD5）。**血训**：① 断言取 padding
  必须读**解析后**的树（源码树未套 CSS/DPI，padding 恒 0，视口底少算 4 物理 px 会假报越界）；
  ② 大分组（1892 px）的「末组完整可见」不可能成立，正确口径 = 到达内容底 + 尾缘
  对齐 + 首组滚出；③ §11.6 最大化「界面在屏外」是**假阳性**——客户区 = 工作区，
  多出的是不可见缩放框（当前环境 7px/边），不要按工作区 SetWindowPos 特判；
  ④ §12.4 的 `draw_segment` 斜线（shader `shape.x=-2` 线段 SDF）与 select `▾`
  早已实现，勿重复修；`<img>` 纹理当时仍阻塞待解码 crate 裁决（第十一批已打通，见下条）；
  ⑤ 失焦变浅**写了却不生效**的根因不在配色函数：`WindowEvent::Focused` 原本只置
  `window_focused` + `sync_blink_gate()`，从不 `request_redraw()`——而失焦后光标停闪
  恰好把唯一的周期性帧源掐断，`frame_rgb_state` 的新色永远等不到下一次 compose。
  已改调 `request_redraw()`（内含 blink 闸）。**教训**：凡是「状态变了但只有事件驱动
  才重绘」的视觉项，要在那条事件分支里主动拍一拍，别指望顺带的闪烁帧。
- **原生保真热修第十一批（2026-10-22，设计规格 §22）**：`<img>` 纹理通道打通（§12.4/§21
  的最后一条挂账；用户放行「新增依赖可以添加，选最优的包」）。**依赖**：四个专用解码器
  `png 0.18.1` / `zune-jpeg 0.5.15` / `image-webp 0.2.4` / `gif 0.14.2`（**不引 `image`**：
  它连 tiff/avif/exr/dds 一起拖 40+ crate，而我们只要「魔数→四格式」；release 体积实测
  仅 **+734,720 B（15,512,576→16,247,296）**，传递依赖全部由这四个 crate 独占拉入，许可
  同族宽松 MIT/Apache-2.0/Zlib/0BSD）。**新模块 `src/render/image.rs`（1730 行）**：
  `resolve_src`（`data:` base64+百分号 / 绝对路径 / `file:///` / **宿主虚拟主机
  `https://app.local/…` 磁盘映射重建** / 相对裸路径；scheme **白名单**、`..` 拒绝、外网
  host 一律拒——本渲染器不联网，把 CDN 当本地文件读是错误行为）+ 七道闸
  （32MiB 读盘 / 4096 单边 / 1200 万像素 / 64MiB store / 1024 图集页 / 64MiB data URL /
  1MiB SVG）+ `sniff` **只信魔数不信 MIME** + `Asset::Raster|Svg` + `ImageStore`
  （Pending/Ready/**Failed 也占位**：否则坏 src 随每次重渲染无限重读盘重解码）+
  `ImageAtlas`（etagere 1024² Rgba8Unorm，第二张图集 + linear 采样器共用同一 BGL）。
  **线程契约（规则 10）三层分立**：登记只在**解析期** `tree.rs:565-579`（见到 `img[src]`
  即 `note_src` + 取内禀）——**paint 里登记 = 自锁死**（未解码 → 零盒 → paint 早退 →
  永不登记）；装载走后台 `ImageLoader`，回填后 `img_due` + `request_redraw` 下一帧补齐
  （缺席本帧不画黑块）；上屏 `Scene::set_images` **必须在 `set_lines` 之后**（后者整份
  重置 stats）。离屏 `--shot*` 三套 harness 按步出图、插不得异步帧 → `load_sync_all`
  同帧解完（docstring 禁用于活窗口 UI 线程）。**uv 稳定性判据两条**：`generation`
  （整页重置才 bump）**+** `retains(keys)`——LRU 回收**不** bump generation，单查一条
  会把「刚装箱又被回收、区域已转手」的实例送 GPU；`fits()` 预跳过装不进页的图，否则一张
  8192px 图让整层反复全页重铺。**内禀补全矩阵** `apply_img_intrinsic`：缺哪边补哪边
  （只写 width → height 按内禀比例），`Percent`/`auto` 不改写，未解码不动（塌 0，到货即修）；
  Taffy 在本引擎是 **border-box** → 绘制盒 = 内缩 padding+2×border 的**内容盒**；
  `split_raised` 里 `PaintOp::Image` 与 quads/texts 同批重映射。**验收**：单测
  **441→463 passed / 0 failed / 1 ignored**（+22，含 e2e `decoded_png_flows_from_data_url_
  to_gpu_pixels`：data URL→图集→`read_offscreen` 逐像素 8×8 全红零蓝底残留）；
  `--shot-vline` 用 1×1 真 PNG data URL + **只声明 `width:48px`** 的 DOM 元素，断言
  `img_box=(456,291,48,48) img_px=[255,0,0,255] PASS`（48×48 = 声明宽 × 内禀比例，一次覆盖
  七环；选 1×1 是因为 uv 内缩半纹素让它**恒等采样**，色值断言才确定）；**活窗口异步链路
  另案真机目检**（离屏档同帧解完、证明不了后台装载）：`--vline` 真实窗口 `PrintWindow`
  取像，`+1` 下方 48×48 红块在场 = 「解析期登记 → `ImageLoader` 解码 → `img_due` +
  `request_redraw` → 下一帧补齐」在真窗口成立；最终 release 二进制
  `--shot-app-full` **32 帧 fails=0** + `--shot-ui` `ALL PASS`；打包 `cmp` 逐字节相同
  （exe MD5 `69afa5990841512fca41a654891afb37`，见 §22.8 表）。**边界（勿当已完成）**：
  外部 SVG 经 `<img>` 只到解码 + 内禀尺寸、**不上屏**（`ImageAtlas::entry` 只接 Raster，
  无 markup→树 通道）；无 GIF/WebP 动画、无 EXIF 方向、`object-fit` 仅缺省 fill、无
  `@error`、图像 `border-radius` 未接；V 线 `PreviewPane` 仍 stub，故打包态目检走 `--vline` 档。
  **血训**：全局 image store 是**进程态**——新测试经 `resolve_native_styles` 会往同一队列
  `note_src`，踩坏别处 `assert_eq!(take_requests(), vec![key])` 与 `clear_store()`；按
  `BG_TEST_LOCK` 先例加 `IMG_GLOBAL_LOCK` 串行化所有断言/排空全局队列的测试。
- **桥命令面 75/75 = 100%**（A.24 落地最后一条 `meetingStorageMigrate`；实现见 `src/meeting.rs`
  的 `migrate_meeting_sources`/`migrate_one_source`/`summarize_migration`，桥臂见 `src/appshell.rs`）
- **A.25 自动迁移接线**：改会议存储根 ⇒ 宿主自动发起整根迁移（不再依赖用户点重试）。
  两个设置写入口（`settings_put` / `persist_meeting_settings`）用 `meeting_root_key()` 判定改根，
  命中 `queue_auto_migrate`，`pump_bridge` 在**回包投递完毕后** `flush_auto_migrate` 复用 A.24
  迁移面（后台线程 + `Deferred`）；进行中会议在 queue/flush 两处各拒一次。改这块务必保住
  「设置回包先于迁移回包」的顺序契约（锁 `bridge_meeting_settings_set_auto_migrates_default_root_into_new_path`）
  - `pump_bridge` 三条位置硬约束：① chrome 早退在派发前；② flush 在 `push_host(replies)` 之后；
    ③ `deliver_bg` 在 flush 之后。任一条移动都会让迁移结果抢在设置确认之前。
  - **并发门控** `MEETING_MIGRATE_BUSY` + `MigrateBusyGuard`（RAII 复位，panic 不卡死）：
    自动迁移不经前端，前端 `storageMigrationBusy` 挡不住并发；忙时回 `ok=false/retryable=true`。
  - **`apply_storage_migrate` 是并集语义**：只有「本次 `error` 为 null 且 `deleted=true`」的源才从
    `editor.meetingStorageHistory` 摘除；未出现在本次结果里的旧源必须保留——切勿改回整体覆盖
    （乱序回包会把失败源整片抹掉 ⇒ 迁移源静默丢失）。
  - 被活跃会议挡下的 pending **放回** `pending_auto_migrate`（等会议结束后下一次桥活动再发起），
    不静默丢弃。
  - **`meeting_storage_migrate` 返回 `(BridgeOutcome, bool)`**：第二项 = 是否真的发起。自动路径
    （`flush_auto_migrate`）被忙位拒绝时那条 `Reply` **无人投递**（`pump_bridge` 派发循环已跑完），
    必须据 `started` 把 target 放回 pending，否则「第二次改根时首次迁移还在跑」会静默丢掉这次
    自动迁移（复核第二轮 N1）。桥命令路径取 `.0` 照常投递拒绝包。
- 构建缓存注意：**2026-10-20 起 `target/` 已回到仓库内**（`.worktrees/gui-renderer/target`），
  默认直接 `cargo` 即可，无需设 `CARGO_TARGET_DIR`；原先仓库外的
  `D:\cache\code_agent\gui-build-cache\gui-target` 已整体搬入并删除该外部目录。
  `tools/*.ps1` 与 `package-app.ps1` 仍按 `$env:CARGO_TARGET_DIR` 优先解析产物路径
  （未设则回退仓库内 `target`），两套用法均可
- **本轮不做的三项（用户明示）**：宿主原生大文件窗口入口、两个桩（`EditorHost`/`PreviewPane`）、
  插件系统执行形态——均需用户决策或属组件面大工程

## 分期状态（旧 WebView2 宿主，已冻结 — 历史记录）


- **P0（已实施）**：宿主壳——WebHost COM 手写 FFI、资源内嵌、桥协议、窗口控制
- **P1（已实施，Task 1-7）**：Monaco 编辑器 + 标签 + 文件 IO + 设置持久化；build.rs 内嵌 dist（升序表+二分查找，缺 dist 回退 assets/ui），单文件 release 链路端到端打通（dist 曾入库，2026-08-30 起移出版本库）
- **P2（已实施）**：全 chrome HTML 化——菜单栏组件（后并入标题栏一行）+ 状态栏 + 设置面板（字体/字号/行间距三档/快捷键自定义，实时生效）、多条件查找面板（汉字规则组合）、自动保存与会话恢复、JSON/SQL/Markdown 格式化（经桥调 lang.rs，不在前端重复实现）、Inno Setup 安装包
- **P3（已实施）**：Markdown 预览（marked+DOMPurify，分屏/滚动同步/图片本地 base64+远程懒加载）、查找接管（查找历史/深浅主题/截图粘贴成文件）、定时备份与崩溃恢复、大文件模式（只读窗口/切片编辑/流式查找/滚动驱动自动换窗）、缓存位置与便携模式、`--shot` CapturePreview 截图回归基建
- **P3 后迭代**：SQL 格式化多字符运算符修正、Markdown 预览 UMD 被 Monaco AMD define 截胡修复、启动三段统一（壳先行原生启动画面消除白屏，前端 Splash 组件已移除）、修饰键+滚轮纵向列选择（键位表 `columnSelect`，默认 Alt+滚轮，EditorHost 捕获期接管）、Ctrl+Shift+Alt+左键拖拽列选择（EditorHost mousedown 捕获期接管 Monaco 原生拖选，逐行矩形多光标选区）、护眼主题 `green`（豆沙绿第三底座——theme 三值 `'light'|'dark'|'green'` 贯通前端 CSS 变量组/Monaco `crabpad-green`/宿主 ThemeKind 三值解析 + splash 配色 + 背景刷 + WebHost 底色 + 导航 URL `?theme=green` + index.html 首帧同步；入口 = 视图菜单「主题」子菜单 + 设置面板 pill 三选一；设计规格 `docs/superpowers/specs/2026-09-09-eye-care-green-theme-design.md`）
- **P4（已实施/迭代中）**：
  - 工作区：打开文件夹为工作区 + 侧栏目录树（懒加载展开）+ 最近的工作区子菜单（置顶去重截断 10、单条删除、重启自动恢复上次工作区）
  - 编辑增强（IDEA 键位）：行/块注释、大小写、行操作（排序/去重/删空行/转置/复制/删除/移动行）、列模式（columnSelection，默认 Alt+Shift+Insert）、自动换行、中文字体/界面字体
  - 统一格式化：编辑器右键菜单接管（JSON minify/escape/unescape + XML/SQL/Markdown 格式化，随界面语言），菜单栏格式化组移除
  - 同文件分屏对照（双视图）、跨文件查找/替换（工作区根目录 + 通配过滤 + 部分成功语义）、运行外部命令（RunDialog 宏替换）
  - SVG 预览（img + data URL，前端闭环零宿主改动）、文件类型图标（Lucide SVG 覆盖全扩展名）
  - JSONC 支持（复用 json 高亮 + 容错格式化）、文件关联图标补全、可选双层代码签名门控
  - 文件对比（Monaco DiffEditor：视图菜单「与其他文件比较…」→ diffPick 桥令 → 标签级
    diffTarget 状态，左目标只读/右当前可编辑、差异行级/字符级高亮、sash 原生可拖，
    限同类型文件——语言 id 不一致前端拒绝）；
    同文件分屏加 6px 拖柄（ui.splitRatio 0.2-0.8，会话内不持久化）；对比与分屏互斥；
    IDEA 式三栏合并（MergePane.vue：左当前/中结果可编辑/右目标，分隔带差异箭头双向带入，
    隐藏 DiffEditor 当 diff 引擎——getLineChanges/onDidUpdateDiff 驱动，应用回当前文件
    pushEditOperations 保 undo；model dispose 须晚于 DiffEditor 摘除——store 侧 nextTick
    延迟 dispose）
- **P5（已实施）**：插件体系——装插件即识别新文件类型（设计规格
  `docs/superpowers/specs/2026-09-04-crabpad-plugin-system-design.md`）：
  - P-A 骨架+语言包：`data_root\plugins\<id>\plugin.json` 清单（languages/fileIcons/
    commands/previewers/themes 静态贡献）+ 可选 main.js（UMD，`CrabPadPlugin.activate(ctx)`）；
    宿主 `src/plugins.rs` 扫描/校验/删除 + 桥三命令（pluginList/pluginSetEnabled/
    pluginUninstall，静态白名单镜像）+ `app.local/plugins/**` 磁盘资源映射（wrr_invoke
    内部分支，解码后二次路径校验拒 %2E%2E/反斜杠，零 COM 改动）；settings plugins 子树
    （启用缺省 true）+ 便携迁移；前端 `ui/src/plugins/`（registry 贡献注册表 + host.ts
    装载编排 + types 镜像）+ `stores/plugins.ts`；langIdFromPath 组合解析（内置优先）；
    FileIcon 插件层（file: 前缀自备 SVG 绝对化）；设置面板插件管理区（列表/贡献摘要/
    启用/禁用/卸载，重启生效）；App.vue ready 门控纳入插件装载（会话恢复/启动文件
    建模即命中插件语言）
  - P-B 命令消费：右键 context 命令组 + 菜单栏 edit/view 槽位注入（plugins ready
    响应式）+ 快捷键分发（commands[].key，内置键位优先冲突跳过）+ formatCommand →
    formatUnified → formatViaPlugin（选区感知写回保 undo/在途防重入/异常弹窗不崩溃）
  - P-C 预览/状态栏/主题：previewKind 增 plugin 种类（PreviewPane 插件渲染分支，
    v-html 单通道）；ctx.preview/ctx.ui 落地（StatusBar reactive 插件项）；主题贡献
    （pluginTheme 持久化 + View 菜单「插件主题」子菜单 + App.vue CSS 变量覆盖层 +
    ctx.theme.applyTokenColors defineTheme）
  - ctx 受控 API：`commands`（前缀校验 `插件id.`）/`documents`（active/getText/
    getSelection/replaceSelection/setText/openFile）/`languages`/`preview`/`ui`/
    `theme`/`host`（完全信任模型）/`log`；单插件失败隔离（静态贡献保留）；
    命令超时 5s 弹窗
  - **Monaco 语言注册关键教训**：内核 `entry.languages.registerLanguage` 只登记
    不消费 loader（vendored 裁剪；内置语言高亮实为 monaco.contribution.js 显式
    registerTokensProviderFactory 装配）——插件语言必须走同步注册工厂 + fetch 进
    create()（工厂须先于 model 创建注册，否则 Monaco 不回填已创建 model 的 tokenize）
  - 示例插件 `examples/plugins/crabpad-lang-toml/`（TOML 语言包：高亮/图标/格式化
    命令/键值表格预览/状态栏项）——拷入 `data_root\plugins\` 重启生效
- **P6（已实施）内置格式插件化（系统默认插件）**：本地默认格式支持全部改为 9 个系统
  默认插件（`crabpad-lang-{json,markdown,sql,xml,svg,web,code,config,shell}`，源码
  `ui/public/plugins/<id>/` 随 dist 内嵌 assets 表；可禁用不可卸载，宿主
  plugins.rs scan_system 枚举 + remove 拒绝）；基本盘 = plaintext + Monaco vendored
  内核（语言装配为能力库）+ PreviewPane 通用管线 + lang.rs 格式化器（经桥供插件调）。
  桥 formatText/formatted 改 formatTextReq/Resp（reqId 多路复用，ctx.host.format
  Promise 化）；前端 4 张硬编码表（BUILTIN_LANG_BY_EXT/FORMAT_NAME_BY_LANG/
  FileIcon BY_EXT/sniff.ts）删除，formatUnified 纯查表分发、previewKind 收敛
  'plugin' 单通道、嗅探规则进插件（ctx.languages.registerSniffer）、JSON 三件套
  context 命令带 lang 过滤/titleKey。清单新字段 formatMonaco/lang/titleKey/entry:null。
  **关键教训**：injectUmdScript 摘 window.define 的窗口与 loadMonaco 的 AMD 模块链
  加载并行竞争（系统插件将 main.js 注入增至 6 次后必现 editor.main 永久 loading）——
  App.vue 已改串行化（monaco 先、插件后），插件装载语义（先于 ready）不变；
  markdown 插件 vendored marked/DOMPurify 自包含于插件 vendor/ 目录。
- **P7-M1（已实施）会议纪要宿主管线骨架 + 会议模式工作台**（设计规格
  `docs/superpowers/specs/2026-09-09-meeting-minutes-design.md` v1.2）：
  - 宿主 `src/meeting.rs`：状态机（idle→recording⇄paused→stopping→done/cancelled，
    M1 无转写收尾故 Stop 后立即 Finish）+ 存储树
    `<存储根>\<项目|"默认会议">\<yyyymmdd>\<yyyymmdd-HHMMSS>\`（目录名消毒纯函数）
    + meeting.json/notes.md 原子写（tmp+rename）；meetingStorageDir 走 editor 自由
    子树（设置→存储，每次建会读取即生效，零 settings 结构改动）
  - 桥协议最终形态（M1 = 9 入站 + 4 出站，bridge.rs ↔ protocol.ts 严格镜像）：
    入站 meetingStart{title,participants,project}/Pause/Resume/Stop/Cancel/Status/
    meetingNotes{text}/meetingRecordOn/Off（M1 预留，M2 接 WASAPI 采集线程）；
    出站 meetingStartResult/meetingActionResult（action+state+seconds 对账）/
    meetingStatusResult/meetingEvent{seq,kind,payload}（seq 单调递增防乱序，
    post_to_ui/WM_APP 通道与 M2 后台转写线程同源）；meetingSummarize/ExportDocx
    留 M3/M4（白名单外，前端不发送）
  - 前端 `ui/src/meeting/`（store：宿主权威计时+本地秒针平滑+5s 状态兜底轮询+
    seq 去重+notes 2s 节流+insertRequest 跨组件插入桥）+ MeetingMode.vue 三段
    全屏工作台（工具菜单入口，覆盖编辑区；控制条=主题/项目/参会人折叠+状态灯+
    计时+录音/暂停/继续/结束/生成纪要(M3 置灰)/取消/退出）+ NotesPane.vue
    （Monaco 第二实例，标记要点 [MM:SS] ● /引用到笔记 > [MM:SS] 说话人: 内容）+
    TranscriptStream.vue（M1 占位，渲染逻辑就绪候 transcript 事件）；
    结束会议 ≠ 退出模式；进行中退出=确认后最小化到状态栏内置项（计时秒针与
    轮询常驻 App.vue，最小化期间照常运转）
  - 冒烟实证：进入即建会（默认会议\日期\时刻 三级树）→ 计时走秒 → 暂停落盘
    phase=paused → 结束 phase=done（暂停段计入 pausedTotalSecs）→ 退出回原标签
- **P7-M2（已实施）ASR 接入——录音采集 + 切片 + 转写管线**（设计规格 §3.1/§9 M2）：
  - 新 crate `ureq 2.x`（rustls，设计文档已确认；`.cargo/config.toml` 曾为绕沙箱 schannel
    走本地代理 127.0.0.1:8787，已切回 rsproxy 直连，备份 config.toml.bak）
  - `src/http.rs`：post_json（M3 LLM 预留）/post_multipart + build_multipart 纯函数 +
    asr_transcribe 适配层（asrFormat 分派，openai-audio 首期：/audio/transcriptions
    multipart，model 缺省 whisper-1，未配置直接拒绝不发请求）；密钥仅进请求头不进日志
  - `src/meeting_audio.rs`：WASAPI 手写 COM FFI（windows-sys 0.60 不含 WASAPI 接口，
    IID/CLSID/槽位=Windows ABI 常量，权威 mmdeviceapi.h/audioclient.h——与 HostApi.h
    无关）；共享模式 + AUTOCONVERTPCM 直出 16k/16bit/mono；采集线程独立 COM 初始化，
    Pause/Resume/Stop 命令通道，设备丢失/初始化失败走 DeviceLost 事件不 panic
  - `src/meeting.rs` 扩展：TranscriptPara 段落数组（meeting.json transcripts 往返）+
    PcmChunker 静音对齐切片器（64ms 窗 RMS，满 30s 遇静音窗切/满 60s 强切/纯静音
    缓冲满 30s 静默排空不成片）+ build_wav（44 字节头）——单测 30+（累计 183 全绿）
  - main.rs 管线（线程三件套）：采集线程（WASAPI）→ 管线线程（PCM→切片→落盘
    chunk-NNN.wav→chunkDone 事件→入队）→ ASR worker（3 次尝试重试→失败段落 ok=false
    +transcript 事件→队列排空且 stopping→Finish=done）；AsrJob 载荷带精确 t0/t1；
    设备丢失→状态机转 paused+error 事件（设计 §7）；meetingRecordOn/Off 接采集线程
    （幂等），Pause/Resume 同步转发采集
  - 真机冒烟实证：开始录音→chunk-001.wav 精确 30s（958KB≈30s×32KB/s）→ 停止录音
    收尾短切片 → ASR 未配置→5 段失败占位（转写流实时渲染时间戳/失败徽标/说话人?）
    → 结束会议 phase=done（chunks 5/5）→ 退出模式。ASR 配置入口：settings.json
    editor.meeting 子树（asrUrl/asrKey/asrFormat/asrModel），设置面板分组留 M3
- **P7-M3（已实施）LLM 双源总结 + 确认整理 + 设置分组**（设计规格 §1/§5/§6）：
  - 宿主：`meetingSummarize{text,title?,participants?}`（后台线程 240s 超时 LLM→
    `meeting::complete_minutes` 结构规范化——头元信息按会话权威重建/摘除 LLM 的 H1
    与附录重建保原文真/缺段补占位→minutes.md 原子落盘→`meetingSummaryResult`
    {meetingId,ok,markdown?,path?,error?}）；`meeting_llm_cfg`（llmUrl/llmKey/llmModel）；
    busy 门控（AtomicBool 防并发总结，受理≠完成）；空 LLM 响应拒绝（Err 不落盘）；
    `meetingUpdateTranscript{seq,speaker,text}` 按段修正+ok 置 true（失败占位转正）+
    transcript 事件确认收口（前端草稿以事件为准不乐观改）
  - 前端：store `summarize()`（hasPendingEdits/meetingId/summaryBusy 三重门）+
    `handleSummaryResult`（meetingId 防旧包串扰；失败保旧结果可重试）+ transcript
    按 seq upsert + `transcriptEdits` 草稿（pending 锁定、FIFO 回包对账、确认事件
    清草稿）+ 生成中锁破坏性命令/退出降级最小化；TranscriptStream 段内联编辑
    （说话人+文本双输入）；MeetingMode 笔记/纪要双页签（结果纯文本渲染防注入 +
    路径 + 打开文件夹 + 重新生成）；设置面板「会议纪要」分组（asr*/llm* 全字段 +
    speaker 开关保留但 hint 如实标注 openai-audio 不支持分离）；EditorSettings.meeting
    子树（asrModel 缺省 whisper-1）经 settingsPut 全量透传
  - 冒烟实证（隔离便携目录 + 本地回环 mock ASR/LLM）：录音收尾切片→mock 转写落
    meeting.json→段编辑（说话人改名+纠错）→确认事件收口→生成纪要（mock LLM 双源
    结构+头元信息重建）→minutes.md 落盘→UI 纪要页签渲染
- **P7-M4（已实施，除 docx 导出外）崩溃恢复 + revealPath**（设计规格 §7/§9 M4）：
  - 宿主：`meeting::find_recoverable`（存储根三层有界扫描，拒 symlink/reparse，
    phase ∈ recording/paused/stopping，最新优先）+ `wav_duration_ms`（规范 44 字节头）
    + `parse_chunk_seq`；`meetingRecoveryStatus/Recover/Archive/Reveal{name}` 四命令；
    Recover=载入会话（phase 保持落盘值**不自动开麦**）+未完成切片（transcripts 缺 seq）
    重转入队（时间窗=按序 WAV 时长累计，**秒**——曾因 ms/s 单位错显示 16:40）+
    chunk_seq 续号；Archive=直接落 cancelled；Reveal=纯文件名+canonicalize 双校验
    限会话目录内+explorer /select
  - 前端：statusResult 增 `transcripts` 全量对账（恢复/重连权威同步）；进入工作台
    先查恢复候选——**有候选不自动建会**（先横幅等用户决定，无候选才「进入即建会」，
    原实现自动建会致横幅永远不出的缺陷已修）；恢复回包回填 meetingId/dir（否则
    生成纪要等 meetingId 门禁全禁用）；归档确认弹窗+回包移除候选
  - 冒烟实证：杀进程遗留 recording 会话→重启动横幅（含待重转切片数）→归档空会话
    →横幅自动切下一候选→恢复（paused 不开麦、chunk-002 重转 [00:01] 时间正确、
    原段落不重转）→生成纪要→打开文件夹 explorer 精确定位 minutes.md
  - **docx 导出未实施**：设计指定 docx-rs 为新 crate，按「新增依赖先确认」约定
    留用户确认后实施（meetingSummarize 白名单外 meetingExportDocx 同样留位）
- **P7-M5（已实施）本地语音识别随包分发 + 宿主托管 + 会话/切片两处主干 P0 回归修复**：
  - **许可核验**：whisper.cpp 引擎 MIT（ggml authors，b5130 构建已核 LICENSE 原文）+
    Whisper 模型权重 MIT（OpenAI 官方 README 明示 weights 亦 MIT）——允许随安装包
    捆绑分发（保留版权声明，两份 LICENSE 文本随捆绑目录落盘）
  - **随包分发**：`tools/prepare-asr.ps1` 下载引擎子集（whisper-server/cli+whisper.dll+
    ggml 全家桶，官方 CI zip sha256 校验）与 `ggml-base-q5_1.bin`（59.7MB，HF LFS OID
    校验；换档改脚本常量即可，如 small-q5_1 190MB），GitHub/HF 直连失败自动切镜像
    （CRABPAD_ASR_MIRROR 可指定），幂等已存在即跳过；build-installer.ps1 打包前自动
    调用（失败即中止），crabpad.iss `[Files]` 装进 `{app}\asr\whisper\`；assets\asr\
    为下载缓存不入库（.gitignore）
  - **宿主托管**：`resolve_local_asr`（纯函数+单测 7）解析顺序 = settings 手填路径
    （失效自动降级）> 内置 exe 同目录 asr\whisper（缺省模型 ggml-base-q5_1.bin，
    缺失回退目录内首个 ggml-*.bin）> 无则云端回退不报错；`local.enabled` 缺省改
    true 开箱即用；spawn 后 TCP 就绪探测线程（≤20s，仅 diag 不阻塞）；bridge 协议
    `meetingStatusResult.localEngine{bundled,running}` 镜像（protocol.ts 校验缺省
    容忍旧宿主），设置面板「引擎状态」行（运行中/已就绪/未找到三态，中英 i18n）
  - **P0 回归一（三级树被吞）**：`session_dir(.., "")` 空场次用 `join("")` 产生尾随
    分隔符，`parent()` 把日期层当文件名剥掉——会话目录落成两级，列表/崩溃恢复扫描
    （均按 项目\日期\场次 三级）永远扫空；修复为显式空 id 分支 + 回归单测
  - **P0 回归二（切片器碎渣）**：`PcmChunker::scan` 用全局 consumed 判 MIN/MAX，
    静音排空只前移窗口致全局秒数早已满 MIN——环境噪声在阈值抖动时把 64ms 残尾
    切成 0.1s 碎片（3 分钟会议 772 片，事件洪泛挂起 UI）；改为按本片 buf 内积累量
    计 + flush 仅产出含语音的收尾段（纯静音尾静默丢弃）；回归单测 3 个
  - **AppHang 修复（UI 线程只渲染约定）**：meetingList（多根扫描+SQLite FTS 全量
    重建）/meetingStatus（recordings 枚举+文件探测）/meetingOpen/Archive/Search/
    StorageMigrate 六命令全部后台线程执行、回包经 post_to_ui 队列回 UI 线程投递
    （与 summarize 同模式）；冒烟实证返回列表/刷新即时响应不再挂起
  - 冒烟实证（四轮便携沙箱）：内置引擎自动定位拉起（diag: spawned+ready）→ 真实
    环境音转写 420 字按 30s 节律 8~11 片 → 结束会议 8s 内 done → 返回列表秒开 →
    退出模式引擎子进程消亡 → 杀进程遗留会话重启恢复转写正确
- **P7-M5 后迭代（会议历史打开打不开的两处 P0 修复）**：
  - **P0 回归一（MEETING 自锁死）**：`flow_meeting_open` 成功路径在同一实参列表里
    三次调 `MEETING.lock()`；std Mutex 不可重入且实参守卫存活到整条语句结束——
    第二次 lock 永久自锁死。meetingOpen 后台化后不挂 UI 线程，但 `meeting-open`
    线程永挂且**长期占用 MEETING**，后续 pause/stop/cancel 全部阻塞（用户观感：
    打开历史会话永远进不去工作台）。修复为单次取锁快照再序列化；新增回归单测
    `meeting_open_replies_without_self_deadlock`（独立线程限时收包，重复取锁即
    10s 超时失败而非静默挂起——验证时用临时还原法确认可捕获）
  - **P0 回归二（`minutes:null` 整包被弃）**：宿主无 `minutes.md` 时序列化
    `"minutes": null`（非省略键），前端 `protocol.ts` 校验 `(o.minutes !== undefined
    && typeof o.minutes !== 'string')` 把 null 判非法 → 整条 `meetingOpenResult` 被
    丢弃 → 无纪要会话打不开。按既有约定（`lastTranscript`/`t0`/`t1`/`endedUnix` 均
    容 null）放宽为 null 合法并归一为缺省键；补前端断言覆盖宿主真实线形
  - 冒烟实证（CDP 多尺寸矩阵，Node 22 全局 WebSocket 直连 WebView2 调试端口）：
    进入会议模式 → 新建弹窗顶部锚定（top=145 ≤ vh/3）→ 列表刷新帧时延 0ms →
    打开会话进工作台（转写 3 段/计时/笔记就绪）→ 工作台 5 档尺寸 22 项几何断言
    （无横滚/窄窗堆叠/相位胶囊）全绿；15 次连点刷新帧时延恒 0ms（AppHang 无复现）
- **P7-M5 后迭代二（零配置本地转写——开发构建「ASR 未配置」根因）**：
  - **根因**：开发构建 exe 在 `target\release`，`resolve_local_asr` 只查 exe 同目录
    `asr\whisper` → 引擎解析失败不拉起本地；云端 asrUrl 又为空 → 报「ASR 未配置」
    （diag: no usable engine, cloud not configured）。引擎实际在仓库
    `assets\asr\whisper\`（prepare-asr 下载缓存），开发构建从不查那里
  - **修复**：`local_asr_base_dirs` 候选基目录 = exe 同目录 > `CARGO_MANIFEST_DIR\assets`
    （安装包布局命中首候选不受影响）；`resolve_local_asr` 改按候选列表逐个查；
    `bundled_asr_present`（设置面板引擎状态行）同步走同一候选。**教训**：helper 与
    resolve 的目录语义曾错位（一边给完整 whisper 目录一边再拼 asr\whisper → 双重
    拼接查空），单测全绿因为两侧一致——跨函数路径语义要在单测里用真实拼装断言
  - **前端两处配套**：状态轮询条件 `isActive` → `isActive || meetingModeVisible`
    （否则未开会时 meetingStatus 从不发送，引擎状态行永远「未检测到」）；openMode
    立即发一次 meetingStatus（即时点亮不等 5s 轮询）
  - 冒烟实证（零配置便携沙箱，exe 旁无 asr 目录）：进会议模式 diag 即
    `local ASR spawned port=18930 model=ggml-base-q5_1.bin lang=auto` + ready，
    whisper-server 进程在跑；设置面板引擎状态行绿色「本地引擎运行中（会议模式）」；
    回归单测 +2（候选回退/排序去重），前端 +1（openMode 立即对账）
- **P7-M5 后迭代三（恢复续录切片时间轴锚定）**：恢复会话续录时新切片 t0 从 0 重计，
  与崩溃前段落区间重叠（真机复现：seg t0=30 与历史段 dupe）。修复：PcmChunker 增
  `anchor` 字段（`with_start_secs`，recordOn 开麦时取会议 elapsed 作锚），t0/t1 =
  anchor + 流内相对秒；M5 碎片回归依赖的「本片 buf 积累量」MIN/MAX 判定语义不动；
  `new()` 收敛为 `with_start_secs(0)`。真机实证：崩溃前 t0=0 → 恢复续录新片
  t0=70/99 无缝接续，实时转写全程 ok。**排查旁证：实时转写主链路（新建/恢复续录/
  断点重转→本地引擎→事件→UI）在真机沙箱全程正常，用户所见「无转写」系实例更替
  窗口期的旧构建状态（ASR 未配置失败段+引擎未起），非代码回归**
- **P7-M5 后迭代四（转写段说话人编辑重设计——布局 bug 修复 + 选人候选下拉）**：
  - **P1 布局 bug**：`.ts-edit-speaker` 在 `flex-direction: column` 容器里写
    `flex: 0 1 180px`——flex-basis 在纵向 flex 作用的是**高度**，说话人输入框被
    撑成 180px 高的大方块（用户截图实证）。编辑区重排为：说话人组合框 + 保存/取消
    同行、textarea 独行
  - **选人**：说话人输入改组合框（输入框 + ▾），候选 = 参会人优先（副行
    单位 · 职务）+ 转写中已出现说话人（副行「转写中出现」，与参会人按名去重）；
    聚焦/点击即展开、输入即过滤（大小写不敏感）、点选回填、Enter 取首候选、
    Escape 收起、点外部收起（document capture pointerdown）；自由输入仍允许。
    候选构建/过滤提炼为 store 纯函数 `buildSpeakerCandidates`/
    `filterSpeakerCandidates`（单测 3，经 meetingOpenResult 协议线形注入参会人
    防形状漂移）；只读态说话人色签可点击直达编辑
  - i18n 新键 speakerPick/speakerNoMatch/speakerFromTranscript（中英）
  - 冒烟实证（CDP 真实输入事件驱动——编辑按钮 hover 才显示，Runtime.evaluate
    合成事件不触发 CSS :hover，必须 Input.dispatchMouseEvent；便携沙箱 +
    伪造 done 会议，脚本 `ui/smoke-speaker.mjs <wsUrl> [shotPath]`）：
    15/15 断言全绿（输入框高度 22.5px/自动聚焦/候选三项/点选回填/过滤/Escape/
    取消不留草稿不落盘）+ 前端单测 30/30
  - **冒烟手法教训**：① 便携模式权威 = `Data\portable.marker` 文件（只建 Data
    目录不够，会落到用户真实 %APPDATA%\CrabPad——本次先例已核实只读未污染，
    事后 taskkill + 核对 mtime）；② 候选菜单项按整块 textContent 匹配会带上
    副行文字，须按内层 name span 匹配；③ 管道接 iconv 时 node stdout EPIPE
    会把脚本半途截杀且输出不可见，冒烟输出重定向文件后按 UTF-8 读
- **P7-M6（已实施）会议系统全面体检整改**（用户五点需求，设计规格
  `docs/superpowers/specs/2026-09-13-meeting-system-overhaul-design.md`，docs 需 add -f）：
  - **P5 设置/档案入 SQLite**：新库 `<数据根>\meeting.sqlite3`（MEETING_CONFIG_DB，
    与可重建的 history.sqlite3 索引分库——索引损坏重建/存储迁移不波及配置）；
    表 `meeting_settings`（key/value JSON）+ `participant_profiles`（schema v5）；
    首次打开自 settings.json editor.meeting+meetingStorageDir 一次性播种（幂等，
    此后 DB 权威、settings.json 不再读）；宿主 MEETING_SETTINGS 内存缓存直改，
    meeting_asr_cfg/llm/local/online/存储根全部改道（DB 不可用降级旧路径）；
    桥五命令 meetingSettingsGet/Set（白名单清洗：长度上限/asrFormat 白名单/
    端口范围）+ meetingProfilesGet/ProfileSave/ProfileDelete，全部后台线程 +
    post_to_ui（UI 线程只渲染约定）；出站 meetingSettingsResult/meetingProfilesResult
    （Get 回包与变更全量广播同形状）。**测试隔离教训**：配置库根测试态走
    MEETING_CONFIG_ROOT_OVERRIDE/进程临时目录——否则单测读真实 %APPDATA% 且
    会向用户数据根播种文件（回归：meeting_open 自锁死测试因此假失败）；并行
    测试经 MEETING_CONFIG_TEST_LOCK 串行化
  - **P3 设置独立**：新 MeetingSettingsDialog（左导航 语音识别/纪要生成/会议存储，
    入口 = MeetingHome 齿轮 + 工作台状态栏 ⚙ 会议设置）；保存即生效（宿主缓存
    直改+广播对账）；存储目录变更同时镜像 settingsPut（沿用宿主迁移/历史机制，
    迁移回包后自动关闭）；参会人档案管理（列表/编辑/删除/新增）随页签；
    SettingsDialog 会议分组+存储迁移块整体摘除（编辑器设置回归纯粹）；
    弹窗 flex 容器限高须 `.ms-panel>*{flex-shrink:0}`（否则行压缩视觉重叠，
    截图实证后修复）
  - **P4 术语**：「转写服务」等全面改「语音识别（ASR）」；st.asrUrlHint 写明
    「留空 = 自动使用本地引擎，零配置可用」；设置里 paraformer/volc 假选项删除
    （宿主 asrFormat 分派本就只支持 openai-audio/whisper-cpp）
  - **P2 准流式**：切片节奏 30~60s → 15~30s（CHUNK_MIN/MAX，首字延迟 ~35-70s →
    ~20-35s）；chunkDone 事件 → 前端 pending 占位卡（shimmer「语音识别中…」，
    transcript 事件按 seq upsert 替换）；audioLevel 事件（管线线程 250ms RMS
    聚合，静音不重发）→ 相位胶囊内麦克风音量柱；引擎状态胶囊直达工作台状态栏
  - **P1 UI**：纪要页签 `<pre>` → 安全 Markdown 渲染器 ui/src/meeting/markdown.ts
    （先全文转义再转换：标题/列表/表格/引用/hr/行内码，纯函数单测 5 含注入
    用例）；转写段说话人头像圆片（首字+哈希色）；会议设置弹窗 + 首页齿轮入口
  - 冒烟实证（便携沙箱 + 真实麦克风，ui/smoke-p7m6.mjs 18 断言全绿）：设置/档案
    随 openMode 自动对账（meeting.sqlite3 播种）→ 弹窗三导航/引擎状态行 →
    保存即生效（广播对账+自动关闭，llmModel 唯一值落库复核）→ 档案 upsert
    广播（王建国/XX局/局长入库复核）→ 新建即录 → 本地引擎拉起 → audioLevel
    流动 → chunkDone 占位段 → 首段 ok=true（15~30s 节奏）→ done → 退出。
    **真 bug 收缴**：ensure_meeting_config_db 曾漏登记 MEETING_CONFIG_DB 句柄
    （cache 有值、落库必败「设置已生效但落库失败」——单测两侧一致仍全绿的
    又一实例，冒烟才能暴露）
- **P7-M6 后迭代一（会议首页项目分组「新建会议」按钮）**：组头直入新建弹窗并
  预填项目名锁定只读（`openCreateDialog(project?)` + `projectLocked`；默认分组
  项目留空落「默认会议」）；分组头 button→div（HTML 禁按钮嵌套，Enter/Space 键盘
  折叠保留）。**注意英文界面 `meeting.defaultProject` 是展示文案不能当项目名预填**
- **P7-M6 后迭代二（参会人组件重设计 + 独立管理界面）**：
  - 独立 `ParticipantManagerDialog`（首页「参会人管理」入口）：档案库按单位分组
    （`meetingConfig.groupProfilesByOrg` 纯函数——query 过滤姓名/单位/职务/联系方式
    大小写不敏感、组按 zh 序、空单位「未填写单位」排最后）+ 组头「添加」预填单位 +
    行内编辑/删除；设置弹窗的档案管理块整体迁出（会议存储页签回归纯存储）
  - 新建会议「添加」弹窗化：`ParticipantAddDialog`（档案分单位点选、已选置灰标
    「已添加」、新建表单一步完成入库+入会、Escape 只关子弹窗）；常驻内联输入行与
    历史搜索块删除，参会人区 = chips + 添加按钮
  - **真 bug 收缴（状态轮询清空草稿参会人）**：`handleStatusResult` 无条件用宿主
    participants 覆盖本地——新建弹窗开着时 5s 状态轮询把用户刚选的参会人清空（宿主
    此刻无权威副本）；修复为 `createDialogOpen || createBusy` 时跳过参会人对账，
    单测 + 冒烟「停留 6.5s chips 不丢」双覆盖（冒烟脚本断言跑得快不暴露、需停留
    超轮询周期，又一实例）
  - 冒烟实证（CDP 便携沙箱，ui/smoke-participants.mjs 20 断言全绿）：分单位分组/
    搜索（姓名+联系方式）/组头预填/新增落组/行内编辑/删除广播对账 → 新建弹窗
    点选回填 chips/置灰/新建一步入库+入会/Escape 层级 → 轮询回归
- **P7-M6 后迭代三（会议详情「总录音回放」）**：工作台转写栏头新增「完整录音回放」
  按钮（有切片且非进行中可见）——宿主 `meetingAudioMerge` 后台线程把当前会话全部
  `chunk-NNN.wav` 按序拼接为 `recording-full.wav`（meeting.rs `merge_full_recording`
  纯函数：44 字节规范头逐片校验 + tmp+rename 原子落盘 + 按载荷总量缓存复用/续录
  补片自动重建 + 256MB 超限拒绝；busy 门控防并发合并），回包
  `meetingAudioMergeResult{meetingId,ok,error?}`；前端经既有
  `app.local/meeting-audio/` 回放通道出文件（meeting_audio_asset 放行合并产物名，
  上限放宽 512MB），原生 `<audio controls>` 可拖进度，与分段回放互斥；合并产物
  非 `chunk-NNN` 命名故不污染 recordings 枚举/切片账目，切片集合变化（chunkDone/
  状态轮询对账/换会话）即失效重建。冒烟实证（CDP 便携沙箱 + 伪造 done 会议，
  ui/smoke-playback.mjs 10 断言全绿）：按钮出现 → 点击合并 → 控件出现且时长
  恰为切片拼接 2s → 落盘 64044B → 切片账目仍 2 段 → 停止控件消失 → 缓存复用秒开
- **P7-M7（已实施 M-A）本地 ASR 双引擎——sherpa-onnx 接入**（设计规格
  `docs/superpowers/specs/2026-09-13-local-asr-sherpa-onnx-engine-design.md`，
  动机 = whisper base 中文输出繁体 + 用户诉求 质量方言/说话人识别/可自训练/降噪，
  体积放开）：
  - **事实核查**：sherpa-onnx 无 C++ HTTP server（网络资料有误；WebSocket server
    依赖 boost 不在 Windows 发行包）→ 接入形态 = whisper.cpp 常驻 HTTP server +
    sherpa-onnx **按切片 spawn CLI**（`sherpa-onnx-offline.exe`，stdout 每行一个
    JSON 结果含 text/lang，stderr 配置 dump；代价每片模型加载 1~2s，零新增
    Rust crate、零 C++ 构建）。SenseVoice int8 直接输出简体（繁体问题根治）、
    CPU RTF≈0.1；Windows 发行包 `shared-MT-Release` 24.8MB（MT 免 VC redist）。
  - 宿主：`LocalAsrKind{Whisper,Sherpa}`（`local.engine` 缺省 whisper 兼容旧配置，
    白名单清洗非法保持现值）+ `meeting_local_asr_cfg` 结构体化 + `AsrRoute` 枚举
    （Cloud/LocalWhisper/LocalSherpa）替换 `meeting_asr_cfg`（每切片重读；本地
    激活位 `MEETING_LOCAL_ASR_KIND`——whisper=spawn 成功置位，sherpa=解析成功即
    置位无常驻进程）+ `meeting_asr_local.rs` 纯函数（sherpa_args/parse_sherpa_stdout
    取末条含 text 的 JSON 行，单测 4）+ `resolve_local_asr` 引擎感知（sherpa 查
    `asr\sherpa\{sherpa-onnx-offline.exe, model.int8.onnx, tokens.txt}` 扁平布局，
    容忍一层子目录解压布局，词表跟模型同目录；tokens 缺失查下一候选）+ CLI 调用
    120s 超时守卫（卡死杀进程走重试链）+ 在线失败回退按 kind 分派 + 状态回包
    `localEngine.kind` 新键（bundled 按 kind 探测，sherpa 的 running 恒 false）
  - 资产：`tools/prepare-asr.ps1` 增 sherpa 段（引擎 tar 体积下限+实测 sha 回填、
    模型/tokens HF resolve sha256 固化、Apache-2.0 许可文本落盘）；crabpad.iss
    增 `asr\sherpa\*` 打包
  - 前端：`LocalAsrEngineStatus.kind`/`local.engine`（旧宿主缺省容错归一 whisper，
    单测 ui/tests/meeting-asr-engine.test.mjs）+ 会议设置弹窗引擎下拉（whisper
    经典/sherpa 中文推荐，端口行仅 whisper 显示，状态行 sherpa 按 bundled 判可用）
  - M-B（说话人分离+参会人声纹注册，sherpa-onnx-offline-speaker-diarization +
    CAM++）与 M-C（DeepFilterNet/GTCRN 降噪进采集线程）留后续
  - **真 bug 收缴（冒烟实证捕获）**：
    1. sherpa-onnx ParseOptions 旗标必须 `--x=y` 连写单 argv，「旗标+值」两个
       argv 被拒（Invalid option，CLI 退 -1）；ITN 旗标实名 `--sense-voice-use-itn`
       （非 --use-itn）。
    2. **CLI 按 UTF-8 解释 argv 路径**，CRT 给的是 ANSI（GBK）字节——中文会话
       目录（默认会议\…）下 WAV 报 "does not exist"。修复 = WAV 非 ASCII 时复制
       到 ASCII 暂存目录（TEMP\crabpad-sherpa > 引擎同目录 > ProgramData 逐候选）
       + 模型/词表非 ASCII 时取 8.3 短路径（GetShortPathNameW，恒 ASCII；需
       windows-sys 新 feature Win32_Storage_FileSystem）；另 stdout/stderr 读线程
       必须 read_to_end + lossy（stderr 回显 GBK 路径，read_to_string 会静默失败
       丢光诊断）。
  - **M-A+ 精度档位（用户反馈「精度不够」）**：`local.modelType` 三档分派——
    sense-voice（缺省轻量 RTF≈0.2）/ fire-red-ctc（`asr\sherpa\fire-red\`，
    776MB CTC，无标点）/ qwen3-asr（`asr\sherpa\qwen3-asr\`，983MB，
    SOTA 级 + 22 方言 + `local.hotwords` 热词，CPU RTF≈0.9 慢但精度最高）；
    resolve/旗标/状态回包（localEngine.modelType）/设置白名单全链路分派；
    三模型同语音横评（TTS 标准答案）：内容层面 SenseVoice 与 Qwen3 全对、
    FireRed 漏字且无标点——精度优先推荐 Qwen3-ASR + 热词，缺省保 SenseVoice。
    prepare-asr.ps1 增两档模型下载（sha 实测固化）
  - 冒烟实证（CDP 便携沙箱，ui/smoke-sherpa-engine.mjs）：设置广播切引擎 →
    localEngine kind/bundled 对账 → modeOn 无常驻进程（diag 留痕）→ 麦克风电平
    前置检查（静音环境明确 SKIP 不假通过，M5 纯静音不成片语义）→ 拾音后切片
    CLI 转写 ok=true → done → 切回 whisper 对账恢复。本次会话麦克风静音止步于
    电平前置，**宿主转写链路经同构 spawn 复刻实证**（中文路径 → 暂存复制 → CLI
    exit 0 → 简体中文转写正确）；开麦后重跑脚本补全拾音段断言即可
- **前后端职责边界体检（2026-09-15）**：目标「前端只负责 UI 展示，业务逻辑全部在
  宿主执行」**总体达成**——桥白名单是唯一命令/文件接口（60+ 入站命令镜像
  protocol/ 域文件），文件 IO/编码检测/格式化/备份/会话/工作区扫描/跨文件查找替换/
  插件扫描校验/会议全管线（状态机/存储/录音切片/ASR/LLM/SQLite）均在宿主；
  前端格式化 = formatUnified 纯查表分发 → formatTextReq RPC；设置宿主权威。
  **按设计保留的前端例外**（不算偏离，勿上收）：Monaco 编辑内核交互（行操作/
  列选择/键位分发）；插件 ctx 在 WebView 内执行 JS（P5 完全信任模型）；大文件
  窗口调度（前端驱动 500 行窗换窗，宿主只做 readLines/writeSlice 原子读写）；
  会议 store 计时平滑/seq 去重/notes 节流/transcript 草稿对账（宿主权威，前端
  仅呈现层对账）；未保存标签内容嗅探（P6 起走插件 registerSniffer 注册表）。
  **已知偏离（后续整改候选）**：
  ① 查找条件模型双实现——`ui/src/find/engine.ts`（普通文件在 Monaco model 内
  匹配）与 `src/find.rs`（大文件 searchFile 流式）同一语义两端各一份，改动任
  一端必须同步另一端并跑双端单测对账；
  ② Markdown 三处实现——`meeting/markdown.ts` 安全渲染器（M6 有意为之：先全文
  转义+AMD 竞争教训）、markdown 插件 vendored marked（预览）、`lang.rs` 格式化，
  职责不同但语法覆盖面各自演进；
  ③ ~~编辑器域命令仍同步跑在 UI 消息循环线程~~（2026-09-15 已整改，见下方
  「编辑器域命令后台化」条目）；
  ④ 查找历史/运行命令历史/diag 开关走 localStorage 不经桥（轻量 UI 偏好，容忍）。
- **编辑器域命令后台化（2026-09-15，体检偏离③整改）**：13 个同步命令全部移出
  UI 消息循环线程——`fileOpen`/`fileSave`/`fileSaveAs`/`diffPick`/`formatTextReq`/
  `readImage`/`readLines`/`writeSlice`/`pluginList`/`workspaceList`/`searchInFiles`/
  `replaceInFiles`/`cacheInfo`（dir_size_capped 遍历缓存目录上限 5 万文件 metadata，
  慢盘秒级）统一经 `spawn_bg(name, work)`（main.rs 单点：线程命名 spawn +
  post_to_ui 回包）后台执行。有意保留同步：`sessionSave`（退出路径
  「先落盘后关窗」依赖 postMessage 有序性，后台化需改关窗链式结构）、
  `imagePaste`（百 KB 级毫秒耗时无收益）。要点：
  - **对话框留 UI 线程**（rfd 弹窗须随消息循环）：fileOpen/fileSaveAs/diffPick 拆为
    「臂内先弹窗取路径 → 后台线程读盘」，flow_open/flow_save_as_to/flow_diff_pick_from
    改纯路径入参（协议线形零改动，前端零改动）
  - **三把互斥锁等价旧 UI 线程串行语义**：`FILE_OPEN_LOCK`（fileOpen 串行保「先请求
    先回包」= 前端标签打开顺序，含 Init 臂启动文件）、`SEARCH_IN_FILES_LOCK`
    （searchInFiles 与 replaceInFiles 互斥，替换写盘期间不并发扫同一棵树）、
    `BACKUP_IO_LOCK`（后台化的 backupSave 写 .bak 与 flow_save 的 clear_for 互斥，
    防同路径竞态复活已保存文件的陈旧备份；ReadBackup/ClearBackups 同锁）
  - **免锁依据**：formatTextReq（reqId 对账）/readLines（前端 pending 互斥 + path
    对账）/writeSlice（sliceModel 对账）/fileSaved（path 对账）回包自带相关性
  - 冒烟实证（CDP 便携沙箱，ui/smoke-bg-commands.mjs 13 断言全绿）：仓库根
    数万文件罕见词全量扫描期间 recentFiles 探针**先于** searchInFilesResult 回包
    （UI 线程未阻塞的直接证据）→ replaceInFiles 计数/落盘/.bak 留底 →
    fileOpened/pluginList/workspaceEntries 回包正常；--shot 截图实证 CLI 启动
    文件经后台链路正常开标签；宿主单测 298（+spawn_bg 回包投递契约）全绿
- **文件拖放接管（2026-09-15）**：此前窗口零拖放拦截，把文件拖进 CrabPad 落入
  WebView2 默认行为——可渲染类型直接导航走丢应用，天然不可渲染的文档类型
  （docx/xlsx 等）新打开浏览器/系统默认程序窗口。新增 `ui/src/filedrop.ts`：
  全局捕获期拦截 dragover/drop，仅当 dataTransfer.types 含 `Files`（OS 文件拖放）
  才 preventDefault + stopPropagation（Monaco 选区拖放等应用内 DnD 的
  text/plain 载荷不受影响）；文件完整路径取 WebView2 非标准 `File.path` 扩展
  （标准 Chromium File 不暴露路径；缺 path 静默跳过），经既有 fileOpen 桥命令
  打开——未知扩展名由 langIdFromPath 兜底 plaintext（即「txt 模式」，零宿主改动），
  目录项经 webkitGetAsEntry 剔除。纯函数 collectDroppedPaths 单测 5（前端 56 全绿）；
  冒烟实证（CDP 便携沙箱，ui/smoke-filedrop.mjs 12 断言全绿）：合成 drop 默认行为
  被抑制且不导航、text/plain 拖拽不拦、真实桥 fileOpen 二进制 .docx 按文本开标签。
  真实 OS 拖放的 File.path 注入无法合成，留人工回归（拖一个 .docx 进窗口应在
  标签内按纯文本打开）
- **双击启动文件标签定位修复（2026-09-17）**：文件关联双击 = 新进程 + 会话恢复
  + fileOpened 并发——restoreFromSession 收尾无条件回填快照 active 索引，把
  openFromHost 刚激活的启动文件标签抢回旧焦点（多标签恢复慢时必现「打开了但
  没定位过去」；启动文件插队后快照索引还会错位到别的标签）。修复：恢复收尾改走
  纯函数仲裁 `stores/sessionFocus.ts::resolveRestoredActiveIndex`——启动窗口
  （恢复未收尾）内经 fileOpened/fileLarge 显式打开的路径（pendingFocusPath）
  优先于快照 active；appendTab 改返回所建标签（同族隐患：openLargeFromHost 原按
  尾部索引取标签，恢复交错时尾部可能已被新恢复标签占据，会误标大文件只读态；
  切片打开调用同步改用返回值）。前端单测 +6（62 全绿）；CDP 冒烟
  （ui/smoke-startup-focus.mjs，便携沙箱 5 标签会话 + 启动文件参数）修复前
  两用例复现 FAIL、修复后 6 断言全绿（在会话中/不在会话中均正确定位且不重复开）
- **单实例门控（2026-09-18）**：双击不同文件各开一窗（shell 关联 = 每次新进程）
  改为单窗口语义——`src/single_instance.rs`：命名互斥锁
  `Local\CrabPad.si.<exe 全路径 FNV-1a>`（锁名含 exe 路径哈希 = 同谱系单实例，
  便携版/安装版并存互不串扰；Local 命名空间登出即清）+ 同谱系后来者经 WM_COPYDATA
  把双击文件路径（'\n' join，UTF-16 载荷，tag 'CPD1' 防误寄主）转发给既有实例后
  即刻退出；接收臂（wndproc WM_COPYDATA 分支）同步处理（载荷指针仅本条消息有效）：
  SetForegroundWindow 置前（发送方先 AllowSetForegroundWindow(pid) 让渡前台权，
  双击启动期 shell 未剥夺）+ IsIconic 先 Restore；路径复用 open_dropped_files
  链路（后台线程 + FILE_OPEN_LOCK → fileOpen 开 tab，前端零改动）。要点：
  - 目标窗口定位 = EnumWindows 按「类名 CrabPad + 目标进程 image 路径 ≡ 本进程」，
    不用裸 FindWindowW（防把文件发给异谱系窗口）；进程 image 经
    QueryFullProcessImageNameW（PROCESS_QUERY_LIMITED_INFORMATION）
  - 对端启动早期窗口未建好 → 重试 3 次（间隔 300ms；Send 本体
    SendMessageTimeoutW SMTO_ABORTIFHUNG 5s）仍失败**放行自启**（双击永远有
    响应优先于严格单例，diag 留痕）；CreateMutexW 失败同样放行
  - 接收侧 WebHost 未就绪（启动孵化期收到转发）→ 路径入 PENDING 暂存，
    Init 臂 drain_pending 与 STARTUP_OPEN 同模式补开（真实场景收到过并实证：
    diag「暂存 Init 消费」）；`--shot` 截图回归模式跳过门控（多实例并行截图）
  - windows-sys 零新增 feature：COPYDATASTRUCT 手写 24 字节 #[repr(C)]
    （#[allow(non_snake_case)] 对齐 winuser 字段名）；WM_COPYDATA/
    SendMessageTimeoutW/AllowSetForegroundWindow 均在已启用 WindowsAndMessaging
  - 冒烟实证（便携沙箱 + CDP + diag 双端对账，ui/smoke-single-instance.mjs，
    20 断言全绿）：beta/alpha 两轮转发（接收「转发到达」+ 发送「转发成功」成对
    diag + tab 直证 + recent 记录三通道交叉）→ 无参启动仅激活不开新 tab →
    --shot 跳过门控并行存活 → 异谱系 twin（独立目录 + 独立 Data 副本 exe）
    自启不转发/其谱系内第二副本正常转发 → 主实例 PID 全程不变。
    **甄别教训**：① tasklist 轮询 ~300ms 追不上「转发即退」进程，进程级断言
    要以 diag 成对留痕为准；② 转发激活后旧 CDP page target WS 会失效，每次
    断言须重新 fetch /json/list；③ 主实例 UDF 被占时并行 --shot 进程 WebView2
    报 0x8007139F → create Err → MessageBoxW 阻塞（WebView2 用户数据目录
    互斥固有行为，与门控正交；--shot 部署态总是独占 UDF，单 UDF 隔离复跑
    diag「shot: captured」+ 36KB 产物实证）；④ 残留 msedgewebview2 孤儿持
    UDF 锁会让新 controller 全部中止——冒烟前置须清本沙箱 UDF 的 webview 孤儿
- **文件拖放 OLE 层接管（2026-09-17）**：filedrop.ts 只能抑制默认行为——JS 实测
  拿不到 File.path（WebView2 无 Electron 的路径扩展），真开文件走
  `src/webhost/drop.rs`：手写 IDropTarget（oleidl.h 槽序）+ IDataObject 前六槽
  （objidl.h 槽序），前端 Init 后枚举全部子窗口**先撤后注**覆盖注册。
  实证要点（两轮 diag 对照）：WebView2 的 Chrome_WidgetWin_1 归浏览器进程，
  其拖放目标跨公寓撤不掉（RPC_E_WRONG_THREAD），但失败的 RevokeDragDrop 有
  摘除窗口 OleDropTargetInterface 属性的副作用，随后的 RegisterDragDrop 才能
  S_OK 接管路由；省略撤销会被 DRAGDROP_E_ALREADYREGISTERED 拒绝。安装时机
  必须在 Init 后（create 完成时 Chromium 子窗口尚未注册，探针必空）。
  Drop 经 DragQueryFileW 取 CF_HDROP 全路径（目录剔除、保序去重）→
  main.rs open_dropped_files → fileOpen 后台链路。取舍：外部文本拖入编辑器
  失效（原目标指针不可得无法透传）；DragEnter/Over 经 AtomicBool 保持光标
  判定一致（非文件载荷回 NONE）。windows-sys 增
  Win32_System_Com_StructuredStorage feature（STGMEDIUM/ReleaseStgMedium
  双 feature 门控）。实证：便携沙箱真机 OLE 拖拽（Explorer→窗口，物理鼠标
  注入，target/smoke-drop/drag.ps1 手法）——diag `drop: 1 file(s) -> fileOpen`
  + drag-me.txt 标签开出激活；smoke-filedrop 12 断言全绿（JS 兜底语义不受影响）
- **大文件换窗串行化修复（2026-09-21）**：用户报「组合条件查找到 7 条只有 6 条
  高亮，最后一条不亮」。根因：`loadLargeWindow`（查找命中跳转换窗）不设
  `ls.pending` 互斥检查——滚动换窗 ensureVisibleWindow 有守卫而它直连发
  readLines；宿主每请求一个后台线程扫全文件（totalLines 每次重数），并发请求
  回包乱序时**旧窗口后到覆写新窗口**，跳转目标 pendingLargeReveal 已被先到的
  回包消费 → 目标命中行落出最终窗口，词级高亮/当前行标记永远补不上
  （「最后一条没有高亮」现场）。修复（纯前端，协议零改动）：LargeState 增
  queuedStart/queuedReveal——pending 期间 loadLargeWindow 与 handleSliceSaved
  的换窗请求 coalesce 为最新目标，handleLinesRead 落窗后立即补发（保持 pending
  锁不走 50ms 解锁），恢复「同标签在途仅一个请求」不变式；另有自愈守卫——
  consumeLargeReveal 落窗不含目标行时按该回包带来的最新 totalLines 重跳
  （上限 2 次，覆盖查找期间文件被外部追加致 totalLines 过期/首窗未落位即跳转
  两类残余路径；目标行已随截断消失则放弃）。冒烟实证
  （ui/smoke-find-large.mjs，便携沙箱 + largeFileMB=1 + CDP）：拦截
  chrome.webview.postMessage 挂起 readLines 后**倒序释放**制造确定性乱序——
  修复前 3 FAIL（最终窗口被旧回包覆写、命中 7 无高亮无标记），修复后 19/19 全绿
  （挂起仅 1 请求、补发链 [450-949]→[801-1300] 有序、末行高亮+标记在场+命中行
  落可视视口——gutter 渲染行号 DOM 真值断言；外部追加 4000 行后跳新命中
  自愈重跳落窗正确）。前端 62 单测 + 宿主 301 单测全绿
- **查找命中行导出（2026-09-21）**：查找面板主行新增「导出命中行」按钮——全部
  命中行按文件序导出为独立未保存标签（dirty，关闭有保存提示），供大文件某类
  数据的时间线离线分析。大文件走新桥命令 `searchFileExtract`（宿主
  `host::extract_matched_lines` 流式复扫、与 search_file 同谓词同口径，收集命中行
  **全文**而非行号；行数 10000 + 字符 800 万双上限截断，spawn_bg 后台 + post_to_ui，
  回包 `searchExtractResult{path,text,hits,truncated}`，截断时弹窗告知为部分结果）；
  普通文件直接取当前 model（matchedLines 即其行号，含未保存编辑，不读盘）。
  bridge.rs 的 conditions 解析随本命令提炼为 parse_find_conditions 共享（两命令
  同一白名单语义）。冒烟实证（smoke-find-large Phase D）：导出标签内容精确等于
  8 条命中行按文件序（含外部追加的新命中），导出后查找状态不受扰。宿主 302 单测
  全绿（新增提取口径/GBK/末行无换行/截断闸用例）
- **大文件后台扫描进度行重做（2026-09-21）**：用户反馈原「后台扫描中 · 已扫 N 行」
  单行灰字提示太小不显眼、让人不知道在搜索；参照主流进度条惯例（NNg/GM material
  determinate/indeterminate + VS Code/IDEA 的 spinner+百分比+取消）重做：
  - 前端 FindPanel：searching 期间渲染 `.find-progress`（spinner + 「扫描中 N% · 命中
    M」/「后台扫描中 · 已扫 N 行 · 命中 M」标签 + 右侧百分比 + 停止钮(rect) + 进度条）；
    totalBytes>0 且 scannedBytes>0 → 确定态（宽度=百分比），否则不定态滑条；停止钮
    cancelPendingSearch（sendSearchCancel + 本地复位含字节归零）；模板 `.find-status`
    改 `v-if="!searching"`（扫描中由进度行取代灰字）
  - 宿主 search_file：`SearchEvent::Progress` 增 `scanned_bytes/total_bytes`（total 取
    `std::fs::metadata().len()`，逐 read 累加）；进度节律由 65536 行改**双闸 8192 行或
    350ms**（大行文件下行闸过稀，时间闸兜底可感知节律；纯函数单测同步 6 参契约）
  - 桥：`searchProgress` 增 `scannedBytes?/totalBytes?`（旧宿主缺省容忍，前端解析器
    仅在 number 时透传）。**真 bug 收缴**：首版解析器返回对象字面量漏传这两个字节
    字段 → 前端 totalBytes 恒 0、进度条永远不定态；宿主明明发了 10 事件、前端却 0
    确定态采样，两端契约单测都绿仍全绿（又一「单端补字段、镜像端漏透传」实例，
    只有 GB 级真扫冒烟能暴露）
  - i18n：find.scanningProgress / find.cancelSearch（中英）；styles.css `.find-progress*`
    （spinner 旋转 + 不定态滑动 keyframes，全走主题变量）
  - 冒烟实证（smoke-find-large Phase E 拆 E.1 自然跑完 / E.2 停止钮，累计 28 断言全
    绿）：文件放大 ~0.9GB（32KB 行 × 28000，全扫 ~3s）→ 进度行+停止钮在场 → 首字节
    进度前不定态 → 确定态百分比推进（11%→31%→40%→62%→69%…98%）→ 扫描中段点停止
    钮宿主记 cancelled、进度行消失。**冒烟三坑**：① Phase D 导出后活动标签切到普通
    标签，不先点回 big.log 则改条件重查的是普通标签（不发 searchFile、无扫描）；
    ② 快盘 1.2GB 全扫 <1s，不能先 sleep 再轮询——改条件后 t=0 起轮询且放大文件留
    出窗口；③ CDP 端口须空闲（残留实例会误驱旧进程，B/C 窗口断言全错），冒烟前置
    校验 9228 端口已加门控
- **BOM 可见可控（2026-09-21）**：IDEA 式状态栏编码项（`.sb-enc`）点击弹 BOM 菜单
  ——「移除 BOM / 添加 BOM」双操作（设计规格
  `docs/superpowers/specs/2026-09-21-bom-toggle-design.md`）。
  语义：BOM 变更 = 内存标志 + 置脏，随下次保存落盘（不立即写盘、不进 undo 栈），
  不做编码转换；可用性规则 `ui/src/stores/bomRules.ts`（仅 UTF-8 可移除/UTF-8 无 BOM
  可添加，GBK 等无 BOM 概念双禁用；大文件/切片标签禁用）。链路：`DocTab.bom` 字段
  ← fileOpened/fileLarge 回包带 `bom`（协议容缺省 = 旧语义兜底）→ fileSave 显式 `bom`
  位 → 宿主 `write_file` 按显式位写头（**顺手修复缺陷**：打开无 BOM 的 UTF-8 原样
  保存曾被塞 BOM，f856759）→ session 往返逐标签带 `bom` 不漂移。验证：宿主单测
  （写头口径/GBK/无 BOM 兜底）+ 前端单测 `ui/tests/bom.test.mjs` + CDP 冒烟
  `ui/smoke-bom.mjs` 四阶段 17 断言全绿（移除落盘/缺陷回归+添加/GBK 双禁用+点外
  收起/杀进程会话往返标志一致+再保存无漂移）。**冒烟手法两教训**：① 桥消息必须
  **对象形态**发送——`postMessage(JSON.stringify(..))` 的字符串载荷会被 WebView2
  再编码为 JSON 字符串，宿主 parse_inbound 白名单外静默忽略（页面里正确姿势 =
  模板串插对象字面量 `postMessage(${JSON.stringify(obj)})`；宿主→前端回包倒是
  已解析对象）；② 保存完成真实信号 = 宿主 `fileSaved` 桥回包（挂原生 message
  监听按 path 过滤），**dirty 位轮询不可靠**——从未脏过的标签发出瞬间即通过，
  且迟到回包会清掉之后菜单刚置的脏位（曾致 P2/P4 三处假失败）
- **BOM 右键菜单入口（2026-09-22）**：用户反馈状态栏入口不可发现（文件信息区看不出
  有无 BOM、不知从哪操作）——编辑器右键菜单（ContextMenu.vue editor 分支尾部）追加
  BOM 组：「移除 BOM / 添加 BOM」与状态栏菜单同一套 bomRules，**不可用置灰可见**
  （GBK 无 BOM 概念/大文件/切片标签双灰仍在场 = 可发现性），动作 = setBom 内存
  标志+置脏随下次保存落盘；i18n 复用 bom.remove/bom.add 既有键。冒烟 smoke-bom.mjs
  增 Phase 5（7 断言累计 24）：右键 = 向 `.editor-host-split` 派发冒泡 contextmenu
  事件（容器自身监听，Monaco contextmenu:false 不拦），菜单项按 textContent 含
  'BOM' 语言无关匹配（[0]=移除 [1]=添加）→ 移除/添加往返 + 磁盘逐字节对账 +
  GBK 双灰可见
- **编码转换 / 文件名复制 / 标签居中（2026-09-23，用户四点需求）**：
  - **① 编码转换（Notepad++ 式）**：打开乱码文件可改编码。宿主新增「按指定编码重读」
    通道——`host::read_file_as(path, encoding, max)`（不做自动检测：`Encoding::from_name`
    解析，BOM 位按目标编码判定 UTF-8 查 EF BB BF/UTF-16 查 FF FE·FE FF/GBK 恒 false，
    解码语义与检测通道同源剥 BOM+lossy）；桥 `fileReinterpret{path,encoding}` →
    出站 `fileReopened{path,text,encoding,format,bom}`（形状同 fileOpened，前端挂既有
    标签全量替换）；`main.rs flow_reinterpret` = spawn_bg 后台免锁（回包按 path 对账，
    同 formatTextReq 语义）+ 上限复用 large_file_threshold_mb（大文件纵深防御拒绝）。
    前端「转为指定编码」纯内存（`convertEncoding`：tab.encoding=target+置脏，随下次
    保存/自动保存落盘，saveActive/autosaveTick/会话快照/备份全链路自动跟随，宿主零改）；
    「以指定编码重读」= `reinterpretAs`（脏标签 confirmBox「丢弃未保存修改」确认后发
    fileReinterpret）→ `applyReopened`（model.setValue 全量替换+encoding/bom/text 更新
    +置脏；undo 栈随 setValue 重置属 reload 语义）。规则纯函数 `stores/encRules.ts`
    （ENCODINGS 4 项白名单镜像宿主 lang.rs + canReinterpret：有路径+非大文件/切片+目标≠
    当前；canConvert：非大文件/切片+目标≠当前，未保存可用随另存生效）+ 单测。
  - **② 底栏编码项点击切编码**：StatusBar `.sb-enc` 菜单从纯 BOM 扩为三分组——「以指定
    编码重读」4 项 +「转为（保存时生效）」4 项 + BOM 移除/添加，复用既有弹层/点外收起/
    切标签收起机制 + encRules 置灰可见。编辑器右键 ContextMenu BOM 组后追加编码组
    （「以…重读」4 +「转为…」4；未保存隐藏重读组、大文件/切片整组隐藏——它们状态栏侧
    仍置灰可见保可发现性）。**取舍**：大文件无编辑器右键菜单（EditorHost.onContextMenu
    对 large 早退 = 既有行为），编码组无从入口即拒绝。i18n 新增 enc.*（rereadSection/
    convertSection/rereadItem{0}/convertItem{0}/reinterpret op 标签/rereadConfirm{0}）。
  - **③ 文件名点击复制**：`ui/src/clipboard.ts`（navigator.clipboard.writeText + 隐藏
    textarea/execCommand('copy') 兜底，纯前端零宿主改动）；底栏 `.sb-path` 点击复制全路径
    + 成功闪现「已复制」1.2s（未保存标签无路径不响应，CSS cursor:pointer+hover）；
    标签右键菜单增「复制完整路径/复制文件名」（未保存标签置灰可见）。
  - **④ 标签居中定位**：`stores/tabScroll.ts::centerScrollLeft` 纯函数（getBoundingClientRect
    差值法手算目标 scrollLeft，不依赖 offsetParent，钳位 ≥0，未溢出 delta≈0 无副作用）+
    TabBar `watch(docs.activeIndex)`（flush post 等 DOM 更新后取 `.tab.active` 几何 →
    scrollTo smooth）。标签条为唯一横滚祖先（外层全 hidden）无侧滚风险；批量打开/切换/
    关闭补正 activeIndex 全经该 watch 覆盖。**末尾标签居中受右边界钳制**（scrollLeft 到
    max 即止），冒烟对中间标签断言几何居中（≤半标签宽偏移）、末位只验可见。
  - 验证：宿主单测（read_file_as 指定编码解码/UTF-8 乱码 FFFD/BOM 位矩阵/上限拒/不支持
    编码拒 + 桥 parse/shape + flow_reinterpret 回包，累计 308 全绿）+ 前端单测
    （encRules 矩阵 + centerScrollLeft 边界 + fileReopened 容缺省，node --test 70 全绿）
    + CDP 冒烟 `ui/smoke-encoding.mjs` 26 断言全绿（转码往返磁盘字节级对账 GBK B2E2/
    UTF-8 E6B5 / 重读乱码修复往返 + 脏态确认框 / 大文件置灰+右键门控对照 / 底栏+标签
    复制通道 spy / 连开 20 中间标签居中偏移 5px）
  - **冒烟三坑**：① 保存回包竞态——`saveActive` 先于 `waitForSaved` 装监听器时 fileSaved
    早到被漏（小文件宿主后台线程毫秒级完成）；改为「装监听+触发 saveActive+等标志」
    同一同步块（`saveAndWait`）；② 无头 CDP 剪贴板成败不确定——注入 spy 拦截
    navigator.clipboard.writeText / document.execCommand 记录调用并强制成功，验证接线
    而非真实剪贴板内容；③ `getBoundingClientRect()` 无 `clientWidth` 属性（DOMRect 只有
    width），冒烟 contCenter 误用 `cr.clientWidth` 恒 NaN 致居中断言永假，改用 `cr.width`

- **会议纪要全面体检整改（2026-09-25/26，用户「全面修复」指令，review 双 agent 全量通读）**：
  - **P0×4**：① Cancel 只落状态机不停采集（`flow_meeting_ev` 仅 Stop 分支停麦）→ 取消后麦克风常开、残留句柄令下一场 recordOn 幂等命中**全程空录**——修复 = Cancel 同步停采集+取消管线令牌（take_meeting_pipelines+reap）；② 最小化活跃会话 `closeMode()` 无条件 `sendMeetingModeOff` **杀掉本地引擎**，录音继续而后续切片全败——修复 = 前端 `isActive` 时不发 modeOff；③ 窗口 ✕/菜单退出对进行中会议无守卫 → App/MenuBar 双入口 confirmBox（`meeting.confirmWindowClose`）；④ 连续保存两段转写编辑、确认事件先清队首草稿又**摘了 editAckQueue**，后一段失败回包落空 → 草稿永久 pending、纪要按钮永久禁用——修复 = 确认事件**不摘队列**（队列与 actionResult 一一对应，草稿已删时回包静默消化）
  - **宿主 P1/P2**：设备丢失后 Resume 直接重启录音管线（失败回退 paused+明示事件）；崩溃恢复重转判据改 `transcript_needs_retranscribe`（失败占位段也重转）+ 时间轴锚定既有段落最晚 t1；配置库**读失败不再播种**（会拿 settings.json 旧值覆盖 DB 现值）；whisper 存活检查/死句柄 reap/端口占用预检/死亡中途重拉；ASR worker 连续 3 片全败**熔断**（不再逐片 360s 拖死 Finish）；sherpa 早退路径 kill 子进程；Finish 增 `MEETING_ASR_PENDING==0` 门控（双管线并存不提前 done）；Pause→Resume 丢弃 200ms 残音；Stop/Cancel/RecordOn/Off 后台化（join 采集线程不再占消息泵）；finalize 落盘失败**暂存补写**（MEETING_LOST_PARAS 随下次成功落盘 flush）+ 同 seq upsert（重转不重复计数）；minutes prompt 截断（notes 2 万/转写 6 万字符，头 2/3+尾 1/3）；**路由钉死** MEETING_ACTIVE_ROUTE（会中改设置不中途换引擎，modeOff 清除）；legacy 端口 0 钳位、播种补 engine/modelType/hotwords、恢复扫描上限 16→64、bundled 探测与 resolve 同一解析、whisper spawn 端口预检；失败段文案中性化（技术错误串只进 diag）
  - **语言/翻译专项（用户核心诉求「对话不能自动翻译」——原全链路零翻译能力、零语言配置）**：新设置 `asrLang`（auto/zh/en，云端请求 language 字段 + 本地 whisper spawn `-l` **设置变更热重启**）、`translateLang`（off/zh/en）、`minutesNormalize`（纪要生成方言/外语→规范普通话书面语指令）、`local.itn`（SenseVoice ITN 开关，此前硬编码）；新桥命令 `meetingTranslateSeg`（LLM 60s 短超时段级翻译，译文落 `transcripts[].translation` 随 meeting.json 持久化 + transcript 事件对账；状态回包增 `llmConfigured` 供按钮置灰）与 `meetingRetrySeg`（**单段重转**，此前失败段只能手改文本）；设置面板摘除 speaker 死开关（openai-audio 无分离且宿主无消费点）
  - **前端**：chunkDone 占位卡不被 5s 轮询对账抹掉（pending 段合并保留）；summarize 300s 超时强解 + meetingOpen 15s 超时（定时器 unref 兼容 node 测试）；成功动作清陈旧 lastError + 手动清除钮 + 最小化期错误上状态栏（⚠ 前缀）；同名档案覆盖确认；迁移死等改仅 busy 态等待；打开会话 chunksTotal 按 recordings 口径 + seqLast 归零；分段回放失败瞬时提示（不再静默）；NotesPane 就绪前插入请求补放；纪要视图引用切回笔记页签；说话人组合框 ↑↓ 键盘导航 + 空候选「新建为参会人」快捷项；检索回退 400→1200ms；卸载钩子去重、lastTranscript 死字段清理、「默认会议」常量化、summaryHint 过期文案修正
  - **验证**：宿主 316 单测全绿（+8：translation 往返/清译文/重转判据/截断/归一化开关/翻译 prompt/ITN/多语言 multipart）；前端 78 全绿（+8 新增 meeting-fixes.test）；CDP 冒烟 `ui/smoke-meeting-fixes.mjs` 24 断言全绿（设置四控件/回显对账/译文渲染/重转按钮/译按钮置灰/✕ 守卫弹窗/归档）。**冒烟基建教训**：① 异常退出必须清理沙箱进程——残留实例占固定 CDP 端口会让后续轮次**误驱旧实例**（断言跑在陈旧状态上，`meetingId` 现象为上轮会话 id）；改**每轮随机端口**+失败清理守卫；② rmSync 失败必须显式中止（残留会话污染列表）；③ sqlite **WAL 模式**主库文件内容滞后，UI 冒烟勿断言主库文本；④ Git Bash 向 powershell -C 传 `$_` 会被展开，复杂清理写成 .ps1 文件执行
  - **未做（留后续）**：M-B 说话人分离（CAM++ 声纹）、M-C 降噪、docx 导出（需新增 docx-rs crate，按约定待确认）、回放通道流式化（HostApi.h 冻结，512MB 整读保持）、麦克风相关真机回归（Cancel 停麦实机、sherman 实机转写）

- **预览滚动锚点同步 + 预览全屏 + 文本识别插件化（2026-09-26，用户三需求批次）**：
  - **滚动卡顿根治（P0 观感）**：双向滚动同步从「像素比例 + 100ms 定时器」重写为
    **块级锚点映射 + RAF 合并 + 方向锁**——编辑器推「可视首行/总行数」行序比值
    （ui.previewEditorSync{seq,lineRatio}），PreviewPane 渲染后 rAF 缓存块级子元素
    offsetTop 锚点、按锚点 O(log n) 插值 scrollTop（`ui/src/preview/anchorSync.ts`
    纯函数单测 5）；方向锁双保险（程序性写入后 150ms 屏蔽自身回声反推 + 预览用户
    滚动中屏蔽编辑器推送），渲染期冻结同步。旧比例法在长文档上乒乓拉扯（一哏一哏
    观感主因），连同「重渲染图片全部打回占位盒再换回」的高度跳变一并修复（已加载
    本地图重渲染时直接复用 dataURL）。
  - **预览全屏**：ui.previewFullscreen（视图菜单 checkable 项 + 预览悬浮退出按钮 +
    Esc 退出；弹窗/查找面板打开时让位）；`.editor-split.preview-fullscreen` 预览独占、
    编辑器 display:none（Monaco 不销毁，退出即恢复）；预览不可用时自动退出。
  - **文本识别（高亮）模块化第一期**：monaco.ts 的 LANG_CHUNKS/registerBasicLanguages
    删除，内置 16 语言 monarch 全部迁入 6 个系统插件（`plugins/crabpad-lang-*/lang/
    <id>.monarch.json`），走既有 `plugin.json monarch 字段`管线（toml 示例同路径，零
    新机制）——**语言高亮 100% 由插件承载**，Monaco 退化为纯内核。提取工具
    `tools/extract-monarch.mjs`（vm 沙箱执行 chunk 捕获 define 导出）。
  - **两次血训**：① Monarch chunk 里规则数组的正则是 JS RegExp 字面量，
    `JSON.stringify` 会退化成 `{}`（且 vm 沙箱产物跨 realm，instanceof 不可靠，
    须 `Object.prototype.toString` 判定）——高亮静默失效且不报任何错误，只能靠
    「token class 区分度」冒烟断言兜底；② vendor/monaco 是 **git 跟踪的手工裁剪集**
    （118 文件 7.8MB），裁剪前先写依赖可达性分析器（tools/tree-shake-analyze.mjs，
    AMD define deps + require + **import() 动态懒加载**都要抓，漏 import() 会把
    css/html/json/ts 的懒加载链判死误删），**vendor 从此冻结、只增不删**。
  - 验证：宿主 316 单测 / 前端 83 单测（新增 preview-anchor 5）/ 冒烟
    `ui/smoke-preview.mjs` 27 断言全绿（滚动跟随/反向/图片复用/全屏/16 语言高亮
    token 区分度）+ 会议冒烟 24 断言回归绿。
  - **自研编辑器路线设计文档** `docs/superpowers/specs/2026-09-26-editor-kernel-roadmap-design.md`：
    四期路线（E1 防腐层 → E2 自研 MVP 兼容 Monarch JSON → E3 Diff/撤销/多光标/大文件
    虚拟化重写 → E4 摘除 Monaco），用户硬性约束落为验收口径（低内存/单插件驻留/
    主线程 16ms 预算不卡死/切换顺滑），Diff/IME/撤销栈三座大山与回退策略在案。

- **内存账本与低内存模式（2026-09-26，用户「空闲 500MB」诉求的数据化回应）**：
  `ui/smoke-mem.mjs` 分阶段采样（S0 空闲→S6 全关）实测：**空闲 440MB 中 WebView2
  多进程底盘占 ~400MB（browser 134+GPU 96+renderer 105+utility 67），页面 JS 堆仅
  18MB**——「重写页面引擎」吃不到大盘，底盘是 WebView2 地板。落地 **低内存模式**
  （`editor.lowMemory` 设置 → 宿主 main.rs 启动追加 `--disable-gpu`，GPU 进程
  96→44MB，空闲 -50~77MB；滚动改软件光栅默认关；设置面板「存储」分组，重启生效，
  命令行链路冒烟实证）；**大文件放大 +138MB/20 万行**（model 只装 500 行窗，放大
  来自 Monaco 渲染层与 V8 不还页）记录为 E3 虚拟化最大单点动机。完整账本与杠杆
  排序在设计规格 §0.5。`tools/tree-shake-analyze.mjs`/`extract-monarch.mjs` 随
  E0 批次入库。**压缩第二批（2026-09-27，用户「尽力压缩、新框架再研究」）**：
  ① 行为瘦身安全子集默认启用（`--disable-background-networking
  --disable-component-update --disable-domain-reliability --metrics-recording-off
  --no-first-run --disable-features=Translate`——跨版本稳定、不碰渲染路径）；
  ② **最小化即修剪**：WM_SIZE(SIZE_MINIMIZED) → `meminfo::release_working_sets()`
  （与 mem-guard 同一 PSAPI 机制，无冻结接口改动；实测修剪后 WS 707→214MB /
  低内存模式 92MB，还原时按需软换回）；③ 低内存模式实测复核（S0 440→389MB，
  Priv 236→159）。自研渲染 worktree `.worktrees/gui-renderer`（gui/renderer-poc）
  M1 端到端达成（wgpu30+cosmic-text0.19+taffy0.14，中文混排 `--shot` 出图实证），
  wgpu30 API 迁移十则血训在记忆与设计文档 §5，M2 起 glyph atlas/内存底账。
- **渲染路线证据复核 + 实现方案拍板（2026-09-27/28 隔夜，gui/renderer-poc 分支）**：
  - 五路全网调研（GUI 框架/文字栈/三平台 IME/内核先例/WebView2 底盘），报告
    `docs/superpowers/specs/2026-09-27-render-roadmap-research-validation.md`
    （95a3d5c）：证实 10 修正 3——Floem 未归档只是低活跃、gpui 官方缓滞 gpui-ce 接棒、
    Blitz 2026-09 被 Cognition 收编、TrySuspend 在 ICoreWebView2_**3**、Monaco 动机
    硬数（50MB 文件 JS 堆 385MB/advanced 换行 4-6GB）、**用户新增跨平台硬约束
    （不只 Win）下 E4 候选 3 仅 Windows 成立**、自研栈成三平台唯一一致路线。
  - 实现方案（施工图）`docs/superpowers/specs/2026-09-28-editor-render-implementation-plan.md`：
    技术路线拍板（D1-D6）——**撤销 E2/E3 JS 内核路线、内核一次落 Rust（K 系列）、
    CM6 降条件触发备胎（触发条件在案）**；轮子四分法（可用 11/翻版 6/自研 9/专利候选 5——
    P1 块级锚点滚动同步、P2 大文件乱序自愈已实现可交底，P3/P4 差分回归+Monarch 单源
    将建，**专栏发表必须先于专利交底的后做**）；里程碑 M2(1.5-2 周)→SP IME spike 并行→
    M3(2 周)→K 系列(~6 周)→M4 决策门；架构蓝图 gui/src/{render,edit,ime}+testdata/golden；
    备胎 Z（CM6-WebView 换核）三触发条件钉死。设计文档已补 v1.2 版本注记。

## 目录速览

| 路径 | 用途 |
|---|---|
| `src/main.rs` | 窗口外壳：wndproc（NCCALCSIZE/CHITTEST/SIZE）、消息循环、桥 dispatch（会议域臂兜底移交 meeting_host）、文件 IO/设置 flow |
| `src/webhost/` | COM 手写 FFI：`com.rs`（IID/vtable）、`handlers.rs`（回调+资源拦截）、`loader.rs`（dll 释放装载）、`mod.rs`（环境创建封装）、`drop.rs`（IDropTarget 拖放接管，OLE 层） |
| `src/bridge.rs` | 桥协议：postMessage JSON 解析/白名单分发（与 ui/src/bridge/protocol.ts/ 镜像） |
| `src/meeting_host.rs`（2026-09-14 域拆分） | 会议域宿主编排：会话状态/配置库（meeting.sqlite3）/存储根/录音切片/ASR 转写管线/本地引擎管理 + HostAction 会议域 dispatch_action |
| `src/host.rs`（P1） | 文件 IO/编码检测/格式化/备份/最近文件/工作区列目录/跨文件查找替换/运行命令等宿主服务 |
| `src/settings.rs`（P1） | 设置持久化（窗口几何/最近文件/最近工作区/editor 子树/cache 子树） |
| `src/lang.rs` | JSON/SQL/Markdown/XML 格式化、格式识别、编码检测（纯函数，测试覆盖） |
| `src/backup.rs`（P3） | 定时备份 .bak 与崩溃恢复候选 |
| `src/session.rs`（P2） | 会话快照 session.json 读写 |
| `src/cache.rs`（P3） | 缓存位置 UDF/便携模式/启动清理编排 |
| `src/find.rs`（P3） | 查找条件模型（多条件组合，大文件流式查找与前端 engine.ts 共享语义） |
| `src/plugins.rs`（P5） | 插件清单扫描/校验/删除（id/engines/路径安全/贡献数量与长度上限，纯函数） |
| `src/meeting.rs`（P7-M1） | 会议纪要状态机/存储树目录构建/meeting.json·notes.md 原子读写（纯函数，测试覆盖） |
| `ui/src/bridge/protocol/`（2026-09-14 域拆分） | 桥协议前端按域分文件：shared/chrome/editor/plugins/meeting（消息接口+域解析器），protocol.ts 仅作组合层 |
| `ui/src/meeting/`（P7-M1） | 会议前端模块：store.ts 状态/计时/节流 + NotesPane.vue（Monaco 第二实例）+ TranscriptStream.vue |
| `ui/src/plugins/`（P5） | 前端插件模块：registry.ts 贡献注册表 + host.ts 装载编排/ctx + types.ts 镜像 |
| `examples/plugins/`（P5） | 示例插件（crabpad-lang-toml：拷入 data_root\plugins\ 重启生效） |
| `src/assets.rs` | 内嵌资源表二分查找 |
| `src/ffi.rs` | user32/dwmapi/shell32/kernel32 窗口级 FFI 集中声明 |
| `ui/dist/`（P1+） | 前端构建产物（**本地产物不入库**，.gitignore 排除；build.rs 构建时内嵌进 exe，磁盘缺失时回退 `assets/ui/` P0 静态页并告警） |
| `assets/webhost/` | HostLoader.dll（x64）+ HostApi.h（SDK 头文件，COM 声明唯一权威） |
| `ui/`（P1） | Vue3+Vite+TS 前端工程（构建需 Node 22+；产物 dist 不入库，本机一次构建长期有效） |
| `build.rs` | 图标资源编译 + 前端资源字节表生成 |
| `docs/superpowers/specs/` | 设计规格（Web 化重构的总纲） |

## 硬性约定（违反即返工）

1. **任何 crate 依赖新增需先确认**。WebHost 经手写 COM FFI 集成（禁 wry 等封装库 等封装库）；
   windows-sys 允许加 feature（已用：Formatting/UI_WindowsAndMessaging/System_LibraryLoader/に命名/Int）。
2. **COM 声明的唯一权威是 `assets/webhost/HostApi.h`**。IID/vtable 槽位任何改动必须回查该头文件；
   `com.rs` 的槽位数量契约测试（字节数=8×槽位数）不得删除。
3. **单消息循环**：主窗口 GetMessageW 循环唯一；WebHost 回调经消息循环派发，创建期泵用 PeekMessageW。
4. **桥协议白名单**：`src/bridge.rs` 与 `ui/src/bridge/protocol.ts` 必须镜像；未知 `t` 忽略；
   资源路径拒绝 `..`/`localhost`（readImage/workspace 路径校验同策略）。
   （P0 期探针消息 `echo`/`shellOpen` 与 M1 旧建会入口 `meetingStart` 已随死路径清扫移除。）
5. **前端资源内嵌**：release 产物是单文件 exe；`ui/dist/` 为本地构建产物**不入库**（.gitignore
   排除，禁止 force-add）——前端改动后先 `cd ui && npm run build` 再 cargo build，build.rs
   构建时从磁盘内嵌；全新 clone 需先构建前端（Node 22+），否则回退 assets/ui 静态页。
   dev 用 `npm run dev` + `cargo run -- --dev-ui` 激活（P1 实装）。
6. **窗口边距契约**：非最大化时 WebHost 四边内缩 5px（可调边框带）；最大化铺满工作区。
7. **bridge 是唯一命令/文件接口**：前端不经网络/bridge 直达内核；底 layer 的 `::deploy` 仅在 WebHost 兼容层。
8. 未经确认不重构 `webhost/` 模块边界与桥协议消息表。
9. **新代码按模块域归位**（2026-09-14 域拆分起）：会议域宿主逻辑一律进 `src/meeting_host.rs`
   （main.rs 只留窗口壳/启动/dispatch/文件 IO/设置 flow）；桥协议新消息按域进
   `ui/src/bridge/protocol/` 对应域文件（chrome/editor/plugins/meeting），不再往
   protocol.ts 堆——protocol.ts 只做组合导出。新增宿主命令沿用「后台线程 + post_to_ui」约定。
10. **前端只展示，业务在宿主**（2026-09-15 体检确认）：新增业务规则/数据加工/IO/持久化
    一律落宿主经桥执行，禁止写进 `ui/src/`；前端只留 UI 展示、交互编排与纯 UI 状态。
    既有豁免（见分期状态「前后端职责边界体检」节，勿扩张）：Monaco 内核交互、插件
    ctx、大文件窗口调度、会议 store 呈现层对账、插件嗅探注册表。宿主侧耗时命令必须
    后台线程 + post_to_ui（编辑器域欠账已于 2026-09-15 整改：spawn_bg 单点 +
    FILE_OPEN/SEARCH_IN_FILES/BACKUP_IO 三锁等价旧串行语义，对话框留 UI 线程）。

## 关键函数/位置索引

| 功能 | 位置 |
|---|---|
| 窗口过程/边界跟随 | `src/main.rs` |
| WebHost 创建 | `webhost::create`（`src/webhost/mod.rs`） |
| 命名空间/IID/vtable | `src/webhost/com.rs`（对照 `assets/webhost/HostApi.h`） |
| 回调/资源拦截 | `wrr_invoke`（`src/webhost/handlers.rs`） |
| 桥分发 | `src/bridge.rs`（调用方法与参数） |
| loader/库装载 | `webhost::loader`（`src/webhost/loader.rs`，`%LOCALAPPDATA%\CrabPad\runtime\`） |
| 资源表生成 | `build.rs`（ui/dist，回退 assets/ui → OUT_DIR/assets_table.rs，路径升序表 + `src/assets.rs` 二分查找） |

## 构建 / 验证（本机）

```sh
rustup default stable-x86_64-pc-windows-msvc
cargo check --bin crabpad --offline     # 最快编译校验
cargo test --bin crabpad --offline      # lang/bridge/com/handlers/loader/assets 单测
cargo build --offline --release         # release 构建（需磁盘上已有 ui/dist；无则先构建前端）
target\release\crabpad.exe              # 手动冒烟
```

> 前端改动（P1 起）：`cd ui && npm run build` 后再 cargo build（dist 不入库，无需提交）；开发期 `npm run dev` 走 Vite HMR。
> 环境提醒：360 杀毒可能锁编译产物 target\，遇构建失败先暂停防护。
> WebHost 排障：诊断日志双通道门控——设置面板「存储 → 诊断日志」开关（editor.diagLog
> 持久化，保存即生效、重启保持）或 env `CRABPAD_DIAG=1`（强制优先，启动期先于设置加载的
> 留痕只能走它）；create 全流程 HRESULT/回调线程/QI IID 落盘 数据根目录\diag.log
> （非便携 = `%APPDATA%\CrabPad\diag.log`，便携 = exe\Data\）。前端侧 Ctrl+Alt+D
> （localStorage crabpad-diag=1）控制 [doc:*]/[find:*] 埋点。COM 回调出参对象若要在
> Invoke 返回后持有，必须先 AddRef
> （P0 血训：漏 AddRef → 对象被 loader 释放 → 悬垂指针 → 一切方法报 0x802A000C）。
> 代码签名（可选门控）：设 `CRABPAD_SIGNTOOL_CMD`（普通命令行，Inno 占位符约定：`$q`=字面
> 引号、`$f`=待签文件）后跑 `tools\build-installer.ps1`，双层签名（内层 crabpad.exe + ISCC 签
> setup.exe/卸载器，签名后自验）；未设置则跳过，与无签名构建完全一致。版本号三处同步：
> `tools/crabpad.iss`、`assets/crabpad.rc` VERSIONINFO、`tools/build-installer.ps1` 产物名。

## 工作方式建议

- **先读代码再动手**：改 COM 声明前先开 `assets/webhost/HostApi.h` 对照槽位。
- **单步单任务**：一次一个可验证小改动；COM/FFI 改动必须跑全套 check/test/release + 冒烟。
- **如遇冲突先问**：方案与协议/COM 声明/分期边界冲突时先请示。
- **完成后给验证**：交代跑过的命令与结果。
- **代码质量标准**：`cargo check` 零警告（P0 已清零），新增代码遵循高内聚低耦合；
  诊断/排查期临时代码（日志插桩、探针、对照实验）在收尾时清理或门控化，不进主干。