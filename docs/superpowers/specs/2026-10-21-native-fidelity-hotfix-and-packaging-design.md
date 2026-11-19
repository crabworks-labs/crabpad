# 原生渲染保真热修 + 打包/编译管线设计（2026-10-21）

> 触发：用户实测预览包（`target/dist-app/crabpad-vline`）四点反馈——
> ① 要 .exe 直接运行（不要 run.bat 心智负担）；② 页面黑色背景；③ 菜单弹窗不在最前端、
> 看不到菜单内容、页面极度卡顿；④ 页面位置错乱，距离 Chromium 渲染还很远。
> 本文 = 根因分析（逐条取证到代码行）+ 修复设计 + 打包/编译管线重设计 + M3.3/M3.4 内容。
> 基线：M3.2 收口态（392 单测 / 十八帧 `fails=0`，见 `2026-10-20-native-plan-v2.md` §6.5、台账 A.33）。
> 工作树：`.worktrees/gui-renderer`，分支 `gui/renderer-poc`。**Git 提交不做**。

---

## 0. 结论速览（TL;DR）

| # | 用户反馈 | 根因（已取证） | 修复批次 |
|---|---|---|---|
| ① | 要 .exe | exe 本身即单文件；痛点是**默认模式不是 --app-full**，必须靠 run.bat | P1 打包 |
| ② | 黑色背景 | 新架构缺省主题 `dark` ≠ 老产品缺省 `light`（`default_editor_settings` vs `ui/src/stores/settings.ts:151`） | P0 热修 |
| ③ | 菜单不可见+卡顿 | ~~骨架占位组件 + 锚点 DPI 双乘~~ → **实施后改判**：真实下拉被后续不透明带**层叠压顶**（§3.4-1）+ `remove` **子树泄漏**致每帧多算（§3.4-2）+ **帧调度无脏标记**（实测数据见 §4） | P0 热修（前两条已修，帧调度待做） |
| ④ | 位置错乱 | ②③的坐标/缺省问题 + 已知桩面（EditorHost/PreviewPane）+ 既有 CSS 近似（台账在案） | P0+P1 |

**一句话**：不是「渲染引擎不行」，而是四个**接线层缺陷**叠加——两个缺省值错位、一个坐标契约
不一致、一个调度缺失；它们全部躲在「shot 管线 dpi=1 + 骨架接层 + 无交互负载」的回归盲区里。
修复设计围绕「关掉盲区」展开（§7 验收矩阵）。

> **P0 落地后的更正（2026-10-21，详见 §3.4）**：「shot 管线 dpi=1」这条盲区前提**不成立**
> （本机 shot 窗口实际 dpi=2），坐标双乘推断同样被否证。真实盲区是另外两条：
> **断言读了未解析的原始树**、**像素取样跨面板不收进浮层子树**——外加两条真缺陷
> （正 z-index 不压顶、remove 子树泄漏）。§1/§3.1/§3.2/§5-A 已就地标注改判。

**第二批真机反馈（2026-10-21 同日，预览包复测）**

| # | 用户反馈 | 根因（已取证） | 状态 |
|---|---|---|---|
| ⑤ | 首屏底部有一条黑色带 | 建窗后系统把窗口从 2160x1331 纠正到 2160x1440，而 `resumed()` 在这段窗口里同步跑字体 + JS 孵化、**一次 present 都没有** → 长出来的 109px 从未被写过（DWM 合成出纯黑，与清屏色无关） | **已修**（§11，连拍 12 帧 0px 暗带） |
| ⑥ | 图标未实现，尤其状态栏 | 图标**画了但被盖掉**：`editor_rect_from` 视口兜底认了 `<header>`（整窗宽标题栏）→ 0 标签时宿主编辑器层横铺，侧栏/标签条图标与状态栏文字全被涂平 | **已修**（§12，出图目视 + 417 单测 + 26 帧 `fails=0`；图形通道残余见 §12.4） |

**第三批真机反馈（同日预览包复测）**

| # | 用户反馈 | 根因（已取证） | 状态 |
|---|---|---|---|
| ⑦ | 无边框、边界不可辨 | 无边框后只剩 DWM 阴影，而 `--border #e8e8ed` 贴 `--surface #ffffff` 只差 23 档 → 分隔线色被拿去当窗口边界用，天然没对比 | **已修**（§13.1，真机四边 2px 恒 `141,141,144`） |
| ⑧ | 点任意区域都开第一个菜单／「vue 没体现出优势」 | `clickable = 任意 on*` 让只挂 `@contextmenu` 的编辑区容器吞掉每次左键 + `tap(id)` 无参**全量派发**该节点 handler | **已修**（§13.2，按压族位掩码 + 单事件带坐标；`miss_editor=true title_mousedown=true`） |

**第四批真机反馈（同日，用户附截图复核）**

| # | 用户反馈 | 根因（已取证） | 状态 |
|---|---|---|---|
| ⑨ | 「图标还是未显示」（截图红框 = **任务栏按钮**） | ⑥ 收口过早：只修了「窗口内图形被盖掉」那一半。应用图标这一半是 V 线**工作树里没有 build.rs**（裁剪工作树：148 个 HEAD 跟踪文件不在盘上）⇒ cargo 不跑构建脚本 ⇒ exe **零资源表**（老架构靠 build.rs 编 `assets/crabpad.rc`），任务栏退回通用图标 | **已修**（§12.5，资源表探针 + 活体 `WM_GETICON` + 整屏真值三层对账） |
| ⑩ | 无用户反馈——⑨ 复核整屏真值时**自查发现**：状态栏整条被任务栏吃掉 | 建窗只给了尺寸没给位置 → Windows 按层叠放置，实测 `2160x1440@441,441`（底边 1881 > 工作区底边 1830）。老架构是「工作区内居中且不越界」，V 线漏了这段 | **已修**（§12.6，落位钳位 + 居中，整屏真值 `2160x1440@360,192`） |

**第五批真机反馈（2026-10-22，`/impeccable` 弹窗重设计请求）**

| # | 用户反馈 | 根因（已取证） | 状态 |
|---|---|---|---|
| ⑪ | 「弹窗背景太多层次了，太丑了」 | **不是设计问题**：产品 CSS 只声明一条 `box-shadow`，而渲染器把它近似成 4 层**实心**圆角矩形（扫描线实测：24px 等值平台 × 4、段间跳 5 级 = 同心台阶）；另有一条按 class 硬编码、绕开 DPI 缩放的 `.menu-popup` 手写光晕 | **已修**（§14，改渲染器出解析式模糊：一条阴影一个 quad；扫描线平台 24→7、跳变 5→1，并补像素闸门防复发） |

**第六批真机反馈（2026-10-22，查找弹窗 / 菜单 / 窗口按钮三连）**

| # | 用户反馈 | 根因（已取证） | 状态 |
|---|---|---|---|
| ⑫ | 文件搜索弹窗「效果还不行」 | 三处渲染契约缺口叠加：① CSS 复位串 `input[type='text']{border:0;background:transparent;…}` **从未命中**——DOM 键没发布 `type='text'`，内部 input 在圆角搜索框里又画出一层边框与底色；② 1px 边框被当作「填色矩形」画，透明底的「＋ 添加条件」胶囊被涂成整块灰条、有底色的元素再叠一圈暗边；③ `align-self` 只有两态，`flex-start` 被吞成 stretch，工具图标行高度/边缘全错 | **已修**（§15，三闸门：`tree.rs` 属性键 + 解析式边框环 + `align-self` 三态；`find_geometry PASS` + 出图目视） |
| ⑬ | 菜单鼠标移走后不关；建议悬浮显示、移走关闭 | 两端各缺一半：宿主 `refresh_hover` 只更新 `:hover` 样式，**从未把 `mouseenter/mouseleave` 派发给 JS**（`hoverSwitch` 写了却永远不触发）；`MenuBar` 也没有任何「移出菜单区」的收尾逻辑，只剩点击外部/Esc 两条关闭路径 | **已修**（§16 事件链；§18 补齐二级菜单——悬停标题即开、移入下拉/子菜单不收起、移出关闭，点击仍可开/收） |
| ⑭ | 三个窗口按钮的阴影/悬停底不在按钮中间 | 图标是 Unicode 字形 `– □ ✕`：文本引擎按**内容原点**落墨，flex 的 `justify-content:center` 只居中盒子、不居中字形墨迹；不同字面宽度/基线回退又让三枚符号大小不一——像素实测旧墨迹中心比按钮中心偏左 33.5–37.5 物理 px（≈17–19 逻辑 px） | **已修**（§17，改内联 SVG 矢量图标 + `svg{16×16;flex-shrink:0}`；偏左 33.5–37.5px → 三钮均 −0.5px） |

**第六批追补（2026-10-22，菜单二级不可达）**

| # | 用户反馈 | 根因（已取证） | 状态 |
|---|---|---|---|
| ⑮ | 悬停标题不展开菜单；点击打开的菜单指针一移走就关闭，二级菜单无法选择 | hover 命中读了**未解析的 live 树**（CSS `z-index`/`display` 不在其中），下拉越出 nav 矩形即 miss → nav 收到 `mouseleave`；叠加 `.submenu` 的 `left: calc(100% - 4px)` 内缩百分比未被求值落成 `left:auto`，子菜单整个压在父下拉下面 | **已修**（§18，`chrome_hit_tree` 缓存解析副本 + `hoverOpen` 悬停即开 + CSS `left:100%; margin-left:-4px`；`menu_sub PASS`） |

**第十批（2026-10-22，收尾「剩余未修」）**：M3.4 容器滚动（设置弹窗可滚到底）+
DWM 圆角 + 失焦描边 + SVG `fill` + §11.6/§12.4 账目澄清，见 §21；`<img>` 纹理仍按
约定阻塞（需新增图像解码 crate）。

---

## 1. 取证方法（为什么这些问题十八帧回归全绿）

本轮全部结论来自代码逐行核对 + 一次**带环境变量门控的帧耗时探针实测**（探针已按
AGENTS.md 收尾删除，取证数字保留在本文）。必须先说清盲区，否则修复无法验收：

- **shot 管线的 dpi = 1**：shot 窗口 `scale_factor() = 1.0`（`appshell.rs:5036` 走系统值），
  而坐标双乘 bug 只在 dpi ≠ 1 时显形（§3.2）——**十八帧全 PASS 与「真机菜单不可见」可以同时成立**。
  > **实施期更正（P0 落地时实测）**：本前提**不成立**——本机 shot 窗口 `scale_factor()`
  > 实际返回 **2.0**（出图 2160×1440 物理）。所以「十八帧全绿」并非 dpi 盲区所致，
  > 真正的盲区是后两条 + §3.4 新收的两条（断言读未解析树、remove 子树泄漏）。
  > `CRABPAD_FORCE_DPI` 三档基建照建（它是后续一切几何验收的前置），结论按 §3.4 重述。
- **shot 管线的接层组件是骨架期产物**：menu/picker/dialog 的 overlay 一律从
  `app_bundle_path()`（占位三件套）装载（`appshell.rs:1784/1854/1876/1890/1900`），
  与 chrome 档位（--app-full）**无关**——shot 验的是骨架接层的几何，不是真实菜单内容。
- **shot 无交互负载**：无鼠标移动洪泛、无 hover 链抖动，帧调度问题（§4）不显形。

---

## 2. 问题②：黑色背景 —— 缺省主题与老产品不一致

**根因（已核实）**：

- 老产品（权威 UI 定义）：`ui/src/stores/settings.ts:151` → `theme: 'light'`。
- 新架构宿主：`src/appshell.rs:110` `default_editor_settings()` → `"theme": "dark"`。
- 预览包带 `Data\portable.marker` = 全新数据根 → 走宿主缺省 → **首次启动即暗色**。
  渲染链路本身没问题（shot 三主题帧各自像素断言全过），纯粹是**缺省值错位**。

**修复设计（P0，改动一行 + 一处对账）**：

1. `default_editor_settings()` 的 `"theme"` 改 `"light"`。
2. 语义对账：宿主 `theme_kind()` 的 `_` 兜底臂目前也是 `Dark`（`appshell.rs:1296`），
   改为 `Light`——非法/缺失值回退到与缺省一致，不再出现「设置丢了变暗色」。
3. 回归：单测锁 `default_editor_settings()["theme"] == "light"`；shot 基线帧
   （`app-base`）补一条像素断言（titlebar 底色 = 亮色系），防回退。
4. 明确不做：不给老用户做「暗→亮」迁移（老产品数据里已显式存了主题值，按需读取，无迁移问题）。

---

## 3. 问题③a：菜单/弹窗接层 —— 骨架期产物冒充真实菜单

**根因（已核实，三处叠加）**：

### 3.1 菜单数据是 Rust 硬编码的三菜单

`src/appshell.rs:847` `menu_items(idx)`：只定义了 文件(0)/编辑(1)/其它→关于(兜底臂)。
真实 App.vue 的 MenuBar 有 **6 个菜单**（文件/编辑/视图/运行/工具/help，shot `text_dump`
实证六项齐全）。live 点击第 4~6 个菜单标题 → `open_menu(3..5)` → 全部落到兜底臂 →
**弹出的是单行「关于 CrabPad」**——这正是「看不到菜单内容」的直接来源之一。
此外接层组件本体（`AppMenu`，`app-entry.js:360`）是 App 骨架期手写件，样式与真实产品菜单
（`ui/src/components/MenuBar.vue` 下拉）**不是同一实现**。

### 3.2 接层锚点坐标 DPI 契约双乘（picker/menu/dialog 同病）

- 宿主侧：`open_menu` 的锚点取自 `VLayout::build(&tree, w, h)` 的 rect——**物理像素**
  （style 已 `scale_all(dpi)`，`appshell.rs:1773-1781`）；picker 同路径（`appshell.rs:1828`）。
- JS 侧：`AppMenu` 用 `padding: (props.y)+'px' 0 0 '+(props.x)+'px'`（`app-entry.js:382`）
  把 x/y 当**逻辑 px**，之后整树 resolve 再经 `scale_all(dpi)` 乘一次 → **物理位置 = 锚点 × dpi**。
- dpi=1 时完全正确（shot 全绿的原因）；用户机器 dpi≈1.25~1.5 时，菜单被推到右下
  （1080 宽窗口里 x≈160 逻辑 px 的「文件」菜单，dpi=1.5 时物理偏移 240px，已压到面板外）
  →「弹窗不在最前端/看不到内容」。picker 的 M3.2 修复只补了**顶层 scale（尺寸）**，
  坐标同病未修；**dialog 连顶层 scale 都没有**（`appshell.rs:1875/1889/1899` 只有 `{"kind":…}`）
  → dpi≠1 时确认框整体缩小 1/dpi。
  > **实施期否证**：「双乘」推断**不成立**。`Tree::resolve_node` 里 `style.scale_all(scale)`
  > 发生在**内联样式 apply 之前**（`tree.rs:449` vs `:469`），故 JS 侧写进 `style` 的
  > `padding: x px` 内联值**不会**被二次放大——宿主直传布局 rect（物理 px）+ 顶层
  > `scale` 供尺寸类自乘，才是与实现一致的契约。真机菜单位移另有因（§3.4-1/§3.4-2）。
  > **dialog 缺顶层 scale 这一条成立**，已按 §3.3-2 补齐并由 dpi 三档 shot 锁死。

### 3.3 修复设计（P0）

1. **坐标契约统一为逻辑 px（单方修法，改动最小）**：宿主在 `open_menu/open_picker` 把
   锚点除以 dpi 后入 props（`x = r.x / dpi`），JS 侧 `padding` 语义不变。
   契约注释钉死：**「overlay props 中的一切几何 = 逻辑 px；尺寸由顶层 scale 表达」**。
2. **dialog 补顶层 scale**：`{"kind":…, "scale": dpi}`，与 picker 同口径。
3. **菜单数据真相移到 JS**（对齐 M3.2 selectInfo 的成功模式，不再 Rust 硬编码）：
   - JS 侧 `menuInfo{index}`：从真实 stores（菜单定义本来就在前端）返回
     `{title, items:[{label, action, shortcut, sep, disabled}]}`；M3.1 已注入的
     `:disabled`/`:not(:disabled)` 链路直接复用。
   - `menu_items(idx)` 删除（骨架期权宜）；`open_menu` 改为先 `menuInfo` 取表、空表拒绝开层。
   - 真实 App.vue 是否有现成菜单模型以**取证为准**：若 `MenuBar.vue` 的菜单表在组件内，
     则在 entry 侧把它提为可查询的 store 状态（前端改动需遵守 D4=(a) 边界——只提为
     「查询出口」，不改渲染结构）。
4. **overlay 组件来源升级（P1，本期可后移）**：接层组件继续用骨架 AppMenu/AppDialog 渲染
   「JS 返回的菜单数据」；真实 MenuBar 下拉组件的样式对齐列入保真批次（§5）。

**验收**：dpi=1.25/1.5/2 三档 shot（新增 `CRABPAD_FORCE_DPI` 环境变量门控 shot 窗口
scale_factor，**这是关掉 §1 盲区的关键基建**）断言：菜单面板 rect 左上角 ≈ 锚点 × dpi ±2px；
6 个菜单各自弹出且首项 label 与 `menuInfo` 一致；dialog 尺寸 = 逻辑尺寸 × dpi。

### 3.4 P0 实施结果与真实根因（2026-10-21 落地，替换 §3.1/§3.2 的推断）

三档 dpi × 24 帧全 PASS 之后回看，「菜单弹窗不在最前端 / 看不到菜单内容」在
`--app-full` 下的**真实根因是两条，都不在 §3.1/§3.2 的假设里**：

1. **跨子树层叠缺失（渲染真 bug，用户可见症状的直接来源）**。`.dropdown` 是
   `menubar` 子树里的 `position:absolute; z-index:60`，但 `paint::walk` 原先按文档序
   压 quad——**其后的 `tab-bar`/`editor-area`/`status-bar` 三条不透明带把整块面板盖掉**
   （面板确实画了，只是被压在下面）。修复 = walk 时把**正 z-index 子树**摘进 `raised`
   列表、批末按 `(z, seq)` 重走压顶，`Painted.raised_from` 标记提升层起点；
   合成侧新增 `compose_layers(chrome_base, chrome_floats, overlay, …)` 四层序
   （底带 → 骨架 overlay → 浮层），并补回归单测 `compose_layers_order_mapping`。
   实证帧：`app-menu-real-1`（编辑菜单 11 行完整压在标签栏/编辑区之上）。
2. **`Op::Remove` 只回收根、子树成僵尸（性能 + 断言双病灶）**。JS 侧 `remove(el)` 只推
   一条 `r<id>`（Vue 卸载 `v-if` 分支不逐个报子孙），宿主原先仅把根槽位置 None，
   子孙槽位永久存活：真机 AppFull 连点 6 个菜单后 `.menu-item` 存活数 **11 → 46**，
   每帧 resolve/layout 多走死节点、`node_ids_with_class`/`find_by_text` 命中无 rect
   的僵尸（像素断言因此恒假）。修复 = `Tree` 增 `pending_sweep`，`Remove` 只摘父引用并
   登记整棵子树，`replay` 批末 `sweep_detached()` 按**从根可达性**回收——
   两头都对：卸载分支被清，Vue keyed move（同批 `remove`+`insert`）子树整体存活
   （`renderer-ops.js` 头部注释记录过的「隐身」坑，回归单测
   `move_within_batch_keeps_subtree_alive`）。

**验收基建的两条教训（比修复本身更值得留档）**：

- **断言必须读「绘制同源」的解析副本**。`compose()` 画的是 `chrome.tree().clone()` 经
  `resolve_native_styles_scaled_vars_state(...)` 的**副本**；原始树节点的 `Style` 只有
  内联样式，规则表给的 `z-index`/`position`/`background` 在原始树里全是 None。首版
  `shot_menu_real_defect` 因此六帧全 FAIL 于「下拉底色没进绘制序」——不是没渲染，
  是**断言看错了对象**。新增 `AppShell::chrome_frame_tree()`（与 compose 同一 resolve
  入参）作为唯一合法取值口，几何仍用当帧 `chrome_layout`。
- **像素判据要收进面板子树**。`.menu-item` 在全树里有 40+ 个（设置面板/对话框也有），
  「首个 .menu-item 有无文字笔画」跨面板取样必然假失败。新增
  `subtree_first_with_class(tree, dropdown_id, "menu-item")` 深度优先取**打开的那块面板内**
  的首项，断言范围与症状范围对齐。

**§3.3 各项落地情况**：
- 3.3-1/2（坐标契约改逻辑 px / dialog 补 scale）：**3.3-1 撤销**（前提被否证，
  契约改为钉死「宿主传物理 px + 顶层 scale 表达尺寸」，注释已写进 `open_menu`/`open_picker`）；
  3.3-2 已做。
- 3.3-3（menuInfo 上 JS）：**未做，且不需要**——AppFull 的真实菜单表本就在
  `MenuBar.vue` 的 DOM 里，shot 直接真实点击（`tap_menu_title`）驱动，无需 Rust 侧复制
  六菜单表；改为**对账单测** `menu_model_matches_frontend_source`（Rust 侧仅存一份
  「六标题 + 各自首项」期望表，与前端源码逐项比对，防双份漂移）。骨架档的
  `menu_items()` 三菜单保留为 `--chrome-real` 权宜，不再充当验收对象。
- 3.3-4（接层组件样式对齐）：AppFull 路径天然满足（真实组件），骨架档偏差如实登记在 §5-B4。

---

## 4. 问题③b：极度卡顿 —— 帧调度无脏标记（含实测数据）

**实测**（临时门控探针，已删除；隔离便携目录、--app-full、零输入 9 秒、1080×720@dpi1）：

- 80 帧：min 3.2ms / **p50 5.2ms / p90 8.5ms** / max 732ms（max = 首帧，字体装载+首布局）。
- 帧来源 = `resumed()` 里**每 100ms 无条件 `request_redraw` 的后台线程**
  （`appshell.rs:5067-5073`，为 caret 闪烁服务）。

**机制分析（为什么用户机器上「极度卡顿」而探针只有 5-8ms）**：

1. **无脏标记**：每帧都是 clone 树 + 673 条 CSS 解析 + taffy 全量布局 + cosmic 全文 shaping
   + 全场景 wgpu 上传。没有任何「本帧与上帧相同则跳过」的短路。
2. **成本随像素数线性增长**：compose 的 layout/paint/upload 都吃满窗口像素。探针是
   1080×720@1.0（0.78MP）；用户 125%/150% 缩放下常见 2~5MP → 单帧成本 ×3~×6，
   再叠加事件驱动重绘，轻松跌破 20fps。
3. **事件即全量 compose**：`CursorMoved` hover 变化、`Pressed` 深命中（clone+resolve+build，
   `appshell.rs:5387-5440`）都各自触发完整 compose；鼠标移动洪泛时重绘排队叠加。
4. **blink 线程与输入竞争**：100ms 无条件重绘不看 caret 是否可见/焦点是否在编辑区。

**修复设计（P0）**：

1. **脏帧调度器**（核心，纯 Rust 状态机）：
   - `frame_dirty: DirtyFlags`（CHROME_TREE｜EDITOR｜OVERLAY｜POINTER｜BLINK 位集）。
   - compose 前置短路：dirty == 0 直接 return；按位**增量合成**（POINTER 脏只重解析 CSS
     状态标记 + 重 paint chrome，不动树结构；CHROME_TREE 脏才走完整重排）。
   - 首版允许「位集存在即全量 compose」但**跳过空转帧**——先把 10Hz 空转杀掉（收益立现），
     增量合成作为后续优化位。
2. **blink 门控**：caret 仅在「编辑区有焦点 tab 且窗口前台」时计脏；无光标场景 blink 线程
   直接 sleep（条件变量唤醒），消灭空转 10Hz。
3. **指针移动合并**：`CursorMoved` 只更新 `mouse[]` + 记 POINTER 脏；hover 深命中用
   **上一帧缓存的 chrome_layout**（`refresh_hover` 已是此形态，`appshell.rs:4618`，保留），
   帧末统一结算。Pressed 的 clone+resolve 深命中保留（低频），但 hover 路径不得再触发 compose
   排队——一帧最多一次 compose（winit `about_to_wait` 收口处执行）。
4. **后续优化位（P2，不进本期）**：damage-rect 局部上传、glyph 增量 shaping、
   chrome 树结构缓存（去 clone）。

**验收**：零输入 30s 采样 compose 次数从 ~300 降至 ≤5；光标可见时 blink 周期 500ms 两相；
dpi=2 的 4K  shot 帧出图时间入帧记录（`pick-frame` 等真值行补耗时列，预算 ≤33ms）。

### 4.1 P0 落地结果（2026-10-21 实测，同一 debug 构建）

实现落在 [`src/appshell.rs`](../../src/appshell.rs)：`FrameScheduler{dirty, blink_due,
composed, skipped}`（`appshell.rs:1004`）+ `BlinkTicker`/`blink_loop`（`:976`、`:1040`）+
`RedrawRequested` 首部空转闸（`blink_due` 消费后 `!sched.take_frame()` 即 return，
`:5576`——不 clone、不 resolve、不上传）。三条设计项的达成度如实分级：

| 设计项 | 状态 | 说明 |
|---|---|---|
| 1 脏帧调度器 | **首版口径达成** | 位集（DirtyFlags 四路）未做，按 §4 首版许可「脏即全量 compose，但杀空转帧」落地；`request_redraw()` 是状态变化上屏唯一入口（`:4839`） |
| 2 blink 门控 | **达成** | `blink_gate(shot, window_focused, editor_focus, has_tab)`（`:970`）；关闭态线程**阻塞在 `recv()`**，零轮询零唤醒；开启态只在 500ms 相位翻转时置位 |
| 3 指针移动合并 | **既有形态保留** | `CursorMoved` 仅当 `refresh_hover`/拖选/拖动滚动条返回 changed 才 `request_redraw`（`:5486-5527`），hover 用上一帧缓存布局——与 §4-3 要求一致，无需改动 |
| 4 增量合成 / damage-rect | **未做** | 留 P2 优化位，与 §4-4 排期一致 |

**实测数字**（debug 构建 + `CRABPAD_DATA_ROOT=target\idle-sandbox` 隔离 +
`CRABPAD_DIAG_FRAMES=1` 门控仪表，退出时打印；脚本 `target/idle-frames.ps1`、
`target/blink-frames.ps1`）：

- **零输入 30s**（不点不敲）：`frames: composed=1 skipped=0 editor_focus=false window_focused=true blink=false`
  ——验收口径「≤5 帧」达成（旧实现同条件 ≈300 帧）。注：首次冷数据根启动会多出会话恢复/
  插件扫描的一次性成本（曾测 `composed=59`），预热沙箱后为 1 帧。
- **光标在场（blink 链端到端）**：`CRABPAD_DIAG_BLINK=1` 门控探针在 `resumed()` 里等价
  「刚点进编辑区」（强制 `editor_focus` + 越过前台判定），使 blink 线程成为**唯一帧源**：
  25s 窗口 → `composed=50`、15s 窗口 → `composed=28` ⇒ **斜率 2.0 帧/秒**，与
  「500ms 两相」严格吻合（旧实现同一条件恒为 10 帧/秒）。
  `window_focused` 真值在两轮里分别是 false/true（取决于测试窗口是否抢到前台），而
  `blink=true` 恒成立 ⇒ 门控与线程→置位→唤醒→合成整链均已在真机走通；焦点迁移本身由
  单测 `blink_gate_requires_foreground_editor_focus` 覆盖（PostMessage 合成点击经实测
  **不能**可靠落进编辑区，故改用门控探针而非鼠标注入，避免 `SendInput` 抢前台误点用户窗口）。

---

## 5. 问题④：页面位置错乱 —— 分级清单（不虚报）

把「离 Chromium 远」拆成**已验证缺陷**与**已知近似**两级，前者入 P0/P1 修，后者入编译器缺口表：

**A. 已验证缺陷（本轮新收，随 P0 修）**
- A1 接层锚点 DPI 双乘（§3.2）——下拉/弹窗全部位移。
  > **P0 改判**：前提被实测否证（内联样式不过 `scale_all`），撤销。位移真实成因见
  > §3.4-1（层叠压顶）与 A4（僵尸节点污染命中/断言）。
- A2 dialog 缺顶层 scale（§3.2）——弹窗尺寸错。→ **成立，已修**（dpi 三档
  `dialog_scale` 帧断言 卡片 = 400×124 逻辑 × dpi：1.25→500×155 / 1.5→600×186 / 2→800×248）。
- A3 默认主题错位（§2）——整体观感「黑」。→ **已修**（缺省 + `theme_kind()` 兜底臂双改
  light，`app-base` 帧亮色系像素断言入回归）。
- **A4（P0 新收）正 z-index 子树不压顶**——真实菜单下拉被后续不透明带盖掉（§3.4-1）。已修。
- **A5（P0 新收）`remove` 子树泄漏**——僵尸节点致每帧多算、命中/断言取到无 rect 节点
  （§3.4-2，与「极度卡顿」同源）。已修（批末可达性回收）。
- **A6（P1 待修）`editor_rect_from` 忽略工作区侧栏**——编辑器层按整窗宽起算，与 240 逻辑 px
  侧栏重叠（`app-menu-real-*` 帧可见行号压在目录树上）。属 §5 保真批次，不入 P0 验收。
  > **后续已修（热修 §12.2，收口复核 2026-10-22）**：`editor_rect_from` 现取
  > `.tabbar-row` 矩形作左/宽、`.editor-stack` 顶作上缘，且兜底清单里绝不含 `header`；
  > 标签条未布局（宽 0）时直接返回 `None`（调用方据此不画编辑器层）。台账保留原文
  > 以示改判过程，「待修」状态作废。

**B. 既有已知近似/缺口（台账在案，本期不修只登记）**
- B1 `EditorHost`/`PreviewPane` 是桩——编辑区只有纯文本行+gutter，没有 Monaco 式
  编辑区 chrome（行号以外的一切）；这是「离 Chromium 远」的**最大单项**（设计路线见
  `2026-09-26-editor-kernel-roadmap-design.md`，E3）。
- B2 CSS 能力面：无 grid / inline / float；`position:fixed` 按 absolute 近似；层叠
  z-index 近似只在解析时生效（M3.1 已知边界）；单选测量约束（M3.2 已修一族）。
- B3 无容器滚动（M3.4，§8）；input/textarea 不可打字（M3.3，§8）。
  > **两项均已落地**：M3.3 键盘/IME（§8 + 第八批查找弹窗）、M3.4 容器滚动三层契约
  > （§21.1，设置弹窗可滚到内容底）。此行只作历史缺口登记。
- B4 菜单接层组件是骨架样式（§3.3-4）。

**C. 保真度量设计（关掉「感觉不对」无法验收的口子）**
- 建立**组件级对照帧**：对设置面板/查找面板/菜单/对话框各出「Chromium 参考图 vs 本渲染
  同状态截图」，差异以 rect 集合（而非像素）对账，容差逐组件标定。首期先做设置面板 1 个
  组件打通流程（收益：今后每个保真批次都有量化判据）。

---

## 6. 打包与安装器设计（回应「打包为 .exe + 资源外置」）

**原则（用户已拍板的方向）**：静态资源与其他依赖**放在 exe 同文件夹**，不必全编译进 exe。
单文件 exe 仍保留（它就是 exe 本体），但它**默认加载同目录资产**。

### 6.1 运行入口

- `crabpad.exe` **默认 = --app-full**（真实整壳）；显式 `--app`（骨架回归）/
  `--chrome-real`（中间态对照）保留。`run.bat` 从包里删除（双击 exe 即用）。
- 资产解析序（已有，保持不变）：exe 同目录 → 编译期 manifest 目录兜底
  （`appshell.rs:793-829` 三候选）。**新增第 0 候选：环境变量 `CRABPAD_BUNDLE_DIR`**
  （安装器装到 Program Files 后便于开发对照，不给攻击面——仅本进程读）。

### 6.2 目录布局（安装后）

```
<InstallDir>\
  crabpad.exe
  app-full-bundle.cjs   # 真实整壳（默认 chrome）
  chrome-bundle.cjs     # 对照档（可选装）
  app-bundle.cjs        # 骨架回归档（可选装）
  assets.manifest.json  # 资产清单：每文件 {path, sha256, size, buildId}
  lang\*.monarch.json   # 16 语言
  fonts\                # Noto Sans SC 子集 + OFL
  Data\                 # 便携模式才有（安装版不写 marker → %APPDATA%\CrabPadVline，
                        #   独立根，理由见 §6.5）
```

### 6.3 安装器（Inno Setup，复用老仓 `tools/crabpad.iss` 模式）

- `tools/build-installer-vline.ps1`：cargo build → `node tools/build-ui.cjs`（重建三 bundle）
  → `tools/package-app.ps1`（产物如上）→ ISCC 打 `crabpad-vline-setup.exe`
  （应用名带「预览」后缀与老版共存；可选桌面快捷方式/文件关联，默认不关联）。
- **资产对账**：`assets.manifest.json` 由 package-app.ps1 生成；exe 启动时
  （仅 release、非 --dev 类档位）校验 manifest 存在性与当前 bundle 的 sha256，
  不符给一次性可理解错误（「资产与程序版本不匹配，请重新安装」），**不静默加载错位资产**
  （错位 bundle 的故障模式是 JS 级静默错乱，排查成本极高——花一次哈希校验换掉它）。
  - **2026-10-22 收口（生成端同源）**：清单不再由 package-app.ps1 用 `Get-FileHash`
    逐文件算、再手写 JSON 拼接，而是 `package-app.ps1` 调**刚组好的包内 exe**
    （`crabpad.exe --write-manifest <dir> --build-id <id> --generated-at <stamp>`，
    实现见 `asset_manifest::write_manifest`）。理由：判定端一直是 `sha256_hex`，
    生成端却是 PowerShell 的第二套实现——两套实现「相不相符」取决于机器上的
    PowerShell 版本，而 §6.3 要拦的正是这类错位。遍历/排序/跳过清单自身一并进 Rust
    （单测 `write_manifest_round_trips_through_the_verifier`：生成→`verify_bundle`
    放行→篡改→拦下，含非 ASCII 文件名）。
    **附带踩坑**：exe 是 `windows_subsystem = "windows"`，PowerShell 里 `& exe` **不等
    待退出**，`$LASTEXITCODE` 恒为 `$null` ⇒ 门控假报失败而清单其实已写出；
    改 `Start-Process -Wait -PassThru` 取 `.ExitCode`。
- 版本号三处同步沿用老约定（iss / rc / 安装脚本产物名）。

### 6.4 编译管线（「新的编译程序」——两段式，替换现在的手工串联）

```
ui/ (Vue SFC 权威源)
  │  ① tools/build-ui.cjs        # 前端侧：SFC 编译 + pinia/stores 打包 → 三档 bundle（已有，增强）
  │     增强点：产出 assets.manifest.json（sha256）；bundle 内嵌 buildId 常量
  ▼
tools/vue-nativec/compile-styles.mjs   # ② CSS → native-styles.tbl（已有，缺口表入 §7）
  ▼
cargo build --release          # ③ Rust（tbl 经 include 进 exe；fonts/lang 不入 exe）
  ▼
tools/package-app.ps1          # ④ 组包（外置资产 + manifest + 便携 Data）
  ▼
tools/build-installer-vline.ps1 # ⑤ ISCC → setup.exe
```

- ①②③ 的现状已满足「资源外置」，**真正的新增**是 ④ 的 manifest 与 ⑤ 的安装器，
  以及把现在「人记着的步骤」固化成一条 `tools/build-all.ps1 -Installer`。
- **不放进 exe 的东西**：bundle/fonts/lang（外置）；**仍内嵌的**：native-styles.tbl
  （生成物、与代码同版本演进，内嵌免漂移）与内嵌字体兜底表——这是有意取舍，不是疏漏。

### 6.5 实施结果与验收（2026-10-21 落地）

**与本文原稿的三处有意偏差**（落地时按现场证据改判，其余照原稿执行）：

| 原稿 | 落地 | 为什么 |
|---|---|---|
| §6.3「仅 release、非 --dev 类档位才校验」 | 「当前 bundle **同目录有清单才校验**」（`asset_manifest::verify_bundle`） | 档位（`--app`/`--app-full`/`--shot`/`--dev-ui`）与「资产是否来自安装包」不是一回事：源码树没有清单 → 天然跳过，开发链路零负担；打包目录里**任何**档位都要对账。省掉一组「release 且非 dev」条件分支，也就没有把它写错的余地 |
| §6.3「版本号三处同步（iss / rc / 产物名）」 | 单一来源 = `Cargo.toml` 的 `version`，经 `/DMyAppVersion` 传 ISCC | V 线 exe 资源里没有 VERSIONINFO 要抄，老仓「三处手抄」的约定在这里没有消费方（`crabpad-vline.iss` 头注留痕） |
| §6.2「安装版 → `%APPDATA%\CrabPad`（与老版同源）」 | 非便携根独立为 **`%APPDATA%\CrabPadVline`**（`appstore::APPDATA_FOLDER`，四处拼接同源一个常量） | 老版与 V 线用的是**同一组文件名** `settings.json` / `session.json`（`src/appstore.rs:107` vs 老仓 `src/settings.rs:169`）。装完第一次启动就覆盖用户在用老版的设置与会话快照，还会让老版弹假「崩溃恢复」横幅——这是用户数据面的破坏性副作用，不是「对比便利」能对冲的。要在老版数据上对照，把老版 `settings.json` 拷进 `CrabPadVline\`（用户 2026-10-21 拍板独立根） |

**结构改动（验收现场逼出来的，原稿没写）**：bundle 解析 + 资产对账从 `resumed()` 的
建窗**之后**提到**之前**（`src/appshell.rs:5328-5345`，三档 chrome 的 `match` 随之收敛成
「先选 bundle、后一次建场景」）。原本错位资产的现场是「先给用户一个空白窗，再弹拒绝框」
——空白窗本身就是用户不该看到的半成品，且此时渲染层/字体缓存都已孵化。

**产物**：

- 一键管线 `tools/build-all.ps1`（`-Installer` 追打安装包；`-Test` 在 release 前插单测；
  `-SkipUi` / `-SkipStyles` / `-SkipPackage` 复跑单步）。串行执行、任一步非零即中止
  ——半套产物比没有产物更危险（清单与 exe 不同代 = 启动被 §6.3 拦下）。
- 可运行目录包 `target/dist-app/crabpad-vline/`（32.2 MB，`assets.manifest.json` 24 条）
  ——**双击 `crabpad.exe` 即真实整壳**，`run.bat` 已删；包内带 `Data\portable.marker`，
  整包自包含，拷走/删掉都不留 residue。
- 安装包 `target/installer/CrabPad-VLine-Setup-0.1.0.exe`（13.7 MB，Inno Setup 6，
  独立 AppId/AppName/DefaultDirName，与老版并排共存互不干扰）。

**§6 验收（`target/pkg-smoke.ps1`，七档真机 GUI 进程 + 窗口枚举 + 磁盘哈希对账，11 断言全绿）**：

| Case | 断言 | 结果 |
|---|---|---|
| A | 零参双击启动 = 真实整壳窗口 | PASS（标题 `CrabPad` → `未命名 — CrabPad`，即标签态已接通） |
| B | 只改 `app-full-bundle.cjs` → 启动被拦 | PASS：**不出现任何应用窗口**，只弹「缺省资产」对话框，正文 `资产与程序版本不匹配：app-full-bundle.cjs 字节数与清单不符（清单 441229，实际 441242）。…请用安装包整套覆盖安装目录`，关框后 exit=2 |
| C | 篡改目录 + `CRABPAD_BUNDLE_DIR` 指好副本 → 正常启动 | PASS（第 0 候选生效，且对账的是它**实际解析到**的那份） |
| D | 同一篡改目录 `--app` → 正常启动 | PASS（只对当前加载的 bundle 对账，不牵连旁档） |
| E | 删掉 `assets.manifest.json` → 正常启动 | PASS（清单缺席 = 源码树/开发布局，跳过校验） |
| F | 随包 marker + **无任何环境变量** → 数据全留包内 | PASS（`Data\settings.json` 在场，`%APPDATA%\CrabPadVline` **未被创建**） |
| G | 剥掉 marker 模拟安装版 → 只写独立根 | PASS（`%APPDATA%\CrabPadVline\settings.json` 落盘；用户真实 `%APPDATA%\CrabPad\settings.json` 与 `session.json` 的 sha256 前后**逐字节不变**） |

B 与 D **配对**才是「零参 == `--app-full`」的判据：若零参走骨架档，篡改 app-full 拦不住它。
A–E 逐 case 设 `CRABPAD_DATA_ROOT` 沙箱；F/G 反过来**清掉**该变量，让程序自己判根
——「打开一个文件」是最省事的确定性落盘触发器（记最近文件 → `store.persist()` → `settings.json`）。
G 自建的 `CrabPadVline` 目录收尾删除，机器状态复原（脚本末行 `cleanup:` 留痕）；
卸载器 `[UninstallDelete]` 仍清 `{app}\Data`。

单测 412 全绿（本批新增：纯 Rust sha256 3 条 + 资产对账 6 条），release 构建 0 warning。

**打包脚本三坑（本批收缴，写脚本前先想这三条）**：

1. PS 5.1 读**无 BOM** 的 UTF-8 `.ps1` 按 GBK 解码 → 含中文注释的脚本直接语法崩；
   仓库约定 = 带 BOM（与主仓 `tools/build-installer.ps1` 同口径）。
2. `-f` 走 .NET 复合格式，字面 `{` / `}` 必须写成 `{{` / `}}`，否则「用于格式化字符串
   的格式无效」——手写 JSON 行必踩。
3. `Join-Path $PSScriptRoot '..\target\…'` 这类**带 `..\` 的未归一路径**拿去切相对路径
   会集体错位：`Get-ChildItem` 的 `FullName` 是归一的，未归一的前缀多出 9 个字符
   （正好是 `\tools\..`），于是清单里全是 `"xe"` / `"ndle.cjs"` 这种残尾。生成清单前先
   `[System.IO.Path]::GetFullPath()`。这条只有真机对账能暴露——exe 侧「查不到条目」与
   「条目错位」在单测里都是合法形状。

---

## 7. 编译器缺口表（vue-nativec 阶段 B 输入，呼应 M5）

由 §5-B 与保真对账**实测**驱动排序（不是拍脑袋）：每个缺口登记「触发组件 + 视觉症状 +
最小复现选择器」。已登记首批（按预期收益排）：

| 优先级 | CSS 能力 | 触发面（预估） | 症状 |
|---|---|---|---|
| 1 | 容器滚动联动（M3.4） | 设置面板长内容/查找结果/目录树 | 内容裁掉、无法下翻 |
| 2 | input/textarea 值与键盘（M3.3） | 查找输入框/设置输入项 | 不能打字 |
| 3 | inline 布局 | 状态栏混排图标+文字、按钮内图标+文字 | 强制 flex 后换行/间距错 |
| 4 | `:focus-visible` + 焦点环 | 全部可聚焦控件 | 键盘用户无焦点指示 |
| 5 | grid（如启用） | 设置面板分组区 | 目前按 flex 近似 |

---

## 8. M3.3 与 M3.4 设计内容（按用户要求写入）

### 8.1 M3.3 input/textarea 键盘与 IME

- **焦点**：M3.1 已建 `focus`（点击表单控件置焦）；补 **Tab 焦点序**
  （DOM 序遍历 focusable：`input/select/textarea/button/a[href]`，`Shift+Tab` 逆序，
  与 M3.1 注入的 `:focus`/`:focus-within` 直接复用）与 **`:focus-visible` 标记**
  （最近一次焦点变更来自键盘才注入，鼠标点击不注入）。
- **键盘路由**：`ReceivedCharacter`/`KeyboardInput` 在 `focus ∈ {input,textarea}` 时
  优先路由到控件（不回放给编辑器 caret）；`Backspace/Delete/方向键/Home/End/Ctrl+A/C/C/V/X/Z`
  按控件语义处理（选区暂为整词级简化，文档如实标注）。
- **IME**：宿主已有 `crates/crabpad-runtime/src/ime.rs`（旧架构 IME 组合链路，README 标过「中文 IME 内联组合」），
  复用到控件焦点：组合串经 overlay 候选窗绘制（沿用现有候选窗基建），提交后写入。
- **值同步（select 同模式）**：JS 侧 take 前推 `__value` prop（input/textarea 的
  `el.value` 真相在 JS），布局测量用占位最宽预估（textarea 固定 rows），宿主绘制同 select
  单行管线；`__placeholder` 在 `__value` 为空时以占位色绘制。
- **回写**：宿主按键/IME 提交 → JS `inputCommit{id,text}` → 置 `el.value` + 合成
  `input`（v-model 叫醒，与 `selectPick` 完全同构）。
- **验收**：shot 新帧 `type-frame`（脚本驱动按键序列 → input 值变化 + placeholder 切换 +
  Tab 移焦焦点环在场）；`CRABPAD_FORCE_DPI=2` 下 IME 候选窗位置 = 光标逻辑位置 × dpi。

### 8.2 M3.4 容器滚动

- **模型**：`overflow:auto/scroll` 容器在 layout 期记 `content_h` 与视口高，差 > 0 即
  「可滚」；`scroll_y` 存 `Tree` 节点状态（非 CSS 属性，不参与 resolve——与 §4 脏标记的
  POINTER 位正交）。
- **事件**：`MouseWheel` 按 `hit_test_deep` 命中链**自内向外**找第一个可滚容器
  （与浏览器冒泡语义一致；chrome 区与编辑区 thumb 拖拽复用现有
  `scroll_from_pointer`），delta 折算 `scroll_y` 并钳位；Shift+滚轮 = 横向（预留位）。
- **渲染**：容器子树 paint 前按 `scroll_y` 平移（scissor 裁剪 M1/A3.3 已有）；
  **滚动条**为本期显式交付：右缘 6px 逻辑宽轨道 + thumb（比例 = 视口/内容），
  主题变量取色，hover 不放大（保真批次再抠）。
- **边界**：嵌套滚动容器按命中链就近消费；编辑区文本滚动（现有 scroll_y）不动，
  两者共用 clamp 工具函数；`overflow:hidden` 可滚但无条。
- **验收**：shot 新帧 `scroll-frame`（目录树造 50 项 → 滚轮 delta → 末项落视口 +
  thumb 比例断言）；M3.2 picker 长列表接滚动复用此机制（§3.3 已知边界随之关闭）。

---

## 9. 排期与验收矩阵

| 批次 | 内容 | 验收口径 |
|---|---|---|
| **P0 热修**（本文 §2/§3/§4） | 默认 light；接层坐标契约 + dialog scale + menuInfo 真实菜单；脏帧调度 + blink 门控 + 移动合并 | 392 基线不退；新增 `CRABPAD_FORCE_DPI` 三档（1.25/1.5/2）shot 各一帧：菜单锚点 ±2px、dialog 尺寸 ×dpi、6 菜单首项正确；零输入 30s compose ≤5 帧；app-base 亮色系像素断言 |
| **P1 交互**（§8 = #7/#8） | M3.3 键盘/IME/值同步；M3.4 容器滚动 + 滚动条 | `type-frame`/`scroll-frame` 两帧 + 既有十八帧不退；`CRABPAD_FORCE_DPI=2` 下 IME 候选窗位置断言 |
| **P1 打包**（§6） | 默认 --app-full；manifest + 校验；build-all.ps1；Inno 安装器 | 零参双击 `crabpad.exe` 起真实整壳；manifest 篡改后启动报「资产不匹配」而非静默错乱；便携 `Data\` 隔离实证；安装版落**独立**根 `%APPDATA%\CrabPadVline`（§6.5 改判），不得触老版同名文件 |
| **P2 保真**（§5-C/§7） | 组件级 Chromium 对照帧流程（先做设置面板）；编译器缺口表按优先级滚动推进 | 对照帧 rect 对账入 shot 回归；每缺口关闭带「选择器 + 症状 + 修复」三件套 |
| **P2 编译器**（§7 表） | vue-nativec 阶段 B（M5 范围，另文细化） | 新老路径对拍（plan-v2 M5 验收） |

**P0 验收进度（2026-10-21 实测，同一构建）**：单测 **403 passed / 0 failed** = 基线 392
+ 接层/回收批次 7（正 z-index 子树压顶、四层合成序、dropdown 规则表解析、remove 整子树
回收、批内 move 存活、六菜单模型对账、亮色缺省）+ 帧调度批次 4（空转闸 `take_frame`、
blink 500ms 两相、blink 门控需「前台 + 编辑区焦点」、BlinkTicker 10s 恰 20 次翻转）；
`--shot-app-full` 在
`CRABPAD_FORCE_DPI=1.25/1.5/2` 三档各 **24 帧全 PASS、`done fails=0`**——菜单锚点/面板宽随
dpi 线性（220 逻辑 px → 275/330/440 物理）、6 菜单首项正确（新建/查找/预览/运行命令…/
会议纪要…/关于 CrabPad）、dialog 尺寸 ×dpi、`app-base` 亮色断言在场；
§4 帧调度两条口径实测达成（零输入 30s `composed=1`、光标在场 2.0 帧/秒，数字与手法见 §4.1）。
**P0 验收全部达成，无未结项。**

**P1 打包验收进度（2026-10-21 实测）**：单测 **412 passed / 0 failed** = P0 的 403
+ 纯 Rust sha256 3 条（已知向量 6 例交叉核对 / 增量 update 等价一次性 / 补位块边界）
+ 资产对账 6 条（无清单=跳过、坏清单必拦、错位必拦、大小写与子目录查表、读不到必拦、
json 坏≠静默通过）；`target/pkg-smoke.ps1` **11 断言全绿**（A 零参即真实整壳、B 篡改被拦
且 exit=2 且文案可行动、C `CRABPAD_BUNDLE_DIR` 第 0 候选生效、D `--app` 不受旁档篡改牵连、
E 清单缺席跳过、F 随包 marker 数据全留包内且不建 APPDATA 根、G 剥 marker 模拟安装版只写
`CrabPadVline` 而用户真实 `CrabPad` 的 settings/session sha256 不变——逐条见 §6.5 表）。
release 构建 0 warning，`tools/build-all.ps1 -Installer`
一次跑通 ①bundle ②规则表 ④release ⑤组包 ⑥安装器（32.2 MB 目录包 + 13.7 MB setup.exe）。
**未结项只有一条**：§9 表里「双击 setup.exe 装出可运行目录」需要一次真机 ISCC
安装-启动-卸载回归——它会在「添加/删除程序」与开始菜单落条目（属用户机器可见变更），
等用户点头再跑。安装版的**数据根语义**已由 Case G 以同构布局（无 marker）实证，
目录包侧的零参双击与便携隔离由 Case A/F 实证，所以缺的只是 ISCC 那一段的现场确认。

**依赖关系**：P0 的 `CRABPAD_FORCE_DPI` 是全部后续保真验收的前置；P1 三线可并行
（交互/打包互不依赖；保真流程依赖 P0 坐标契约）。

---

## 10. 明确不做 / 风险

- **不做** Monaco 式编辑区 chrome（B1）——E3 路线另案，本期只登记。
- **不做** 插件 `main.js` 执行面（D1 未拍板）。
- **不做** grid——除非 §7 表「触发面」取证证明收益超过 flex 近似（当前预估不启用）。
- **风险**：脏帧调度若位集设计过粗（POINTER 也全量 compose），高分屏卡顿改善有限——
  P0 把「空转帧消灭」作为硬验收，增量合成作为优化位继续；若三档 dpi shot 暴露
  paint 占比 >50%，提前把 chrome 树 clone 换成结构缓存（§4-4）。
- **风险**：`menuInfo` 若发现真实 MenuBar 菜单表与 action 分发耦合在组件内部、
  提取会违反 D4=(a)（不改前端渲染结构），则退而求其次：Rust 侧补全 6 菜单权威表
  （与前端逐项对账的单测锁死），样式仍走骨架接层——如实记录偏差，不假装是真实菜单。

---

## 11. 问题⑤：首屏底部黑色条（第二批真机反馈，2026-10-21 已修）

> 用户原话：「首屏打开页面有一部分底部有一个黑色条」。关键词是**首屏**——
> 稳态取像（`target/screen-shot.ps1`，启动 8~9s 后拍）拍到的是干净画面，
> 这个缺陷只在启动头几百毫秒在场。所以本轮的第一件事是换取证工具。

### 11.1 取证：启动连拍 + 三源几何

`target/startup-burst.ps1`（每 100ms 抓一帧窗口区域的屏幕 BitBlt）+
`target/win-geom.ps1`（窗口 rect / client rect / DWM 扩展边框 / dpi 随时间采样）：

```
startup t=0    win=2160x1331@343,343  client=2134x1260  dwmFrame=2138x1320@354,343  dpi=192
startup t=300  win=2160x1440@343,343  client=2160x1440  dwmFrame=2160x1440          dpi=192

burst f01..f03  bottom_dark_band: y 1331..1439 = 109px（末行 mean = 0,0,0）
burst f04..     整壳就位，无暗带
```

三条硬事实：① 窗口在启动约 300ms 内被系统**纠正过一次尺寸**（1331 → 1440）；
② 黑带边界 **1331 与纠正前的窗口高度逐像素吻合**，两轮跑复现同一边界；
③ 黑带是 `(0,0,0)` 纯黑，**不是**清屏色 `(31,31,33)`。

### 11.2 根因：那段像素从没被写过（不是画错颜色）

`Renderer::new_windowed` 用**建窗瞬间**的 `window.inner_size()` 配 swapchain
（`src/render/mod.rs:144`），而 `resumed()` 在建窗之后还要同步跑完字体加载
（`load_bundled_fonts`）+ QuickJS/Vue 首帧孵化（`VlineApp::new_scene`）才
`request_redraw` ——这段时间事件循环不转，**一次 present 都没有**。窗口在这期间
长出来的 109px 落在 DWM 重定向表面里从未被写入的区域 → 合成出来是纯黑。

旁证（同批暴露的第二个错位）：清屏色在 `resumed()` 里硬编码 `[0.12,0.12,0.13]`
（深色），而热修 §2 之后缺省主题是 `light`（chrome `#f5f5f7`）。稳态之所以看不出
这个错位，是因为 ROOT quad 铺满整窗把清屏色完全盖住了——**只要出现「只清了屏
还没画内容」的帧，就必然露馅**。

### 11.3 修复（四处，零新依赖）

| 落点 | 改动 | 为什么 |
|---|---|---|
| `src/render/mod.rs`（`draw_to_surface` 之后） | 新增 `present_background()`：一个只有 `LoadOp::Clear(self.clear)` 的 render pass + present | 不复用 `draw_to_surface`：那条路径会把上一帧场景再画一遍，这里要的恰恰是「什么都不画」 |
| `src/appshell.rs:5359` `resumed()` | 建 renderer 后立刻 `set_clear(chrome_background(theme_kind))` + `present_background()`，排在字体加载与 JS 孵化**之前** | 在最早可呈现时刻铺一帧可读像素；此后即便孵化再慢，用户看到的是主题底色 |
| `src/appshell.rs` `WindowEvent::Resized` | `sched.composed == 0`（首帧之前）时，`resize()` 之后补一帧底色 | 系统纠正尺寸的新区域当场变 chrome 色，不等首帧合成 |
| `crates/crabpad-runtime/src/vline/product_sheet.rs` | 新增 `chrome_background(ThemeKind)`，值即 ROOT quad 的 `background`（`palette.chrome`） | 清屏色与界面底色**同源一份**，杜绝「chrome 浅色、清屏深色」的双写口径 |

回归单测 `vline::sheet::tests::chrome_background_matches_root_quad_and_is_never_black`：
三主题逐一断言 `resolve("ROOT").background == Some(chrome_background(kind))`、
alpha=1、且缺省态非纯黑——把「两处各写一份常量」这条路堵死在测试里。

### 11.4 验收（修复后连拍 12 帧，60ms 间隔）

```
window found: win=2160x1440@441,441 client=2160x1440 dpi=192 fore=True topAt=True
f00..f11  bottom/top/right_dark_band 全部 0px
f00 末行 mean = 245,245,247   ← 整屏 #f5f5f7 纯色 = present_background 那一帧
f01 起 末行 mean = 255,255,255，整壳就位
```

f00 是**新代码路径的直接证据**：它是纯 chrome 底色帧（既非黑、也非旧清屏色），
f01 起首屏完整且无暗带。单测 413 全绿（+1）。

### 11.5 取证工具血训：BitBlt 拍到遮挡者 = 假 PASS

本轮第一次重跑连拍时，12 帧全部「无暗带」，目视核对却发现拍的是 **IDE 自己的
聊天窗口**——屏幕 BitBlt 取的是「该矩形最终合成出来的像素」，被测窗口被盖住时
拍到的就是遮挡者，且画面看起来完全正常。已给 burst 加两道自证：`Raise()`
（`SetWindowPos(HWND_TOPMOST, NOMOVE|NOSIZE|NOACTIVATE)` + `BringWindowToTop` +
`SetForegroundWindow`）与每帧打印 `fore=`（前台窗口是否目标）/ `topAt=`
（`WindowFromPoint` 取中心点 + `GetAncestor(GA_ROOT)` 比对）。
**任何像素断言都必须先断言「拍到的是被测窗口」**，否则「0px 暗带」毫无意义。

### 11.6 同批新发现（2026-10-22 改判：假阳性，无需修）

原登记：无边框窗口**最大化**时 `GetWindowRect` = 2906x1850 @ (-13,-13)（DWM 扩展帧
= 2880x1824），推断 13px 界面落在屏幕外，拟按工作区显式定位。

**复核改判**：把 `GetWindowRect`（含不可见缩放框）当成了客户区。`maxprobe` 实测：

| DPI | 工作区 | 最大化 `GetWindowRect` | `GetClientRect` / `ClientToScreen` |
|---|---|---|---|
| 200%（原登记环境） | 2880x1824 | 2906x1850 @ (-13,-13) | 2880x1824 @ (0,0) |
| 当前环境 | 1440x912 | 1453x925 @ (-7,-7) | 1440x912 @ (0,0) |

两侧多出来的 13px / 7px 是**无边框窗留给 HitTest 的不可见缩放框**（每边对称），
客户区四边恰好等于工作区，没有任何界面像素在屏外。**此项撤销，不做最大化特判**——
按工作区 `SetWindowPos` 反而会把不可见框挤进屏内、缩小可绘区。

---

## 12. 问题⑥：图标/图形「未实现」（第二批真机反馈；第四批复核后补全，见 §12.5–§12.6）

### 12.1 取证：图标不是没画，是**被盖掉了**

先按用户口径把「图表」拆成两类（避免修错东西）：状态栏在老产品里本就是**纯文字**
（`ui/src/components/StatusBar.vue` 无 `::before` 图标、`.statusbar .sb-*` 无图形规则），
所以「尤其状态栏」指的是**底部那条带看着是空的/被涂平**，不是缺图标。真正的图形
缺口在标签条与侧栏（Lucide 内联 SVG + 文件类型图标）。

对 `--shot-app-full` 出图做区域裁剪目视（`target/shot-1021/reg15d/`）：workspace 帧
侧栏只剩行号「1」，根目录行 `ws-fixture`、⚙、`▸` 折叠箭头、文件类型图标**全部消失**，
像被一层灰浆抹过。这个「只剩行号」的形状本身就是线索——行号栏是**宿主直接画**的
编辑器层，它出现在了侧栏的位置上。

### 12.2 根因：编辑器层视口兜底认错了锚

`editor_rect_from`（`src/appshell.rs:1084` 起）是宿主自绘编辑层的**唯一几何权威**
（画、命中、滚动、帧断言四处共用）。它在 DOM 里找 `.tabbar-row` 推编辑列，推不出来
时兜底清单里带了 `header` —— 而 AppFull 的 `<header>` 是**整窗宽的标题栏**（y=0）。
0 标签（前端只渲染空态引导卡，编辑列根本不在 DOM 里）时兜底命中它，编辑器层视口
退化成「标题栏底 + 整窗宽」，行号栏底色 + 当前行色带就横铺到标题栏与侧栏顶上。

**修法（两处，方向不同）**：
1. `editor_rect_from` 只认 `.tabbar-row` / `<tabbar>` 当左/上边界锚（x 与宽取标签条
   自身矩形），**兜底清单里删掉 `header`** —— 没有标签条 = 编辑列还不存在，返回 `None`。
2. compose 侧配合：`plan` 只有在**视口已知**时才并入（`compose_layers` 第 3 层条件，
   见单测 `compose_layers_skips_editor_without_viewport`）——编辑器层没有「画在哪儿」
   的余地，兜底不如不画。

回归单测 `editor_rect_never_falls_back_to_titlebar`：只给 `header`/`footer` 的树必须
`None`；补上 `.tabbar-row`(480,88 1680x70) 后必须 `Some([480,158,1680,1230])`。

### 12.3 验收（像素级，非「应该好了」）

- 出图目视（`target/shot-1021/reg18/`）：`ws-sidebar.png` 侧栏 ⚙ + 两个 `▸` +
  JSON `{}`（黄）/ Rust 齿轮（橙）/ Markdown `M↓`（蓝框）四类图标齐；
  `tabs-bar.png` 标签条侧栏开关 + 文件图标 + ✕ + `+` 齐；
  `base-status.png` / `tabs-status.png` 状态栏带底色正确、文字在位（「就绪」/「行 1, 列 1」）。
- 结构断言进闸：`shot-app: press miss_editor=true title_mousedown=true`（§13.2 同源判据）
  + 26 帧 `done fails=0 ... PASS`；`cargo test --offline --release --lib` **417 全绿**。

### 12.4 图形通道残余（2026-10-22 复核更新）

| 缺口 | 现状 | 影响面 |
|---|---|---|
| `<img>` 无纹理通道 | `tree.rs:549` 认得 `img` 标签（只为布局），paint 侧没有图片 quad/纹理上传。**仍阻塞**：需新增图像解码 crate（png/jpeg/webp），按约定候用户裁决 | 插件自备文件图标（`file:` SVG）、SVG 预览、Markdown 内联图片全空白 |
| ~~SVG `fill` 实心形状~~ | **已修（第十批，§21.4）**：`svg.rs` 由纯描边适配器改为「描边 + 奇偶规则扫描线填充」，path/circle/ellipse/rect/polygon 同一套 flatten；`fill`/`stroke` 缺省按 SVG 规范（黑/无），`fill="none"` 仍只描边 | Lucide 线性图标视觉不变；实心图形（插件图标）补齐 |
| ~~`draw_segment` AABB 近似~~ | **澄清（非缺口）**：quad 仍是 AABB 载体，但 shader `shape.x=-2` 用 `uv` 携带 `(dx,dy,半宽)` 做**线段 SDF 覆盖**，斜线按到线段的解析距离抗锯齿，不是轴对齐小方块堆叠 | 无需处理 |
| ~~select `▾` 箭头~~ | **已实现（M3.2）**：`paint` 在预留的 `font_size×0.9` 右侧带内画三角，宽度不随选中项抖动（见 AGENTS.md M3.2 条） | 无需处理 |

### 12.5 复核（第四批反馈⑨）：「图标还是未显示」缺的是**应用图标**

用户附真机截图红框圈住**任务栏按钮**，回「图标还是未显示」。先按截图重划边界：
首屏（0 标签）窗口内已无缺口——标题栏只有 `CrabPad` 文字（老产品
`App.vue` 的 `.titlebar .title` 本就没有 logo）、空态卡只有文案 + 两个按钮
（`.main-area` 无图形）、状态栏只有「就绪」（§12.1 已述其纯文字）——**三处与老
产品 DOM 一一对上**。所以⑥的「已修」判定是**过早收口**：我把问题限定在窗口内
图形，漏了 exe/任务栏这一半。

**根因**：V 线**工作树里没有 `build.rs`** ⇒ cargo 不跑任何构建脚本 ⇒ exe 是**零资源表**
的 exe。老架构的 `build.rs` 用 Windows SDK `rc.exe` 把 `assets/crabpad.rc`
（`1 ICON "crabpad.ico"` + 8 个文件类型图标 + VERSIONINFO）编进 exe；而 winit 注册的
窗口类又是 `hIcon = 0`（`winit-0.30.13/src/platform_impl/windows/window.rs:1417`），
于是 Shell 只能退回通用应用图标。

**订正（写这段时我先下结论早了）**：本 worktree 是**裁剪过的工作树**——`git status`
里有 148 个「HEAD 跟踪但磁盘上没有」的文件（`assets/webhost/`、`embed-poc/`、
`gpui-poc/`、`gui/` 都在其中），`build.rs` 属于这一批。所以准确说法不是「V 线仓没有
build.rs」（分支 HEAD 从主产品继承了一份），而是**工作树里没有**；且继承来的那份
V 线也不能直接用：① rc.exe 路径硬编码 + `expect`/`assert` **硬失败**（研究分支不该
因缺 SDK 断掉 `cargo test` 闸）；② 它另外生成的 `OUT_DIR/assets_table.rs`（ui/dist
内嵌资产表）**V 线 src 零引用**——V 线走的是 exe 同目录的外置 bundle（§6）。新写的
这份只保留图标资源段，`grep -rn "ASSETS\|assets_table" src/` 为空即其依据。
**回主干时这是一处必须显式裁决的分叉**，不能默默覆盖主产品那份。

**落地（两处，零新依赖、零新 windows-sys feature）**：

| 落点 | 管什么 | 为什么两条都要 |
|---|---|---|
| 重写 `build.rs`（工作树里原本没有）：`rc.exe` 编 `assets/crabpad.rc` → `OUT_DIR/crabpad.res` → `cargo:rustc-link-arg` | 资源管理器里 `crabpad.exe` 的图标；Shell 找不到窗口图标时的回退来源 | 只靠这条，任务栏取像要走 **Windows 图标缓存**（按 exe 路径记账，同路径反复换构建会读到陈旧通用图标——正是用户截图的现场），且只有单档尺寸 |
| 新增 `src/appicon.rs`：`Icon::from_resource(1, size)` + `WindowExtWindows::set_taskbar_icon`（ICON_BIG）/ `Window::set_window_icon`（ICON_SMALL），建窗后立刻挂 | 任务栏 / Alt-Tab | 显式 `WM_SETICON` 绕开缓存；200% DPI 任务栏取 32px 档，只挂 16px 会糊 |

两个刻意取舍：① `rc.exe` 找不到时 build.rs 只 `cargo:warning` **不失败**——研究
分支不该因缺 SDK 断掉 `cargo test` 闸（主产品 build.rs 是 `expect` 硬失败，那里
图标是交付物）；② 资源 ID 由单测 `main_icon_id_is_first_rc_icon` 钉在 rc 文本上，
因为 `LoadImageW` 失败是**静默**的，rc 改号只会表现成「图标又没了」。

**验收（三层交叉，不靠目测）**：
- 资源表探针（`target/icon-probe.ps1`：`LoadLibraryExW(LOAD_LIBRARY_AS_DATAFILE)` +
  `EnumResourceNamesW`）：新 exe `group_icon=#1..#9` / `icon_frames=#1..#54` /
  `version=#1`；**同一探针打旧包 exe 三项全空**——同机前后对照。
- 活体 `WM_GETICON`（`target/icon-verify.ps1` 起包后对真 HWND 发 `0x007F`）：
  `small=54922429 big=54725475`，两个都非 0 ⇒ `WM_SETICON` 生效，与缓存无关。
- 屏幕真值：整屏 BitBlt 后裁任务栏按钮（`target/shot-1021/reg19/taskbar-app2.png`）
  = 橙色「Ci」产品图标，与 `assets/icons/crabpad-128.png` 同源。
- 闸不降：`cargo test --offline --release --lib` **418 全绿**（+1 契约）、
  `--shot-app-full` 26 帧 `fails=0 PASS`、包 32.6 MB（图标资源 +0.4 MB）。

**遗留（如实）**：换构建后**资源管理器**若仍显示通用图标，是 Windows 按路径的图标
缓存（`ie4uinit.exe -show` 或换目录即刷新）；任务栏不受它影响，因为走 WM_SETICON。

### 12.6 复核自查（反馈⑩）：首屏落位——状态栏被任务栏吃掉

⑨ 的整屏真值截图（`reg19/screen-full.png`）暴露了一个没人报的问题：窗口
`2160x1440@441,441` ⇒ 底边 **1881**，而本机（2880x1920 / 200% DPI / 任务栏约 90px）
工作区底边是 **1830**，状态栏整条压在任务栏底下。用户那句「状态栏的图标没实现」
里，有一部分观感其实是**状态栏根本看不见**——这条如果不修，§12.4 的残余清单修完
也验证不了。

**根因**：`resumed()` 建窗只给了 `with_inner_size`，**没给位置**。不给位置时
Windows 按层叠（cascade）放置，起始偏移在 200% DPI 的高屏上正好把 1440 高的窗
推到工作区外。老架构（Win32 壳）是「工作区内居中且不越界」，V 线重写时这段没跟过来。

**落地**（`src/appio.rs` 两个纯函数 + `appshell.rs` 建窗后一次调用，零新依赖、
零新 windows-sys feature —— `SPI_GETWORKAREA` 在已启用的 `Win32_UI_WindowsAndMessaging`）：

| 落点 | 职责 |
|---|---|
| `appio::primary_work_area()` | `SystemParametersInfoW(SPI_GETWORKAREA)`，返回 `Option`（拿不到就不落位，不猜） |
| `appio::place_in_work_area(work, w, h)` | 尺寸先钳进工作区，再居中；纯函数，单测 `place_in_work_area_centers_and_clamps` 覆盖「正常居中 / 大于工作区 / 副屏负坐标」三形 |
| `appshell.rs:5445` 建窗后 | 按**请求尺寸**（`START_LOGICAL * scale_factor`）算落位，而非当场 `inner_size()` |

为什么必须用请求值：§11.2 已实证建窗瞬间系统报的是 `2160x1331`、随后才纠正到
`1440`。拿瞬时值居中会把整窗再往下推 ~55px，等于白修。尺寸纠正后 Windows 保持
左上角不动，所以先 `request_inner_size` 再 `set_outer_position` 的顺序是稳定的。

**验收**（同一台机器、同一个 `icon-verify.ps1` 探针，重打包 exe）：
`rect=2160x1440@360,192` ⇒ 底边 **1632 < 1830**，左右各 360 严格水平居中，垂直
192（理论居中 195，差 3px 来自瞬时尺寸纠正，不影响可见性）。整屏真值裁底带
`reg20/bottom-band.png`：状态栏「就绪」完整可读、其下是桌面而非任务栏。
闸不降：`cargo test --offline --release --lib` **419 全绿**（+1 落位纯函数契约）、
`--shot-app-full` 26 帧 `fails=0 PASS`、包 32.6 MB。

**未做（如实）**：这是**首屏落位**，不是完整的位置持久化——老架构会把窗口几何写进
settings 并在下次启动还原（含最大化态），V 线目前每次启动都居中。属于 M4 之后的
窗口几何账，不在本批。

---

## 13. 第三批真机反馈（2026-10-21 同日，问题⑦⑧）

| # | 用户反馈 | 根因（已取证） | 状态 |
|---|---|---|---|
| ⑦ | 「整个桌面端框架没有边框，启动后根本不知道 app 的边界是什么，请学习一下其他 app 的设计」 | `.with_decorations(false)` 之后只剩 DWM 阴影；light 底座下 `--border #e8e8ed` 与 `--surface #ffffff` 只差 23 档，贴在窗口边缘等于没画 | **已修**（宿主描边，四边真机像素对账） |
| ⑧ | 「点击窗口的任何区域第一个菜单都会打开；整体感受与其他跨平台桌面差距很大，vue 页面并未真正展示出优势」 | 事件模型两处语义错位叠加：`clickable = 任意 on* 属性` + `tap(id)` **无参调用该节点全部 handler** | **已修**（按压族 + 单事件带坐标派发） |

### 13.1 ⑦：窗口边界——补一圈「对 app 与桌面都有对比」的描边

**参照物**：VS Code / Chrome / IDEA 在 Win11 上的窗口边缘实测都在**中灰一档**
（≈#8a8a8a），而不是各自主题里的分隔线色——因为分隔线色是按「贴在自己底色上」
设计的，拿去贴桌面就没有对比。所以描边色不直接用 `--border`，而是
`frame_rgb(--border, --text)`：向 `--text` 混 45%，light 底座得 `#8d8d90`、
dark 得 `#88888b`、green 得 `#6c926f`，三底座同一公式、无需分支。

**落点**（`src/appshell.rs` compose 尾部）：`compose_layers` 之后追加
`window_frame_quads(w, h, t, color)` 四条贴边 quad，并把 `SceneDraw::Quad(idx)`
压到 `order` **末尾**——描边必须盖在 overlay 之上（弹窗/遮罩不许吃掉窗口边界）。
`window` 加入一次性解构，最大化时整圈不画（那时边界 = 屏幕边界，画了像套框）。
厚度 `t = dpi.max(1.0).round()`，即 **1 CSS px**（本机 200% → 2 物理 px），与
Web 端 `border: 1px` 的观感口径一致。左右两条取整窗高与上下重叠：相邻矩形共享
精确边界时 GPU 光栅化可能留 1px 缝，同色不透明 quad 重叠无害。

**验收**：
- 单测 `window_frame_color_and_quads`：混色值 + 与 chrome/surface 拉开 ≥50（保证像素
  断言不假绿）+ 四矩形几何 + 窗口 <2t 时不画。
- 帧内像素断言 `edge_ok`（三边中点采样，并入 `base` 帧判据）：
  `shot-app: frame edge=[141,141,144] top=[141,141,144] expect=[141,141,144]`。
- **真机屏幕真值**（`target/screen-shot.ps1` 手法：BitBlt 桌面 DC 上
  `GetWindowRect` 矩形，非 PrintWindow——后者会给无边框 winit 窗合成出假标题栏）：
  四边 2px 恒 `141,141,144`，`screen-tl.png` 目视与 VS Code 同档。

**两项后续已于第十批完成（§21.2）**：① DWM 圆角——没有扩 windows-sys feature，
winit 0.30 的 `WindowExtWindows::set_corner_preference(CornerPreference::Round)`
已封装 `DWMWA_WINDOW_CORNER_PREFERENCE`；② 失焦描边——`frame_rgb_state` 在失焦时
向 `--surface` 退 45%，渲染与像素闸共用同一函数（原先登记「非本批」）。

### 13.2 ⑧：点任意区域误开第一个菜单——事件模型的两处语义错位

**症状链取证**：编辑区任意一点 → 第一个菜单打开。逐层剥：
1. `crates/crabpad-runtime/src/vline/tree.rs` 里 `clickable` 的判据是「节点带**任意** `on*` 属性」。
   `EditorHost` 的容器 `.editor-host-split` 只挂了 `@contextmenu`（宿主右键菜单接管），
   按这个判据它也是「可点击」，而且它是编辑区**最深的大面积命中节点** →
   编辑区每一次左键都命中它。
2. `tap(id)` 在 JS 侧把该节点 map 里**所有** handler 挨个调一遍，且**不带参数**。
   于是 `@contextmenu` 之外，同节点上先注册的那个（菜单打开链）被无差别触发，
   事件对象是 `undefined` → Vue 侧拿不到 `ev.target`，坐标按 0 算 →
   菜单在 (0,0) 弹出，看上去就是「第一个菜单自己开了」。
   > 这条同时解释了「Vue 页面没体现出优势」：**问题不在像素，在交互语义**——
   > 点击不落到光标、悬停不生效、弹层按错坐标开，这些都是 DOM 事件语义缺失，
   > 而不是渲染保真度。

**修法（四处同一口径）**：
- `tree.rs`：`Node` 增 `on: u32` 位掩码（`ON_CLICK/ON_MOUSEDOWN/ON_MOUSEUP/
  ON_DBLCLICK/ON_OTHER`），`PatchProp` 里 `key.starts_with("on")` 时
  `n.on |= on_bit(key)`，`clickable = (n.on & ON_PRESS) != 0`，
  其中 `ON_PRESS = ON_CLICK|ON_MOUSEDOWN|ON_MOUSEUP|ON_DBLCLICK`——
  **只有按压族算可点击**，`contextmenu`/`wheel`/`input`/`change` 不再制造假命中。
- `tree.rs::Tree::press_event(id)`：一个节点一次按压只发**一个**事件名
  （`mousedown` > `click`/`dblclick` > `mouseup`），与真实浏览器顺序一致。
- `host.rs::tap(id, ev, x, y)` + `mod.rs::VlineApp::tap_press(id,x,y)`：合成
  `{"type":ev,"x":..,"y":..}`；四个 JS 入口（`app-full-entry.js` / `chrome-entry.js` /
  `app-entry.js` / `ui-entry.js`）的 `tap()` 改为解析 JSON → 只派发
  `on<Type>` 那**一个** handler，并带上
  `{type,button:0,clientX,clientY,target,currentTarget,preventDefault,stopPropagation,
  stopImmediatePropagation}`（Vue 修饰符 `.self/.prevent/.stop` 依赖 `ev.target`，
  此前无参调用会抛 TypeError 静默失效）。
- 调用点：`appshell.rs` 三条命中路由（overlay / chrome / editor）与
  `tap_menu_title`、`main.rs` 六处 legacy 调用全部换 `tap_press`。

**验收（结构判据，不靠肉眼看「好像不弹了」）**：`shot-app` 第 10 帧（tabs）新增两条
- `miss_editor`：编辑器矩形**中心点** `hit_test` 必须无目标（编辑区不再是假命中区）；
- `title_mousedown`：`.menu-title` 中心命中节点的 `press_event` 必须是 `mousedown`
  （标题栏该开的还开着）。
闸内留痕：`shot-app: press miss_editor=true title_mousedown=true` + `tabs ... PASS`。
**副带修复**：编辑区左键不再被吞 → 点击落光标恢复（这条对「桌面感」的贡献比描边还大）。

### 13.3 这批还欠着什么（对「与 Chrome 里运行差距很大」的如实回答）

像素层已经接近（同一份 CSS、同一套 Vue 渲染产物，差异集中在 §12.4 图形通道与
既有近似）；**差距主要在交互与内核桩面**，且都是已登记的欠账而非未知项：
M3.3 input/textarea 键盘与 IME（任务 #7/#13）、M3.4 容器滚动（#8）、
`<img>`/纹理通道（§12.4）、最大化 13px 越界（§11.6）、编辑器域仍是宿主自绘
简化视图（Monaco 的语法高亮/多光标/查找高亮在 V 线上是桩）。
换句话说：**「点哪儿都开菜单」这类问题清零之后，剩下的差距是功能面而非保真度**。

---

## 14. 问题⑪：弹窗「背景太多层次」——阴影是渲染器的近似，不是设计的错

（`/impeccable` 反馈，2026-10-22 第五批。用户原话：「请重新设计弹窗的 UI 效果，显得
背景太多层次了，太丑了」。）

### 14.1 取证：把「层次」数出来，而不是形容它

先确认一件事：**产品 CSS 只声明了一条阴影**。

```
ui/src/styles.css   --shadow-modal: 0 16px 48px rgba(0,0,0,.22)   /* 暗色 .6 */
                    --shadow-menu:  0 8px 24px  rgba(0,0,0,.14)   /* 暗色 .5 */
                    .modal-overlay { background: rgba(0,0,0,.32) }
```

一条 `box-shadow`、一层遮罩——设计面上只有两个高度层。那屏幕上那一圈一圈是什么？
把 `reg20/app-dialog.bmp`（修复前）沿卡片左缘读一条水平亮度扫描线，答案直接落在数字上：

```
2=>157  584=>151  608=>146  632=>141  656=>136  680=>233(卡片)
        └── 24px 平台 ──┘└─ 24px ─┘  └─ 24px ─┘  └─ 24px ─┘
        最长等值平台 = 24px，相邻跳变 = 5 级
```

**四段等值平台、每段宽 24px、段间跳 5 级**。24 正好是 `blur 48 逻辑 × dpi 2 ÷ 4 层`
——渲染器把一条高斯阴影近似成了 **4 层实心圆角矩形**（洋葱圈），每层一个硬边。
`app-settings.bmp` 同式（平台 24 / 跳变 5）。这就是用户看到的「太多层次」。

同一处代码路径还有第二条：`paint.rs` 里给 `.menu-popup` 写死的一条**手写光晕**
（3 层，按 class 硬编码，不读样式）——同一个浮层的高度被声明了两次，而且那份
绕开了 `Style::scale_all`，DPI 缩放只对 CSS 那份生效。

### 14.2 根因与取舍：改渲染器，不改设计

台阶不是参数没调好，是**表示法**不对：实心 quad 只能叠出阶梯，阶梯的级数等于层数。
两条路：

| 方案 | 判定 |
|---|---|
| 改 CSS（减层数/调 alpha） | **否决**。CSS 本来就只有一层，改它等于为了掩盖渲染器缺陷去改产品视觉规格，且 WebView2 主干会跟着变丑 |
| 渲染器出真模糊 | 采纳。quad 实例是定长 48B（`rect+color+uv`，有编译期尺寸断言），加不进高斯核；但 `uv` 已经兼作着色器 `shape` 判别位（`-1`=圆角矩形 SDF、`-2`=线段 SDF），**再加一个 `-3` 分支即可，零布局改动、零新依赖** |

解析式衰减：真矩形 = quad 内缩 `pad` 后的圆角矩形 SDF，对外距离 `d` 做
`coverage = (1 - d/blur)²`。**一条阴影 = 一个实例**，台阶在数学上不存在。
`(1-t)²` 在 `t=1` 处导数为 0 ⇒ 外边界无可见接缝；`t=0`（真矩形边缘）取满 alpha，
被卡片盖住的那一半正好补上高斯把墨色摊进内侧的损失（浏览器实测阴影在卡片边缘内侧
也几乎不可见）。

### 14.3 落地

| 位置 | 改动 |
|---|---|
| `src/render/scene.rs` | `QuadInstance::shadow(...)` 构造器：`uv = [-3, radius, blur, pad]`，48B 契约不变 |
| `src/render/quad.wgsl` | 新增 `shape.x == -3.0` 分支：圆角矩形 SDF 外距离 → `(1-t)²` 衰减 |
| `crates/crabpad-runtime/src/vline/paint.rs` | 删 4 层实心近似与 `.menu-popup` 手写光晕；`push_shadow` 改出**一个** quad，`pad = max(blur, 1)`，`spread` 只放大真矩形、不参与衰减距离（否则 `0 0 20px 6px` 会比 CSS 淡） |
| `crates/crabpad-runtime/src/vline/style.rs` | `parse_box_shadow` 提为 `pub(crate)`（sheet.rs 要复用同一条解析，不能抄第二份） |
| `crates/crabpad-runtime/src/vline/product_sheet.rs` | `Palette` 增 `shadow_menu`（三主题值逐字抄自 tbl 的 `:root` 行），`.menu-popup` 改由样式声明供阴影 |
| `src/appshell.rs` | 帧像素闸门 `shadow_ramp_stats` + `card_shadow_row`，接进 `dialog` / `settings` 两臂 |

**投影只认样式声明**是这一批的收口原则：CSS 的 `box-shadow`（经
`native-styles.tbl`）与宿主自绘浮层在 `sheet.rs` 里镜像的同一条声明，两条来源之外
不再有第三份「渲染器自己觉得该有多高」。

### 14.4 验收

- 同一条扫描线，同两个帧（`reg20` 修复前 → `reg23` 修复后）：
  | 帧 | 平台 | 跳变 | 斜坡长 | 缘外压暗 |
  |---|---|---|---|---|
  | `app-dialog` | 24 → **7** | 5 → **1** | 95 → 73 | 33 级 |
  | `app-settings` | 24 → **6** | 5 → **1** | 98 → 73 | 35 级 |
  闸门阈值 `平台 ≤10 且 跳变 ≤3 且 斜坡 ≥20px 且 压暗 ≥6 级`（后两项防「阴影根本没画」
  蒙混过关——实心近似消失但忘了补声明，也是 PASS 的话就成了假绿）。
- 单测：`box_shadow_paints_one_analytic_quad_before_background`（替换原多层断言）、
  `box_shadow_spread_grows_the_true_rect_not_the_falloff`、
  `menu_popup_shadow_matches_the_css_token`（**直接读生成物 `native-styles.tbl` 比对**：
  产品改 `--shadow-menu` 而 sheet.rs 忘了跟，当场红）、
  `shadow_ramp_stats_rejects_bands_and_accepts_smooth_falloff`（合成波形双向自检）。
- `cargo test --offline --release --lib` → **423 passed / 0 failed / 1 ignored**，零警告。
- `--shot-app-full target/shot-1021/reg23` → 26 帧 `fails=0 PASS`；
  打包件 `target/dist-app/crabpad-vline/crabpad.exe` 复跑同一闸门，两行 ramp 数字逐字一致。
- 目视：`reg20/dialog-card.png` 四圈洋葱 vs `reg23/dialog-card.png` 一层柔投影；
  `reg20/menu-card.png` 台阶光晕 vs `reg23/menu-card.png` 平滑衰减（暗底上仍可辨）。

### 14.5 未做（如实登记）

- 阴影仍是**单矩形 SDF**，不做真实高斯卷积：`blur` 很大且卡片很小时（如 8px 圆角配
  64px 模糊）内侧衰减比浏览器略平。当前产品两条令牌（24/48px）目视无差。
- 多阴影叠加（CSS 允许逗号分隔多层）逐层各出一个 quad，层间不做 alpha 归一——
  产品未使用该写法。
- 菜单浮层（`.menu-popup`）没有像素级 ramp 闸门：暗色下 popup 与编辑器底色同为
  `--surface`，`card_shadow_row` 按色找缘会认错；它的正确性目前由
  `menu_popup_shadow_matches_the_css_token`（声明侧）+ paint 单测（几何侧）两头的
  契约兜住。



## 15. 问题⑫：查找弹窗——三条 CSS 声明没走到渲染器

用户反馈「文件搜索功能的弹窗效果还不行」，附整屏截图。上一批只处理了阴影层级（§14），
这一批把面板本身拆开看：**产品样式表写得是对的，是渲染器少接了三根线**。

### 15.1 取证：三个症状各自对应一条声明

| 修复前症状（`app-find.bmp`） | 产品声明 | 断在哪 |
|---|---|---|
| 圆角搜索框里又套一个带边框/不透明底的输入框 | `.find-field input[type='text']{border:0;background:transparent;padding:0 2px}` | 匹配键只有 tag/id/class，**没有 `type` 属性** → 该规则永不命中；通用 `input{…}`（特异度更低）反而生效，于是 28px 高的 `.find-field` 里塞进一个带 1px 边框 + 6px 内边距的完整输入框 |
| 「＋ 添加条件」是整块灰条（应为左对齐的细描边胶囊） | `.find-add{align-self:flex-start;border:1px dashed var(--border);background:transparent}` | ① `align-self` 只有两态，`flex-start` 被吞成 stretch → 按钮横向拉满面板；② 边框旧实现 = 「整块填边框色 + 背景内缩覆盖」，透明底没有覆盖层 → 整块就是边框色 |
| 「历史」折叠行等自对齐元素同样被拉满 | `.find-history-toggle{align-self:flex-start}` | 同 ①（`center`/`flex-start` 都落进 stretch） |

### 15.2 落地

| 位置 | 改动 |
|---|---|
| `crates/crabpad-runtime/src/vline/tree.rs` | 匹配键发布 `type='…'`（只此一种属性，键值与编译器产出口径逐字一致）；回归 `css_attribute_selector_matches_find_field_input` 直接喂真实 DOM ops，断言 `border=0` / `background=transparent` / `padding-left=2px` 三项命中 |
| `src/render/quad.wgsl` + `crates/crabpad-runtime/src/vline/paint.rs` | 新增 `-4` 解析式边框环（SDF 只保留外沿 `stroke` 宽的带）。背景与边框分开画：背景按 `stroke` 内缩、半径同减；透明底只出环。回归 `transparent_background_with_border_paints_only_ring`（透明底 + 1px 边框只许有一个环 quad），以及环几何 `外半径 6 / 宽 1` |
| `crates/crabpad-runtime/src/vline/style.rs` + `crates/crabpad-runtime/src/vline/layout.rs` | `align-self` 收成三态 `ItemsAlign{FlexStart, FlexEnd, Stretch}` 并透传 Taffy；回归 `align_self_tri_state`（flex-start / flex-end / stretch=撤销 各就位） |

生成的 `native-styles.tbl` 未手改——样式仍从 `ui/src/styles.css` 编译。

### 15.3 验收

- `--shot-app-full`：`find_geometry PASS panel=896,104 1240x243 texts_inside=5 first_y=143`。
- 出图 `target/shot-1022-fix/find-crop3.png`：统一圆角搜索框（内无第二层框）、左对齐
  描边胶囊、图标行与底部「按行匹配 · 不支持跨行」提示；对照修复前 `app-find.bmp`。
- `cargo test --offline --release --lib` → 428 passed / 0 failed / 1 ignored（本批 +3）。

### 15.4 血训：POC 的 UI 源在主工作树，工作树里的 `ui/src` 只是镜像

`app-full-entry.js` 用 8 条**绝对路径** import 主工作树 `te/ui/src`（`App.vue`、
`MessageBox.vue`、`find/engine`、`bridge/client`、`msgbox`、`stores/{documents,settings,ui}`），
bundle 是 `node tools/build-ui.cjs` 的构建产物（gitignore）。也就是说：只改
`.worktrees/gui-renderer/ui/src`，**应用里一点变化都不会有**（本批曾因此白改一轮）。
三处 UI 修正最终都落在 `D:/cache/code_agent/workspace/te/ui/src` 后重建 bundle，再同步
回工作树镜像；`native-styles.tbl` 也从主工作树 CSS 重新编译。以后改界面前先确认改的是
不是这一份。

---

## 16. 问题⑬：菜单移出不关——事件链缺了「进入/离开」这一段

### 16.1 根因

宿主 `refresh_hover` 每次指针移动都算 hover 链，但只把结果塞进指针状态供 `:hover`
样式使用，**从未把 `mouseenter`/`mouseleave` 派发给 JS**。MenuBar 里
`@mouseenter="hoverSwitch"` 写了却永远不触发；`<nav>` 上也没有「移出菜单区」的收尾，
于是菜单只剩三条关闭路径：再点标题、点外部、Esc。用户「鼠标移走还挂着」是必然。

### 16.2 交互定案（2026-10-22 修订）：对齐 Element UI 水平菜单

原定案（点击开合 + 开着时悬停切换 + 移出关闭）被用户否掉：真实诉求是
「悬浮标题就展开、移走关闭、能一路移进二级菜单」。修订后**全面对齐 Element UI
水平菜单语义**：

- **悬停标题即开**（`mouseenter` → `hoverOpen`），已开其他菜单则直接切换；
- **点击仍可开/收**（兼容鼠标习惯，也是 Element 的既有路径）；
- **指针离开菜单区收起**——下拉/子菜单都是 `<nav>` 的后代，hover 链包含 nav，
  移入不会触发 `mouseleave`，仍不需要宽限定时器；
- 真正阻断二级菜单的**不是缺少宽限定时器**，而是 hover 命中读了未解析的 live 树
  （CSS `z-index`/`display` 不在其中），下拉越出 nav 矩形即 miss、nav 立刻收到
  `mouseleave`——根因与修复见 §18.2。修好命中后，4px 级别的空隙/重叠完全由
  hover 链状态兜住，无需定时器。

### 16.3 落地

| 位置 | 改动 |
|---|---|
| `src/appshell.rs` | `hover_path`（根→叶链）+ `hover_chain_events`（链差集：离开从叶到根、进入从根到叶，浏览器语义）+ `dispatch_hover_chain` → `chrome.tap_batch`；`refresh_hover` 链变化时派发；`CursorLeft` 也走 `refresh_hover`（指针移出窗口 = 离开 nav）。**2026-10-22 修订**：命中与链构造改用 compose 缓存的**解析副本** `chrome_hit_tree`（§18.3） |
| `ui/src/components/MenuBar.vue` | `<nav @mouseleave="closeMenu">`；`closeMenu` 立即置 `openId=null`。**不用 setTimeout**：原生壳 `host-shims.js` 的 `setTimeout` 是计数桩（只计数，回调永不执行），宽限关闭会静默失效。**2026-10-22 修订**：`hoverSwitch` 改 `hoverOpen`——没有菜单展开时悬停也直接展开 |

### 16.4 验收

- 单测 `hover_chain_diff_keeps_shared_ancestors`（公共祖先不重复派发）与
  `hover_path_is_root_first`（链序）；本批 +2。
- 帧 23 的链路检查 `menu_hover PASS（悬停切换 + 移出关闭）`：
  ① 打开第 6 个菜单（帮助）→ 指针移到第 1 个标题 → 树里出现「新建」（已切到文件菜单）；
  ② 指针跳到编辑区 (1080,700) → `.dropdown` 节点消失。
- **2026-10-22 扩展（§18.4）**：该检查扩为五段（悬停即开 / 悬停「最近的工作区」展开
  子菜单 / 移入子菜单不收起 / 移出关闭），并新增第 25 帧 `menu-sub` 视觉留档。
- 断言走的是真实 `refresh_hover → tap_batch → Vue 重渲染 → ops 回写树` 全链，不是
  「CSS 猜测定论」。

---

## 17. 问题⑭：窗口按钮墨迹不居中——居中盒子 ≠ 居中字形

### 17.1 根因

标题栏三枚按钮是 Unicode 字形 `–` `□` `✕`。布局把它们当普通文本：文字从**内容原点**
开始落墨，`justify-content:center` 只保证「盒子」居中，字形的 advance width 与 ink bbox
都不参与计算；再叠加字体回退（三个字符可能来自不同字体）宽度与基线各不相同，结果就是
墨迹整体偏左、彼此大小不一。悬停底铺满整个 46×44 逻辑槽位，观感就成了「按钮不在阴影
中间」。

同一 `app-base` 帧的像素实测（200% DPI，物理 px）：

| 按钮 | 按钮中心 | 修复前墨迹中心（`reg23`） | dx | 修复后墨迹中心（`final3`） | dx |
|---|---|---|---|---|---|
| 最小化 | 1930 | 1892.5 | **−37.5** | 1929.5 | **−0.5** |
| 最大化 | 2022 | 1985.0 | **−37.0** | 2021.5 | **−0.5** |
| 关闭 | 2114 | 2080.5 | **−33.5** | 2113.5 | **−0.5** |

旧墨迹的 ink bbox 高度也各不相同（2 / 13 / 20 px），正是「三个字符来自不同字面」的
直接证据。

### 17.2 落地

- `ui/src/App.vue`：三枚按钮内容改为内联 `<svg viewBox="0 0 16 16">`——最小化
  `M3.5 8h9`、最大化 `rect 3.5,3.5,9×9 r1`、关闭两条对角线；`fill=none`、
  `stroke=currentColor`、`stroke-width=1.2`、圆头线帽，与 Fluent/Windows 系图标同构。
- `ui/src/styles.css`：`.window-controls button svg { width:16px; height:16px; flex-shrink:0; }`，
  给 SVG 确定尺寸并在按钮内由 flex 居中；重新编译 `native-styles.tbl`（该选择器落在
  第 32 行）。渲染器对 `<svg>` 原生支持 `viewBox` + `path/rect`（`crates/crabpad-runtime/src/vline/svg.rs`），
  零新通道。
- 悬停底仍是整槽 `var(--hover)`，关闭键悬停 `#ff5f57`（其他桌面端惯例）；改的是图标
  本身，不是把底缩小去迁就字形。

### 17.3 验收与像素闸门

- 新增 `shot_window_icons_defect`（第 0 帧 app-base）：
  - 从树里取 `.window-controls` 的**三个 button 子节点**（不用「容器宽 ÷3」推算——
    用户看到的悬停底就是 button 矩形），每个按钮内缩 4px 扫墨迹；
  - 墨迹中心 x 必须落在该**按钮**中心 ±2 物理 px 内；没有墨迹直接判「图标未画」，
    不允许静默通过；
  - **首版假红**：最右按钮紧贴 2px 窗口描边（`x=w-2..w-1`），不内缩会把描边当墨迹、
    把中心拉偏 17px。内缩后三钮全绿。
- 实测（200% DPI，物理像素）：最小化 1929.5 / 最大化 2021.5 / 关闭 2113.5，按钮中心
  1930 / 2022 / 2114（dx 均 −0.5）；墨迹纵向中心 42.5 vs 标题栏中线 44（≈0.75 逻辑 px，
  低于 1px 可辨阈）。
- 留痕：`shot-app: window_icons PASS（三钮墨迹居中 ±2px）`，出图
  `target/shot-1022-fix/titlebar.png`。

---

## 18. 问题⑮：二级菜单不可达——命中读错树 + 子菜单落回父下拉下面

### 18.1 现象与取证

用户原话：「菜单悬浮并没有展示菜单，但是鼠标移走却关闭了点击打开的菜单，导致我无法
选择二级菜单」。修复前的结构断言原样复现（`target/shot-1022-menu-repro`）：

```
menu_hover FAIL hover_switch=true leave_close=true hover_open=false
                 submenu=false submenu_enter=false leave_close_after_sub=true
```

逐项读法：悬停切换有效、移出关闭有效，但**悬停标题不会开**；点击打开后下探到
「最近的工作区」找不到可见子菜单，且指针刚离开 nav 矩形菜单就关。诊断打印出子菜单
矩形 `x=193`——父下拉右缘在 603，子菜单整个压在父下拉的**内部**（z-index 1 < 60），
既看不见也点不到。

### 18.2 两层根因

1. **命中与绘制读的不是同一棵树**：compose 先 clone 再 `resolve_native_styles`，绘制、
   布局、层叠全用解析副本；`refresh_hover` 却拿 **live 树**做 `hit_test_deep`。live
   树只有 class/内联样式，没有 CSS 计算出的 `z-index`/`display`——下拉（z-index 60）
   不被认作抬升层，指针一越过 nav 矩形就 miss，hover 链清空，nav 立刻收到
   `mouseleave` → 菜单关闭。用户看到的「移走就关、二级够不到」是同一个根因。
2. **百分比内缩未被求值**：`.submenu { left: calc(100% - 4px) }`。`cssrules` 对
   `left/top/right/bottom` 的百分比不求解（`resolve_value_vp` 轴为 None），整条落回
   `left:auto`，子菜单被排进父下拉的内容流，叠在 z-index 60 的父层下面。改用
   `left:100%; margin-left:-4px` 后百分比作为 `left` 直接可解，子菜单贴到父下拉右侧。

### 18.3 落地

| 位置 | 改动 |
|---|---|
| `src/appshell.rs` | compose 末尾把解析副本存进 `chrome_hit_tree`；`refresh_hover` 的命中与 `hover_path` 都改读它。合成指针 `shot_point` 每步重建 layout 并刷新命中树（帧内 `chrome_layout` 会滞后一步） |
| `ui/src/components/MenuBar.vue`（主工作树） | `hoverSwitch` → `hoverOpen`：`mouseenter` 即 `open(id)`（已开别的菜单直接切换）；点击开/收保留；`<nav @mouseleave>` 仍负责收起 |
| `ui/src/styles.css`（主工作树） | `.submenu` 改 `left:100%; margin-left:-4px;`；`native-styles.tbl` 从主工作树 CSS 重编（696 条解析 / 674 条入表） |

bundle `app-full-bundle.cjs` 重建（442,058 B），工作树镜像同步。

### 18.4 验收

- `cargo test --offline --release --lib` → **428 passed / 0 failed / 1 ignored**；
  release 构建零警告。
- `--shot-app-full target/shot-1022-menu-visual` → **25 帧 `fails=0`**，
  `menu_hover PASS（悬停切换 + 移出关闭）`、新增 `menu_sub PASS=true`。
  五段检查：悬停标题即开 → 移出关闭 → 悬停再开 → 悬停「最近的工作区」子菜单出现在
  父下拉右缘之外 → 移入子菜单不收起且 hover 命中子菜单节点 → 离开关闭。
- 打包 32.6 MB，包内 `target/dist-app/crabpad-vline/crabpad.exe --shot-app-full` 复跑
  25 帧同样 PASS。
- 目视：`target/menu-sub-crop.png`（暗色主题，子菜单 `ws-fixture` 贴在「最近的工作区」
  右侧，与父下拉 4px 重叠）。

### 18.5 教训

1. **绘制与命中必须消费同一份解析结果**。凡是命中/层叠依赖的 CSS 属性
   （`z-index`/`display`/`pointer-events`），必须从解析副本取；live 树不含计算样式。
2. **合成输入的帧内状态有一步滞后**：`chrome_layout` 是上一帧产物，`shot_point`
   每次移动后必须重建 layout + 命中树，否则断言的是旧几何。
3. **百分比 inset 在 `calc` 里可能整条失效**（静默退化成 `auto`）；需要偏移时优先
   `left:100%` + `margin-left`，让百分比本身直接可解。
4. **原生百分比以内容盒为基准，Chromium 定位元素以 padding box 为基准**：`left:100%`
   下子菜单左缘比 Chromium 的预期内缩约 9 逻辑 px。闸门容差按「不许整个压回父下拉」
   设（24 物理 px），不能按像素级对齐设。
5. **假阳性断言**：首版「移入子菜单」实为指针落在子菜单中心，而当时子菜单与父行重叠，
   hover 命中父行也算过。断言必须先验几何（在父下拉右缘之外）再验 hover 归属。
6. 文案键是 `最近的工作区`（带「的」），测试按错标签会「找不到行」而误判功能缺失。

---

## 19. 问题⑯：跨文件查找弹窗「全透明 + 输入框没有光标」（2026-10-22，第八批）

**现象**：用户截图并描述两点——面板整体像透明的（编辑器行号/文本/当前行色带压在面板
上），点输入框没有光标、不能打字；随后要求重做视觉并参考优秀案例。

**根因（一个几何根因 + 三个焦点/输入契约缺口）**：

1. **编辑器层视口上缘取错**（透明与不可点的共同根因）。`editor_rect_from` 原上缘 =
   `.tabbar-row` 底缘；`.sif-panel` 在 `.editor-stack` **之前**占流内高度 → 编辑器层
   从面板内部开始，Monaco 行号/文本/当前行色带整层盖在面板上。面板底色画在 chrome
   base 层，所以视觉上「面板全透明」；点击命中同样先落到编辑器层，输入框拿不到鼠标焦点。
   修复：上缘改取 `.editor-stack` 的 top；stack 不在场（占位 chrome 档）回退标签条底缘。
   回归断言在 `editor_rect_never_falls_back_to_titlebar` 第三段（`sif-panel` +
   `editor-stack` 同场 → 视口 y = stack.y）。
2. **程序性聚焦走了假 DOM 不支持的 `querySelector`**：`focusPattern()` 用
   `rootEl.querySelector('input.sif-pattern')`，原生假 DOM 没有选择器语义 → 打开面板
   时 focus 永远落空。修复：模板 ref `patternEl` 优先（浏览器下两者等价）。
3. **Enter 提交用 `instanceof HTMLElement`**：假 DOM 无 HTMLElement 基类，恒 false →
   回车不触发查找。改 `tagName` 判定（与原生约束同款）。
4. **动态 `:class` 只进 Rust 树、假 DOM 的 `className` 不快照**：`patchProp` 对 `class`
   追加 `node.__className` 同步，`VLINE.inputs` 探针才能按类名定位输入框。

**设计重做（Impeccable + 公开案例调研）**：

- 信息架构改**三行标签组**：查找 / 替换 / 目录+过滤。依据 JetBrains「Find in Path」把
  Find/Replace/Scope/File mask 分组、VS Code 搜索视图「输入 + 选项按钮组 + 结果树」的
  惯例；原先第二行塞进「替换 + 目录 + 根目录 + 浏览 + 过滤」五组控件，长占位直接互相
  挤压（截图里过滤占位被裁成半句）。
- 结果保持文件分组：文件名 + 相对查找根目录 + 命中数 + 行号/命中行 `<mark>`；空态单行
  「未找到匹配」。
- 焦点环 = border + box-shadow（原生 CSS 子集不绘制 outline），`#0a84ff` + 22% 扩散；
  输入框 hover 只提亮边框。
- 头部 `.sif-status` 常驻 `flex:1` 占位把 × 推到右缘——原生 `parse_px("auto")` 把
  `margin:auto` 归零，`margin-left:auto` 不可用。
- `.btn.primary:disabled` 增 `opacity:.45`：旧样式只改文字色，深色主题的近白主按钮
  禁用后看起来仍可用。
- 面板 9/12/10、行距 7、控件高 28、圆角 7（输入）/6（按钮），全部走主题变量。
- i18n 新增 `sif.replaceHint`（中：替换前自动留底备份 / 英：Originals are backed up
  before replacing）。

**验证**：

- 宿主 `cargo test --offline --lib` **432 passed / 0 failed / 1 ignored**；
  `cargo check` 零警告。前端 `npm test` **83/83**。
- `--shot-app-full` 连跑 3 次（`target/shot-1022-sif28/29/30`）均 `done fails=0`；
  28 帧含 `app-sif-open`（focus + caret）、`app-sif-typed`（输入 tools 后宿主/JS/paint
  三端一致）、`app-sif-closed`（面板/焦点回收）。
- 终态帧 `target/shot-1022-sif32/app-sif-open.png`：面板不透明、× 在右缘、聚焦输入有
  蓝色环与光标、三行分组清晰、禁用主按钮已变灰。
- `native-styles.tbl` **686 条**（+1 `.btn.primary:disabled`）；`app-full-bundle.cjs`
  **434.8 KB**（`.sif-status` 常驻后必须重打 bundle，只改源码不重打等于没改）。

**冒烟设备血训**：`shot_point` 现在同时重建布局（新 helper `shot_relayout_chrome`）——
只更新 hover 不重算布局时，新出现的行在 `chrome_layout.rects` 里没有 rect，
`shot_find_menu_has_sub` 会误报缺行（`menu_sub` 第二条假失败根因）；`menu_sub` 臂在帧首
`pump_bridge()` 排空 recentFiles/recentWorkspaces 回包，避免回包重渲染落在拍摄帧内，
拍出「标题 open、下拉未绘」的过渡帧。三连跑证明抖动已消。

## 20. 问题⑯ 续：单行浮卡渐进披露 + 注释节点吞 gap（2026-10-22，第九批）

**用户要求（逐条）**：弹窗不得覆盖/推挤文本；输入后查询按钮必须可用；默认只展示查找，
替换由图标唤出；文件夹内查找同一套渐进披露；面板太宽不美观；按三张参考图中的第一张
（深色浮动消息搜索条：放大镜 + 占位 + 0/0 + 上下导航 + 历史 + × + 关闭键帽）重做。

**落地（对齐参考图一，收敛为项目形态）**：

- 结构：`.sif-panel`（560 逻辑 px 上限、padding 10、radius 14、modal 阴影）内含
  ① `.sif-bar` 主行——静态 SVG 放大镜 + `.sif-pattern` + `.sif-count`（0/0 / …）+
  Aa/整词图标开关 + 分隔线 + `.sif-replace-toggle` 交换图标 + `.sif-go` + `.sif-close`；
  ② `.sif-replace-row`（v-if，默认不存在）——替换输入 + 替换按钮，唤出后焦点自动转入；
  ③ `.sif-scope`——目录 chip + 状态；④ `.sif-scope-edit`（v-if）——目录/过滤。
- 参考图一的「上下导航/历史」在跨文件查找语义下没有对应动作（结果是文件树而非单文档
  命中序列），不画死按钮；对应能力由结果树与命中行跳转承载。
- 禁用态从「灰掉的实心白钮」改为描边幽灵钮（两档形态差异），空关键词时 `.sif-go`
  仍可见但不抢焦点；输入即变实心白。
- 关闭钮/交换钮/放大镜均为静态 SVG，走 insertStaticContent → dom-ops 解析路径（现居 `renderer-ops.js`）
  （不依赖 patchProp）。

**P0 布局根因（本批最通用的一条）**：`v-if` 关闭分支留下注释锚点，假 DOM 把注释建成
零尺寸元素参与 taffy 布局——`.sif-panel` 的 `gap:8px` 对每个注释照收一份，默认态多出
56 物理 px 空白（面板 292→180 物理 px，即 146→90 逻辑 px）。修复：`create_nodes` 对
`Kind::Comment` 直接返回 None（不建盒、不参与 gap/对齐），新增回归单测
`comment_nodes_do_not_consume_flex_gap`。影响面是全部使用 `v-if` 的 flex 容器，不限于 SIF。

**验证**：

- 宿主 `cargo test --offline --lib` **433 passed / 0 failed / 1 ignored**；
  `native-styles.tbl` **707 条**；`app-full-bundle.cjs` **439.8 KB**
  （build-id `e19fb49+2026-10-22T03-11-00-239Z`）——UI 改完必须重打 bundle + 重编样式表。
- `--shot-app-full` **29 帧**新增第 27 帧 `sif-replace`（真实点击替换图标 + 目录 chip，
  两处渐进展开）：断言替换行在关键词行下方、替换输入已聚焦、图标 `on` 态、目录编辑
  在场且输入高度 > 0；`sif-closed` 顺延第 28 帧（面板/焦点回收）。
  终跑 `target/shot-1022-final`：`fails=0`，`sif_open / sif_typed / sif_replace /
  sif_closed` 全 PASS，`menu_sub PASS=true`，`chrome_diag.error=""`。
- 几何实证：面板 1120 物理 px 宽（=560 逻辑 @dpi2），编辑器 stack 顶缘未变——浮层不
  占流内高度，文本不被推下；点击卡片外编辑区仍可落点。
- 打包：`tools/package-app.ps1` → `target/dist-app/crabpad-vline/` 32.7 MB +
  `crabpad-vline.zip` 17,831,811 B；MD5 exe `6ee0dfed...`，zip `14ff3b66...`。

**血训**：① 原生 flex 的「空白」优先怀疑**不可见节点仍在布局**（注释/占位），不要先调
gap/padding；② 静态 SVG 在假 DOM 走 insertStaticContent 旁路，`patchProp` 断点永远不
命中，图标「有元素无属性」只能从 dom-ops 解析器（现居 `renderer-ops.js`）查；③ 断言「按钮可用」要看两个态：
禁用=描边幽灵、可用=实心主色——只断言 disabled 属性会漏掉「看起来仍像禁用」的回归。

## 21. M3.4 容器滚动 + 圆角/失焦描边 + SVG 填充（2026-10-22，第十批）

本批处理「剩余未修」清单：M3.4 设置弹窗滚不到底（最高优先）、DWM 圆角、失焦窗口
描边、SVG `fill`、以及 §12.4 的账目澄清。`<img>` 纹理按约定仍阻塞（需新增解码 crate）。
（该挂账已由 §22 第十一批清偿。）

### 21.1 M3.4：容器滚动——内容能动了，命中与裁剪跟上

**根因**：布局只有「整树一个滚动偏移」的概念（编辑器层用），没有**按容器**登记
滚动范围；`.modal-body` 的 `overflow-y:auto` 在原生侧退化为 `overflow:hidden`，
3939 物理 px 的设置内容被裁在 974 px 视口里，滚轮事件也没有目标容器归属。

**契约（三层，缺一层就会出现「看得见点不到」）**：

| 层 | 落点 | 语义 |
|---|---|---|
| 登记 | `VLayout::scrolls_y` / `scroll_ranges` | 只有 `overflow-y` 为 auto/scroll 且内容超出的节点成为容器；`ScrollRange{client_h, content_h}`，client 取 content-box 高（减上下 padding） |
| 移动 | `VLayout::apply_scroll` | 布局完成后把偏移量**加到容器全部后代的 rect**；容器盒本身不动（只吃祖先偏移），滚内容不滚盒子；点外祖先不随子容器滚动 |
| 命中/裁剪 | `child_clip_rect` + clip-aware `hit_test(_deep)` | 裁剪矩形上缘 = `rect.y + padding.top`（不是 `rect.y`）；落在裁剪区外的后代不参与命中，避免「滚出去的按钮还能点到」 |

事件侧：`AppShell::nearest_scroll_container` 从命中点向上找最近的已登记容器，
`wheel_scroll` 按行高换算、钳位 `[0, content_h - client_h]`，仅在有变化时置脏。
chrome 与 overlay 各有一套 scroll/range 表（弹窗内容在 overlay 树），换层时
`reset_overlay_scroll` 清零，避免下次打开沿用上次偏移。

**验收（`--shot-app-full` 新增第 29/30 帧）**：

- `settings-open`：`.modal-body` 已登记且 `content 3939 > client 974`、初始偏移 0、
  至少存在 `.settings-section`。
- `settings-scrolled`：在 `.modal-body` 中心投滚轮（-60 行）后断言
  `off == max == 2965`（±1.5）、末组尾部 `last_bottom=1268 == view_bottom=1268`、
  首组完全滚出上沿（`first_bottom=-1479 < view_top=294`）、footer 不随内容移动。
- 出图目视：open 帧 = 编辑器设置顶部（字体/字号/主题）；scrolled 帧 = 快捷键列表
  尾部（行注释…自动换行）；两帧弹窗标题与底部按钮固定不动。
- 帧总数 **32**（步序号 0..31，`settings-open`/`settings-scrolled`/`done` 是
  29/30/31），本批收口后对**最终 release 二进制**重跑终图 `fails=0`
  （`target/shot-batch10-final`，日志 `target/shot-batch10-final.log`）；宿主
  `cargo test --offline --lib` **441 passed / 0 failed / 1 ignored**。

**血训**：① 冒烟断言必须读**解析后**的树取 `padding`——源码树未套 CSS/DPI，
padding 恒 0，视口底会少算 4 物理 px（曾据此假报「末组越界」）；② 滚动后的
「末组完整可见」对大分组（1892 px）不可能成立，正确口径是**到达内容底 + 尾缘对齐
视口底 + 首组滚出**；③ 上下 padding 参与裁剪边界，`body_rect.y + client_h` 的旧
口径天然错 padding.top。

### 21.2 DWM 圆角与失焦描边

- **圆角**：无边框（`decorations(false)`）窗口在 Win11 不会自动圆角。建窗后调用
  winit 封装 `WindowExtWindows::set_corner_preference(CornerPreference::Round)`
  （内部 `DwmSetWindowAttribute(DWMWA_WINDOW_CORNER_PREFERENCE=33)`）交回 DWM 裁剪；
  零新依赖、零新 windows-sys feature，Win10/旧系统该属性被忽略不影响启动。
- **失焦描边**：新增纯函数 `frame_rgb_state(border, text, surface, focused)`——
  聚焦时维持 §13.1 的 `frame_rgb`（向 `--text` 混 45%），失焦时把该结果再向
  `--surface` 退 45%（边界仍在、对比变弱，对齐 Windows 失活窗口惯例；最大化本来
  不画）。渲染与 shot 像素断言共用同一函数，避免「画一个色、断言另一个色」。
  单测覆盖三底座：失焦色与聚焦色不同、light 下与白色差 ≥30 档、dark 下仍高于底色
  ≥20 档、`focused=true` 必须等于 `frame_rgb`。**口径依据（业界惯例）**：Windows
  自己就把活动/非活动窗口配色分成两套（DWM `AccentColor` / `AccentColorInactive`），
  合成式 WM 同样成对（labwc `window.active.border.color` vs
  `window.inactive.border.color`），VS Code 也有 `window.activeBorder` /
  `window.inactiveBorder` 这对 token——即「失焦只降边界对比、不换色相、不隐藏边界」，
  与本函数的「同色向 `--surface` 退 45%」一致。
  真机取像（`target/screen-shot.ps1` 对打包 exe，2160x1440 @ 200%）目视：
  `target/shot-live/corner-tl.png` 左上角四分之一圆弧由 DWM 裁出、客户区外即桌面，
  圆角链路生效（off-screen shot 不经过 DWM，不能用来验证这一项）。

**真机复核顺带抓到一条潜伏缺陷**：`WindowEvent::Focused` 原本只置
`window_focused` + `sync_blink_gate()`，**从不 `request_redraw()`**——而失焦后闪烁帧
全被门控停掉，于是新算的失焦色永远等不到下一次 compose，「失焦变浅」写了也不会上屏。
修复 = 该分支改调 `request_redraw()`（内部已含 `mark_dirty` + `sync_blink_gate`）。

**焦点态屏幕真值探针**（`target/unfocus-probe.ps1`，第二个实例当焦点窃贼、挪到
60,60 不遮采样点；`DWMWA_EXTENDED_FRAME_BOUNDS` 取可见边界后逐像素采上/左缘 8px）：

| 状态 | 上缘前 8 物理 px | 左缘前 8 物理 px |
|---|---|---|
| focused | `444444 454545` 后接 `FFFFFF…`（内容） | `444444 444444` 后接 `F5F5F7…`（chrome） |
| unfocused | `E6EEF1` ×8 | `E7EAEA` ×8 |
| refocused | `B7B7B7 B7B7B7` 后接 `FFFFFF…` | `AEAEAE AEAEAE` 后接 `F5F5F7…` |

对**打包产物**（`target/dist-app/crabpad-vline/crabpad.exe`，收口复跑）同法再测一轮：

| 状态 | 上缘前 8 物理 px | 左缘前 8 物理 px |
|---|---|---|
| focused | `B2B2B2 B2B2B2` 后接 `FFFFFF…` | `AAAAAA AAAAAA` 后接 `F5F5F7…` |
| unfocused | `B7B7B7 B6B6B6` 后接 `FFFFFF…` | `B0B0B0 B0B0B0` 后接 `F5F5F7…` |
| refocused | `B2B2B2 B2B2B2`（与首轮一致） | `AAAAAA AAAAAA` |

结论两条：① **焦点迁移确实触发重绘**（最外 2px 描边带随状态变化、且再聚焦回到同
一数值，全程无人工输入），这正是上面那条修复的验收；② 屏幕取色的**绝对值既不可
与渲染器口径直接比对，也不可跨轮次直接比对**——最外 2px 被 DWM 自己的窗口边框与
圆角阴影合成过（渲染器口径的 light 描边是 `8D8D90`，屏幕上读到 `444444` 或 `B2B2B2`
都取决于 DWM 混合），所以描边色的**数值**闸门只能留在 off-screen shot（`edge_ok`）
里；屏幕探针只承担两条判据：**方向**（light 底座下失焦一律向 `F5F5F7` 退，即更浅、
对比更弱）与**状态可复现**（focused ↔ unfocused 往返后回到原值）。

### 21.3 视觉告警：`.preview-body blockquote` 去掉左侧色条

Impeccable 检测器报 `side-tab`（`border-left` 单边强调条）。改为安静的填充引用卡：
`background rgba(0,122,255,0.06)` + 1px 同色系边框 + 8px 圆角，不再用左边线制造
「标签页」观感。真源在主工作树 `ui/src/styles.css`，随后重编
`crates/crabpad-runtime/src/vline/native-styles.tbl`（**707 条**）。

### 21.4 SVG `fill`：扫描线填充，与描边共享几何

`crates/crabpad-runtime/src/vline/svg.rs` 原先只把 path/circle/rect 变成描边线段，`fill` 非 none 的形状整个
不画。重写为两通道：

- **几何**：`flatten_path` 把 M/L/H/V/C/Q/S/T/A/Z 展平成 `Polyline{points, closed}`
  （曲线/弧 16 段），描边与填充共用，避免两套路径解析漂移；circle/ellipse/rect/
  line/polyline/polygon 统一进同一表示。
- **填充**：设备坐标建边，逐物理扫描线（`y = row + 0.5`）求交、按 x 排序，**奇偶
  规则**取区间，发 `QuadInstance::solid` 单行矩形，最后按元素 rect 钳位。默认值按
  SVG 规范：根 `fill=black`、`stroke=none`、`stroke-width=2`；颜色支持 `none`/
  `transparent`/`currentColor`/`#rgb(a)`/`#rrggbb(aa)` 与 black/white/red/green/blue/
  gray/grey。Lucide 图标全部显式 `fill="none"`，视觉零漂移。
- 单测 +6：子路径闭合、闭合方块填满 16 行、两个同心矩形中行出现**两段**（奇偶留洞）、
  颜色属性/继承、`fill=none` 只描边、`stroke=none` 只填充。

### 21.5 与上批账目的差异

- §11.6 最大化「界面在屏外」**改判假阳性**（客户区 = 工作区，多出的是不可见缩放框，
  见该节实测表），不做最大化特判。
- §12.4：SVG `fill` 已修；`draw_segment` 与 select `▾` 经复核**早已实现**，从缺口
  表移除；`<img>` 纹理仍阻塞待裁决。

### 21.6 收口复验（失焦重绘修复之后，2026-10-22）

失焦重绘那条改动落在 `src/appshell.rs` 之后，全部闸门对**最终二进制**重跑一遍：

- `cargo test --offline --lib`：**441 passed / 0 failed / 1 ignored**（11.81s）。
- `cargo build --release --offline` → `target/release/gui-poc.exe`（13:36）。
- `--shot-app-full target/shot-batch10-final`：**32 帧全出图、`fails=0`**，其中
  `settings_scrolled off=2965/2965 view=[294.00,1268.00] first_bottom=-1479
  last=[-624,1268]` PASS。
- `tools/package-app.ps1` 产出的 `target/dist-app/crabpad-vline/crabpad.exe` 与
  上面那个 release 二进制 **cmp 逐字节相同**（打包 exe = 冒烟 exe，非二次编译），
  `Data\` 只有 `portable.marker`（真机探针跑过之后没留任何会话/缓存文件）。
- 人工测试包（本批交付物）：
  | 产物 | 字节 | MD5 |
  |---|---|---|
  | `target/dist-app/crabpad-vline/crabpad.exe` | 15,512,576 | `d0b48d2e72353fef31650b662252ce34` |
  | `target/dist-app/crabpad-vline.zip` | 17,842,347 | `43caf0cfdaec19b132410935975c743c` |
  | `app-full-bundle.cjs` | 450,339 | `d357f4865403eb1dec5bf66610f63639` |
  | `chrome-bundle.cjs` | 221,885 | `06d31adef538310a5d36177eea51754d` |
  | `app-bundle.cjs` | 185,266 | `93c1addbebcd01e68d089cff9f71a02e` |
- 临时探针 `target/unfocus-probe.ps1` / `target/win-enum.ps1` 留在 gitignore 的
  `target/` 下，不进主干（遵守「诊断期代码收尾清理或门控化」）。

---

## 22. `<img>` 纹理通道：四解码器 + 后台装载 + 图像图集（2026-10-22，第十一批）

§12.4 挂账、§21 开篇唯一剩余缺口——「`<img>` 纹理按约定仍阻塞（需新增解码 crate）」。
用户放行原话：「可以添加，添加最优的包」，选型交给我。本批把 `<img>` 从「解析出 src、
画不出像素」打通到 **src → 磁盘/内联字节 → 解码 → 内禀尺寸 → 布局 → 内容盒 → 图集 →
GPU 上屏** 的完整七环，并给出真机可验的出图断言。

### 22.1 依赖选型：四个专用编解码器，不引 `image`

| crate | 版本 | 许可（本地 `Cargo.toml` 实测） | 职责 |
|---|---|---|---|
| `png` | 0.18.1 | MIT OR Apache-2.0 | PNG 全色型（灰度/RGB/调色板/RGBA + 8/16bit），`png_to_rgba` 统一收口到 RGBA8 |
| `zune-jpeg` | 0.5.15 | MIT OR Apache-2.0 OR Zlib | 基线 JPEG（SIMD 后端，`image` 的 JPEG 解码本尊就是它） |
| `image-webp` | 0.2.4 | MIT OR Apache-2.0 | WebP lossy + lossless（含 VP8L） |
| `gif` | 0.14.2 | MIT OR Apache-2.0 | GIF 首帧 + 子矩形帧偏移回贴 |

**为什么不选 `image`**：① 它把 tiff/avif/exr/dds/tga 等本产品根本不认的类型连同
光栅化后端一起拖进来（依赖图 40+ crate），而我们只要「嗅探魔数 → 四种格式」；
② `image::open` 走 `ImageReader` 泛型探测，特性开关一变行为就漂，四个专用 crate
各自一个入口函数、口径写死在自己代码里；③ 体积实测可控——release exe
15,512,576 → **16,247,296**（**+734,720 B ≈ +717 KB，+4.7%**）。
传递依赖全部由这四个 crate 独占拉入（`Cargo.lock` 反查：`flate2`/`fdeflate`/
`crc32fast`/`miniz_oxide 0.9.1`/`adler2`/`simd-adler32`/`zlib-rs`/`weezl`/
`color_quant`/`zune-core`/`byteorder-lite`/`quick-error` 的**唯一**使用方就是它们），
许可同族（MIT/Apache-2.0/Zlib/0BSD，无任何 copyleft）——随包分发只需保留版权声明。
四个 crate 在离线镜像（rsproxy/tsinghua）都已缓存，`--offline` 全链路可构建。

### 22.2 `src/render/image.rs`（新模块，1730 行）：解析、闸门、解码

**src 形态（`resolve_src` src/render/image.rs:228）**——覆盖前端真实产出，不是「理论上
够用」：`data:` base64 与百分号转义两种载荷（`resolve_data_url`:349 / `pct_decode`:169，
非法转义按字面保留——裸 `%` 是合法 Windows 文件名字符）；绝对路径 `C:\`、`\\host\share`、
`/dir`；`file:///C:/…`（host 只接受空与 `localhost`，`path_from_file_url`:301）；
**宿主虚拟主机** `https://app.local/plugins/<id>/icons/x.svg` —— 老架构由 WebHost 做
磁盘映射，本渲染器没有 WebHost，映射规则在此重建（取 host 后路径段，依次试三候选基目录）；
相对裸路径同规则。**scheme 白名单**（data/file/http/https）：白名单外一律 `None` 而不是
降级成路径——否则 `ftp://host/a.png` 会被静默解释成 `<数据根>\a.png`，读错文件且不报错；
外网 host 也一律拒绝（本渲染器不联网，把 CDN URL 当本地文件读是错误行为）。
相对路径的 `..` 组件直接拒绝（`absolute_or_base`:327），锚定顺序 `candidate_bases`:365 =
**数据根 > `exe\assets` > exe 同目录**（遵守「静态资源外置随包」约定，不内嵌）。

**闸门（src/render/image.rs:31-47，全部有单测）**：`MAX_FILE_BYTES` 32MiB（`read_bounded`:752
超限即断，不给 OOM 机会）、`MAX_EDGE` 4096 单边、`MAX_PIXELS` 1200 万
（`check_dims`:382 用 `checked_mul` 语义防「单边合规但总量爆表」，如 5000×5000）、
`MAX_STORE_BYTES` 64MiB（超了按 LRU 淘汰整槽）、`MAX_ATLAS_SIDE` 1024
（`fit_asset`:657 等比收缩，绝不放大）、`MAX_DATA_URL_CHARS` 64MiB、`MAX_SVG_BYTES` 1MiB。

**格式判定不信 MIME**：`sniff`:98 读魔数（PNG/JPEG/WEBP/GIF + SVG 文本启发式
`is_svg_text`:118）——`data:` 的 MIME 是前端手写的，写错是常态，字节才是真值。

**失败也占位**（`ImageStore`:786 的 `SlotState::Failed`）：前端每次重渲染都会把同一张坏图
的 `src` 再推一遍，没有 Failed 槽 = 每个坏图无限重复「解析→读盘→解码」，磁盘与 CPU 白烧。

### 22.3 线程契约（AGENTS 规则 10「UI 线程只渲染」）：登记 / 装载 / 上屏三层分立

| 层 | 落点 | 语义 |
|---|---|---|
| 登记 | `crates/crabpad-runtime/src/vline/tree.rs:565-579`（`resolve_node_family`） | **唯一**登记点：解析期见到 `img[src]` 即 `note_src` 入队，同时 `intrinsic_of` 取已解码内禀尺寸补全。绝不在 paint 登记 |
| 装载 | `ImageStore::note/take_requests/insert` src/render/image.rs:841/857/863；`ImageLoader::spawn_with`:1258 / `submit`:1295 | 后台线程解码并回填，完成时 `img_due`（`Arc<AtomicBool>`）置真 + `request_redraw`（appshell src/appshell.rs:6148 建线程、:6358 消费）→ 下一帧补齐；解码期间该图**缺席本帧**，不画黑块 |
| 上屏 | `Scene::set_images` src/render/scene.rs:525；`take_requests`+投递 src/appshell.rs:5868；取槽 src/appshell.rs:5884 | 必须在 `set_lines` **之后**调用（`set_lines` 整份重置 `stats`）；绘制顺序里 `SceneDraw::Image` 与 quads/texts 同批重映射（src/appshell.rs:1248） |

**离屏单帧例外**：`--shot` / `--shot-app-full` / `--shot-vline` 三套 harness 是**按步出图**，
帧序即断言序列，插一个「异步到货帧」= 多出一帧、断言全体错位。故离屏路径走
`load_sync_all`（src/render/image.rs:1008）**同帧解完**，docstring 明令禁止用于活窗口
UI 线程；活窗口（`--app-full` / `--vline`）一律走 `ImageLoader` 线程。
`--vline` 窗口本批也补齐了这一层（src/main.rs：`img_due`/`img_loader` 字段、`resumed`
建线程、`rebuild_scene` 投递与取槽、`RedrawRequested` 里 `img_due.swap` → 重铺场景）。

### 22.4 图像图集：uv 稳定性双判据

第二张图集（`ImageAtlas`:1055，etagere 装箱，1024² `Rgba8Unorm`）+ 第二个 **linear**
采样器，与字形图集共用同一 BGL（binding 3 `img_atlas`，src/render/quad.wgsl:19）和同一
实例格式；`fs_img`（quad.wgsl:80）做**预乘 src-over**，实例色乘 opacity 链。

- **uv 内缩半纹素**：插值永远插不到相邻条目；副作用是 1×1 条目退化为恒等采样——
  这正是像素断言可以精确到色值的原因（2×2 缩放做不到，结果取决于对齐相位）。
- **稳定性判据两条，缺一不可**：`generation`（只有整页重置才 bump）**加**
  `retains(keys)`（src/render/image.rs:1135）——**LRU 回收不 bump generation**，只查前者
  会把「本轮刚装箱、随后被回收、区域已转手」的实例送上 GPU（读到隔壁的图）。任一不过
  → 重铺，最多 `MAX_REBUILD_PASSES = 4` → 宁画空图像层也绝不带失效 uv 上屏。
- `fits(w,h)`（:1128）**预跳过**永远装不进页的图：不为它清空全页重试——否则一张 8192px
  的图让整层反复重铺（`img_layer_skips_missing_and_unfittable_then_clears` 单测锁死此口径：
  `!img_overflow` 且 `resets == 0`）。
- 缩到图集页内用**面积（盒式）重采样且预乘空间累加后回除 alpha**（`resample_area`:673）：
  直通 RGBA 里全透明像素的 RGB 常是黑的，逐通道直接平均会把黑边渗进图标描边的半透明
  边缘（缩小后一圈灰黑晕）；预乘是这类 alpha 边缘唯一不失真的廉价做法。

### 22.5 布局与绘制口径

- 本引擎 Taffy 的 box-sizing 事实是 **border-box**，故 `<img>` 绘制盒 = rect 内缩
  padding + 2×border 的**内容盒**（crates/crabpad-runtime/src/vline/paint.rs:328-350）；跳过条件三条：`src` 空 /
  内容盒任一边 ≤0 / `alpha ≤ 0`。
- **内禀补全矩阵** `apply_img_intrinsic`（crates/crabpad-runtime/src/vline/tree.rs:627）：声明缺哪边补哪边
  （只写 `width:48px` → `height` 按内禀比例补齐），两端都缺取内禀，`Percent`/`auto`
  声明**不被改写**（否则 `%` 宽被钉死成 px、响应式图失效），未解码 → 原样不动（塌 0，
  到货后第二次解析即修复）。
- `split_raised` 摘正 z-index 子树时，`PaintOp::Image` 的索引与 quads/texts **同批重映射**
  （crates/crabpad-runtime/src/vline/paint.rs:106-113），否则浮层里的图会串到基底层画错位置。

### 22.6 验收

- **单测 441 → 463**（+22：`src/render/image.rs` 新模块 16、`src/render/mod.rs` 图像层 2、
  `crates/crabpad-runtime/src/vline/paint.rs` 2、`crates/crabpad-runtime/src/vline/tree.rs` 2），**463 passed / 0 failed / 1 ignored**，
  `cargo check --offline --all-targets` 零警告。含一条**贯通到 GPU 的 e2e**：
  `decoded_png_flows_from_data_url_to_gpu_pixels`——真 PNG 字节 → data URL → `load_asset`
  → `set_images`（`stats.images==1`、`uploads==1`）→ 上屏 → `read_offscreen` 逐像素断言
  8×8 全为 `[255,0,0,255]`、蓝底零残留（不是「解码器没 panic」而是「纹素真到了屏上」）。
- **真实 DOM 出图**（vline-entry.js:148 内联一张 **1×1 真红 PNG** 的 data URL，样式**只声明
  `width:48px`**）：一次覆盖 src 解析 / 解码 / 内禀比例补全 / 布局 / 内容盒 / 图集 / 采样
  七环。`--shot-vline` 断言行（src/main.rs:2014-2041，读解析后的树取盒、再回采样像素）：
  `shot-vline: img_box=Some((456.0, 291.0, 48.0, 48.0)) img_px=Some([255, 0, 0, 255]) PASS(img 解码像素上屏)`
  ——48×48 即「width 声明 + 1×1 内禀比例」的产物；同帧既有断言
  `diff_px=26468 PASS(点击回流生效)`、`tree_alive=6` 不受扰（证明没有多插帧）。
  出图 `target/shot-batch11-vline-{0,1}.bmp`。
- **活窗口异步链路真机目检**（离屏档走的是同帧解完，证明不了后台装载）：
  `target/release/gui-poc.exe --vline` 真实窗口常驻，`PrintWindow(PW_RENDERFULLCONTENT)`
  取像 `target/shot-batch11-live-vline.png`（1026×771 物理 @200%）——`+1` 按钮下方
  48×48 纯红图块在场，即「解析期登记 → `ImageLoader` 线程解码 → `img_due` +
  `request_redraw` → 下一帧补齐」整条异步链在真窗口里成立（该档**不**调 `load_sync_all`）。
  取像探针脚本用完即删，未进主干。
- **最终 release 二进制三套基线**（收口复跑）：`--shot-app-full target/shot-batch11-final`
  **32 帧全出图、`fails=0`**（日志 `target/shot-batch11-final.log`）；
  `--shot-ui` `scenes=[mbox,banner,fileicon,about] failed=[] ALL PASS`；
  `--shot-vline` 上两行 PASS。
- Impeccable 检测器对 `vline-entry.js` 零告警（`impeccable detect` exit 0、无输出）。

**血训**：① **登记点选错层 = 自锁死**——最初在 paint 里「见到未解码的 src 就登记」，
而未解码的 img 尺寸塌成 0，paint 对零盒早退、根本走不到登记那行，于是「图永远不到货、
到不了货就一直零盒」；登记必须在**解析期**（树里见到 src 即登记），paint 只消费。
② `set_images` 必须在 `set_lines` 之后——前者会整份重置 `stats`，放前面图像 stats 恒 0，
断言假绿。③ LRU 回收不 bump `generation`，所以稳定性判据必须两条并列，单查一个不够。
④ 全局 store 是**进程态**：新增的 tree.rs 测试走 `resolve_native_styles` → `note_src`
会往同一队列投 src，踩坏 image.rs 里 `assert_eq!(take_requests(), vec![key])` 与
`clear_store()`；按既有 `BG_TEST_LOCK` 先例引入 `IMG_GLOBAL_LOCK`（src/render/image.rs:1034）
串行化所有断言/排空全局队列的测试。⑤ 像素断言要挑**能恒等采样**的素材（1×1），
拿 2×2 缩上去断言色值 = 断言一个取决于对齐相位的量。

### 22.7 边界（本批不承诺，如实挂账）

- 外部 SVG 经 `<img>`：解码给 `Asset::Svg`、能供内禀尺寸，但**不上屏**——
  `ImageAtlas::entry`（src/render/image.rs:1140）只接 `Raster`，且没有
  「markup → V 线树」通道；图标类 SVG 现在走的是 `vline::svg` 内联描边/填充路径，不经过这里。
- 无 GIF/WebP **动画**（只取首帧，但子矩形帧偏移会回贴，不歪）、无 EXIF 方向校正、
  `object-fit` 只有缺省 fill（拉伸铺满内容盒）、无 `@error` 事件回前端、
  图像 **`border-radius`** 未接（四边形仍直角）。
- 产品内暂无活的 `<img>` 面（V 线 `PreviewPane` 仍是 stub），所以打包态目检走
  `--vline` / `--shot-vline` 档；这条通路的真正消费方（Markdown 预览图）待预览域接通后接管。

### 22.8 收口复验与产物

- `cargo test --offline --lib --bins`：**463 passed / 0 failed / 1 ignored**（7.25s）。
- `cargo build --release --offline` → `target/release/gui-poc.exe`（17:31，16,247,296 B）。
- `tools/package-app.ps1` 重打：`target/dist-app/crabpad-vline/`（33.4 MB，lang=16，
  三 bundle）+ zip；打包 `crabpad.exe` 与 release 二进制 **`cmp` 逐字节相同**（非二次编译），
  `Data\` 只有 `portable.marker`。
- 人工测试包（本批交付物）：
  | 产物 | 字节 | MD5 |
  |---|---|---|
  | `target/dist-app/crabpad-vline/crabpad.exe` | 16,247,296 | `69afa5990841512fca41a654891afb37` |
  | `target/dist-app/crabpad-vline.zip` | 18,172,237 | `d0b087353c571ccf260ae59eb77b9e9f` |
  | `app-full-bundle.cjs` | 450,339 | `d357f4865403eb1dec5bf66610f63639` |
  | `chrome-bundle.cjs` | 221,885 | `06d31adef538310a5d36177eea51754d` |
  | `app-bundle.cjs` | 185,266 | `93c1addbebcd01e68d089cff9f71a02e` |
  | `vue-bundle.cjs`（含 img 自证元素；`--vline` 档外置资源，不进 dist-app） | 59,941 | `84449a6ea668d1123f4764f30d12882d` |
  SHA-256：exe `f114d2c154b5ee074ec8fbfe220cdc1462976713309e448f09612da6595d6179`，
  zip `0eb9889fabecf19901a747217b029be3dd2e94718acea4b15ac71ec740015324`。
  三个 app-full/chrome/app bundle 的 MD5 与 §21.6 完全一致（本批没动真实 chrome 源码，
  改动只在 `vline-entry.js` 演示档与宿主侧）。

---

## 23. 随包字体通道断供（第十二批，2026-10-22）

**事实**：融合提交 `e647f32` 删掉了 11 个 tools 文件，其中 `tools/prepare-fonts.ps1`
是随包 CJK 兜底字体（Noto Sans SC + OFL 许可文本）的**唯一生成器**。打包脚本里那句
`if (Test-Path $fontsSrc) { Copy-Item … }` 于是静默跳过——包从 32.6 MB 掉到 16.5 MB，
`fonts\` 整目录消失，**没有一道闸报过这件事**。

**为什么全绿**（这比缺字体本身更值得记）：

- §6.3 资产清单只对**在场**文件算哈希，缺文件 = 少一行，不是错误；
- 离屏 `--shot*` 与 `cargo test` 都跑在**开发机**上，`load_bundled_fonts` 的第二候选
  是 `CARGO_MANIFEST_DIR\assets\fonts`，而系统字体本来就有中文——开发态永远看得出中文，
  于是「装到没有中文字体的机器上会出豆腐块」这个后果在本地不可观测。
- 换句话说：**生成器被删 ⇒ 兜底能力变成随机项，而验证链路只对在场资产负责。**

**整改**（用户拍板：恢复通道，「一两个字体就行」「字体可以随包入库」）：

1. `assets/fonts/` 落三个文件并入库（两个静态字面 + 许可文本）：

   | 文件 | 大小 | sha256 |
   |---|---|---|
   | `NotoSansSC-Regular.ttf` | 10,560,380 | `ae82f4e2a55e1316a55bcc1d05e9555ce08d8bda07e893b486896b626fd852ff` |
   | `NotoSansSC-Bold.ttf` | 10,550,116 | `297c1dd08c6176525405620d8425213906a7759cc3fe2b8dfa22991163bead36` |
   | `OFL.txt` | 4,481 | `e35ffdebb2225b49814c31889cbb3ce69cb3509e6a9f431edaba5e1a6de8cd15` |

   来源与核验：本机一份 OFL 1.1 分发的 Noto Sans SC **静态**实例（非变量字体），
   fontTools 复核 family=`Noto Sans SC`、30,898 字形、name 记录 13/14 携 SIL OFL 1.1
   与 URL、厂商 Adobe。取两个静态字面而不是原来的 17.7 MB 变量字体：本渲染器按
   face 列表用字体，不消费 `wght` 轴，静态实例语义更直白，且省掉「变量字体 +
   `set_variation`」这条未验证的链路。
2. `tools/prepare-fonts.ps1` **由下载器改写为资产校验器**：脚本内固化上面三条 sha256，
   逐文件核对（`-LiteralPath`，防 `[wght]` 那类通配踩坑），任一不符或缺失即
   `throw`。为什么不留下载：这台机器无外网出口（`cdn.jsdelivr.net`/
   `raw.githubusercontent.com` 实测 `Connection was reset`），**而更根本的理由是
   来源可追溯性**——「哈希能对上」不等于「这字节是官方那份」，凭第三方站点拉同名字节
   是伪造合规。恢复通道走 `git checkout -- assets/fonts`，脚本只负责**在场且合规**。
3. `tools/package-app.ps1`：静默跳过改硬闸——先 `& prepare-fonts.ps1`（不合规矩就
   中止组包），再**无条件** `Copy-Item $fontsSrc … -Recurse`。半套包比没有包更危险，
   这条与 ⓪ 步清构建目录、manifest 生成失败即抛是同一个原则。

**验收**：`--fonts` 报 `bundled_loaded=2`，CJK 候选里出现 `Noto Sans SC`；
`--shot-app-full` / `--shot-vline` / `--shot-ui` 在带字体状态下复绿（见本节末表）。

**同批附带（截图闸门补归因）**：收口期间出现一轮 `--shot-app-full` `fails=3`
（`base`/`menu` 等帧 `assert=FAIL`），随后 21 轮全绿且不可复现（串行 6 / 同 shot
目录并行 2 / 另起 3 个负载进程压 9 轮 3 次）。根因不是代码也不是字体，而是
**判据不带归因**：`shot_assert` 的 `base` 臂把 `menubar_ok && status_ok &&
text_present && edge_ok` 串成一条返回值，FAIL 行只说「这帧不行」，不说哪一条不行，
事后无从复盘。现两条臂在 `!ok` 时打印各子判据 + 采样真值 + 期望色 + 帧尺寸
（与 `settings_scrolled FAIL {err}`、`shadow_ramp` 那类既有的自曝风格一致）。
教训：**回归闸门的输出必须能独立回答「哪条判据、什么真值」**，否则一次不可复现的
红就永远只是一次玄学红——而玄学红会让人下调对绿轮的信任。

---

## 24. tools 整合：探针折进闸门 + 窗口取证四合一（第十三批，2026-10-22）

用户指令「分析 tools 下的工具，删除没用的，整合同类的」。做法是先逐个跑一遍拿证据，
再按证据分四类处置——**结论与直觉相反**：`tools/` 下没有一个是死代码，只有一个真孤儿。

### 24.1 逐个定性（跑过再判，不看文件名）

| 工具 | 表面症状 | 实测 | 处置 |
|---|---|---|---|
| `probe-app.cjs` | 名字像临时探针 | 全仓库零引用，判据严格弱于 `check-app.cjs` | **删** |
| `probe-chrome.cjs` | 不被任何闸门调用 | 是 `monaco-shim.js:3`「设计判据（实测，非推测）」的**出处** | **折进 `check-chrome.cjs`** |
| `probe-stores.cjs` | 同上 | 同上（shim 覆盖清单那处） | **折进 `check-stores.cjs`** |
| `probe-{find,settings,workspace}.cjs` | 名字像临时探针 | R2/R3/R4 证据链，被台账与 R3 调查文档点名，且**无** `check-*` 成员可折 | **保留** |

折入的三条约束：**只打印、不进 `failures`、退出码不变**（survey 是账目不是判据，混进
判据会让「某个浏览器 API 计数变了」变成构建失败）；路径按仓库相对取（探针曾写死
`D:/cache/...`，仓库一挪就静默扫到别的树——与 `check-stores.cjs` 早前那条 `__dirname`
修正是同一个坑）；折入前后**逐项核对计数一致**（`setValue x11 / createModel x3 /
monaco x14 / pushEditOperations x4`），两个 check 仍 `exit 0`。

### 24.2 窗口脚本四合一

合并的触发点不是「文件多」，而是**同一个坑有四个副本且两样判据**：

- `smoke-app-window.ps1` / `smoke-vline-window.ps1` 除 argv 与标题判据外逐字相同，
  且都用 `$p.MainWindowHandle` 找窗；
- 而 `probe-window-style.ps1` **自己的头注释**就写着 MainWindowHandle「只给一个句柄，
  曾据此误判无边框不生效」。改对一侧、另一侧照错，是这类复制粘贴的稳态。

落点：`tools/winprobe-lib.ps1`（user32 声明 + `Get-TopLevelWindows` 全量 +
`Get-CrabPadWindows` 过滤 + `Resolve-ReleaseExe`/`Resolve-TargetDir` 单一口径）→
`tools/smoke-window.ps1`（`-Suite app-full|app|vline|all`）与
`tools/probe-window.ps1`（`-What styles|content|both`）。四个原件删除。

**合并后必须证明判据有区分度**（恒真的判据等于没有判据）：

| 档 | window | client | 边框差 | 无边框判定 |
|---|---|---|---|---|
| `--app-full` | 1080×720 | 1080×720 | 0px | **True** |
| `--vline-ui about` | 513×386 | 500×350 | 36px | **False**（那批演示窗带系统标题栏） |

六例 `-Suite all` 全 PASS，且比原件多打类名与 window/client 几何。

### 24.3 合并时实测撞出的三处缺陷（都已修）

1. **`pwsh -File` 不做表达式求值**：`-Mode '--vline-ui','about'` 原样成一个 token
   `--vline-ui,about` 交给 exe ⇒ 退回缺省 demo 窗，而**标题仍含 CrabPad**，
   「有没有窗」这条判据查不出来。改：对外参数收一整串、内部按空格拆，并把
   `argv=[--vline-ui] [about]` 打进首行输出。
2. **P/Invoke 未标 `SetLastError` 却读 `GetLastWin32Error()`** —— 读到的是垃圾值，
   报错信息本身不可信。
3. **GDI+ `Save` 的父目录不存在即抛** `directory does not exist`，而 `build-all.ps1`
   ⓪ 步每次编译清空 `target/` ⇒ 「先构建再取证」必然踩到。改：Save 前建父目录。

### 24.4 PrintWindow 档的能力边界（实测，写进工具自己）

同一 exe 连跑两次取到的两张实拍：采样差异 **90.4%**、maxChannelDelta=216；一张几乎
空白、另两张（含合并版）各带一个**没人点过**的浮层（视图菜单 / 设置弹窗），三张顶部
都有一条**不存在的**系统标题栏。故 content 档只能回答「窗口在不在画」，UI 保真一律走
`--shot*`（宿主内存采样）或 BitBlt 桌面真值——这与第四批那条血训同源，区别是**这次把
边界写进了工具的头注释**，而不是只写在文档里等读者自己去撞。

一次附带观测：某轮 `capture-window-content.ps1`（原件）的枚举里混进 4 个不属于该进程
的窗（`WorkerW` / `#32770 '打开'` / `ComboLBox` / `NativeHWNDHost 'Mode Indicator'`）。
怀疑方向是 `EnumWindows` 的内联委托未钉住（回调存活期被 GC 收走），但**按原件写法
连做 3 轮 + 强制 GC 的 6 轮微实验均未复现**，原件重跑 2 轮也正常，故记为
「一次观测、5 轮未复现、归因未定」；合并版无论如何都按 P/Invoke 契约用
`GC.KeepAlive(cb)` 钉住了委托。

---

## 25. 闸门收口一条命令 + 截图档指针独占（第十四批，2026-10-23）

用户两条指令合成这一批：「写 `tools/verify.cjs` 一条命令（推荐）……并在 `tools/build-all.ps1`
加一个 `-Checks` 步，让 AGENTS.md 里那串记忆化基线变成一条命令」，以及同批收口 `menu_sub`
的偶发塌红（第十三批只补了归因，没找到根因）。

### 25.1 为什么「一条命令」不是把十六行 shell 拼起来

基线是 **15 个入口**（6 个 `check-*.cjs` + 5 个 Python 工具 + `node --test tools/tests/*.test.cjs`
+ 三套 `--shot*`），各自的调用姿势不同、退出码语义也不同。真正的坑是**退出码不对称**：

| 档 | 失败时退出码 | 结论所在 |
|---|---|---|
| `--shot-ui` | `1`（`std::process::exit(1)`） | 退出码 + `scenes=[…] failed=[] ALL PASS` |
| `--shot-app-full` | **0**（打完终态行走 `el.exit()`） | 只在 `shot-app: done fails=N` 与各帧 `assert=PASS/FAIL` |
| `--shot-vline` | **0**（在 join 回来的线程里 `return`） | 只在两条 `shot-vline: … PASS(…)` verdict |

⇒ 闸门一律「exit==0 **且** stdout verdict 为真」双闸。只去改 Rust 的退出码并不解决问题：
「打印」与「判据」仍然分家，下一轮加一条帧忘了加 verdict，退出码照旧是 0。**口径写在闸门这一边**。

另两条：缺 release 二进制时三条截图档**照记 FAIL**（缺件不能是静默绿，并提示先跑
`build-all.ps1`）；`TEMP`/`TMP` 钉到仓库内 `.tmp` 而**不是** `target/`——那个每次编译前被
⓪ 步清空，且新构建的 exe 在沙箱里对 `%LOCALAPPDATA%` 无写权限（AGENTS 里那条 PermissionDenied）。

### 25.2 闸门自身要有区分力（A.26b 同一判据）

`tools/tests/verify-gates.test.cjs` 不 mock 被测物，直接拿**真实日志**喂 gate 函数：
GREEN = `fails=0` + 32 条 `assert=PASS`；RED = `menu_sub` 塌红那轮的原样输出（终态行仍写
`fails=6`）；再加「终态行缺失」「verdict 少一行」「场景表 failed 非空」三类。
变异验证：删掉 `gateShotAppFull` 的 `!!done && Number(done[1]) === 0` 一条子句 ⇒
`not ok 3`（`# pass 5 # fail 1`），复原 ⇒ `# pass 5 / # fail 0`。**没有这一步，
「一条命令」只是把十六个可能静默绿的入口串成一个可能静默绿的入口。**

### 25.3 `menu_sub` 塌红：闸门测的是「这段时间谁碰了鼠标」

现象：`--shot-app-full` 第 24 帧 `menu_sub` 7/24 轮塌（此前测得 3/7），归因行显示
**整个父下拉缺席**（`host=None`），即 harness 自己点开的下拉在 assert 之前已经收掉。

排查按「先量速率 → 拆子判据 → 二分定位」：临时在 step 24 的驱动臂前后各打一次状态，
证明 **setup 时下拉在场、与绿色轮逐字相同**，塌点必然在 setup 与 assert 之间那段
事件臂；对照该臂唯一的外部输入是 OS 消息，定位到
`WindowEvent::CursorMoved / CursorEntered / CursorLeft` 三臂——出图窗口是**真的桌面窗口**，
人手工把鼠标掠过 chrome 就会改 `mouse`/`mouse_inside` → `refresh_hover` → 向 Vue 派发
mouseleave 链 → 第五批那条「`<nav>` 移出立即收起」把刚点开的下拉收掉。

修复 = **截图档独占指针**：这三条臂在 `self.shot.is_some()` 时 no-op。判据来源不是「看着碍事」
而是同一档里既有的口径——blink 线程与 `ImageLoader` 在截图档同样被抑制（离屏 harness
按步出图，插不得异步帧）。修后连续 24 轮全绿；临时探针按硬性约定清理，未进主干。

**推论（写进规范）**：凡是「异步帧源或外部事件能改视觉状态」的通道，在按步出图的窗口里
要么关掉、要么由 harness 驱动。否则闸门记录的是这一轮人手的轨迹，不是产品的渲染。

### 25.4 复合判据的 FAIL 必须拆到子判据

`menu_sub` 原把四条串一条 `&&`（host 在场 / 二级菜单几何贴边 / 悬停归属 / 父下拉含「新建」），
红了只答「塌了」。现在无条件打 `menu_sub PASS=<bool>`，塌时另打
`menu_sub 归因 host=… submenu=… sub_x=… dd_right=… 贴边=… 悬停归属=… hover=… 父下拉含新建=…`，
`verify.cjs` 把「归因」行一并算进红行。这与第十三批给 `base`/`menu` 两臂补子判据是同一件事：
**一次说不清的红，会让人下调对全部绿的信任。**

### 25.5 两处措辞与一处未定案

- **终态行不写死帧数**：`PASS(App 骨架十八帧含主题/字号/下拉)` → `PASS(app-full 帧表全绿)`。
  帧表实际已长到 32，那个数字早就对不上而**数错了没人会发现**。条数由闸门自己数。
- **未复现的外部改窗**：某轮 25 fails、surface 报 314×50 而布局仍按 2160×1440 算，
  60 轮只出现这一次且无法复现 ⇒ 记「一次观测、未复现、归因未定」，不臆断；改为在截图档的
  `WindowEvent::Resized` 分支自曝 `shot-app: RESIZED 外部改窗 WxH（当前面 WxH）`，复发即可归属。
- **第十三批折入段的回归**：survey 在 `check-stores.cjs` 的 `main()` 里直调 `fs.readFileSync`，
  而 `check-stores-completion.test.cjs` 的 VM 夹具**按设计**给 `fs: {}` ⇒ `预检异常: TypeError`
  + `exit 1`，`node --test` 两项红。改 try/catch + 如实打「未统计（读 documents.ts 失败）——
  不含结论，勿当『无依赖』引用」。教训：24.1 里「只打印、不进 `failures`」这条约束，
  还必须加上**不得能改终态与退出码**，否则「打印」照样会变成「判据」。

### 25.6 本批终态（2026-10-23，`tools\build-all.ps1 -Checks` 一条命令从零跑完）

清空构建目录后的**全量**一轮（不是增量），逐步用时：⓪ 7.0s → ① bundle 1.8s → ② 规则表 0.3s →
③ Rust release 114.9s → ④ 全套闸门 23.6s → ⑤ 组包 5.5s（合计约 153s）。

- ④ 闸门对**本轮新建的二进制**跑：**15 项 / 通过 15 / 失败 0**
  （`shot-app-full exit=0 帧=32 fails=0`、`shot-vline exit=0 verdict=2/2`、
  `shot-ui exit=0 ALL PASS`）。
- ⑤ 组包：`prepare-fonts` 三份资产哈希校验通过（Regular 10.07 MB / Bold 10.06 MB / OFL），
  `target/dist-app/crabpad-vline` **36.7 MB**（lang=16、bundle 三档）+ zip，
  清单 buildId `10f6a72+2026-10-22T16-49-39-556Z`、25 项资产。
- 包内 `crabpad.exe` 与 `target/release/gui-poc.exe` **逐字节相同**（读回比对 True）；
  exe 16,318,976 B = MD5 `dc6243d3197a137ab7aabbf5b11b3053` /
  SHA-256 `ddb22cffcac26f285a027715f2556ce8…`；zip 19,594,667 B = MD5
  `fbdbf5e281562e09261471a1bcdcf07b` / SHA-256 `dd1b7d363554bff540ebbaf8fa45da16…`。
- **诚实记账**：第十三批补进 `shot_assert` 的 `base`/`menu` 两臂子判归因打印，至今**从未执行过**
  （所有轮次 `fails=0`）——只被编译验证，其正确性尚未被一次真实红轮证明；对照 `menu_sub`
  那条 `归因` 行已在 7/24 塌红轮里真实打出并据此定到根因。判据价值只在红的时候兑现，
  全绿的闸门里「写了没跑过的分支」要按未验证对待。

## 26. 目录归位与工具同源（第十五批 A–E，2026-10-23）

用户诉求原文：「分析根目录下的 js 文件，删除没用的，合并功能类似的；stubs 文件夹中的 vue 文件
不应在 ui 目录下吗？我理解应该是只有两类，一类是前台、一类是后台 rust；其他的 py ps1 等文件
我希望优化为 rust 代码；单元测试我希望单独存档」。改动内容与逐条结果见 CHANGELOG
「目录归位与工具同源」，台账 A.35；本节只记**执行过程中的判据与取证手法**——即
「怎么确认没把判据弄丢」和「本轮撞到的两类假绿」。

### 26.1 四条口径先钉死（AskUserQuestion 拍板，不自行扩张）

| 诉求 | 拍板口径 | 明确不做的部分 |
|---|---|---|
| 单元测试单独存档 | 归档**测试证据**（一次性产物落 `target/`，会被 ⓪ 步清空） | 不把 `#[test]` 从源码里搬出去——搬走就脱离 `cargo test --lib` 的覆盖 |
| py/ps1 → Rust | 桶 A 八个纯计算工具 + 六个 `check-*.cjs` 改宿主模式 | 桶 B（编排 `.ps1`：build-all/package-app/prepare-*/installer）与桶 C（Win32/GDI 活窗探针）需用户决策 |
| stubs 归位 | 删目录 + 把指向它的注释改对 | 不新写宿主侧 EditorHost/PreviewPane（缺口原样留在「已知缺口」） |
| 根 JS 收拢 | `dom-ops` 并入 `renderer-ops` + 抽 `ops-core` | 不合并三条 entry（三个运行形态的装载面不同） |

### 26.2 「看起来没用」与「真的没用」之间隔一次装载图取证

`stubs/*.vue` 的处置先问「它们进过产物吗」。取证不是读目录而是读 bundle：
`app-full-bundle.cjs` 的 8 条 import 全指向主工作树真实组件，esbuild 的依赖图里根本没有
`stubs/`——**打进 0 字节**。所以这条诉求的实际危害不在产物体积，而在**读代码的人对能力边界的
判断**：看见 `EditorHost.vue`/`PreviewPane.vue` 会以为「打包态走桩，所以界面缺功能是设计使然」，
而真实原因是原生壳的这两条通道尚未实现。教训与第十三批「tools 整合」同一条：**先跑一遍拿证据
再动手**，文件名与目录位置都不构成「没用」的结论。

### 26.3 搬工具唯一的验收口径：与旧工具产物逐字节相同

桶 A 八个纯计算工具（4 个 `coverage-*.py` / `check-ledger-complete.py` / `vue-nativec/*` /
`prepare-fonts.ps1` / `sha256-const.mjs`，落点是**第十五批 C**）改写成 `src/tools/` 之后，判据不是「新工具自己跑得通」
而是 `cmp`：`native-styles.tbl` 707 条规则与 node 版**只差第一行 provenance 注释**，
`coverage-bridge` 的 75/75 与 py 版同数同表。理由与 §6.5 那条血训一脉——
「工具用自己的数自证自己」是本项目反复收缴的同一类缺陷，改实现的当轮尤其成立。

搬 `sha256-const` 时发现它原先只**打印**常量表、由人贴进 Rust：贴错一位不会有任何闸门变红，
只会让校验恒失败。顺势升级成「推导 + 与 `crates/crabpad-runtime/src/sha256.rs` 编译期常量对账，不等即非零退出」——
生成器与对账器必须同源，否则「生成」这一步永远无人验证。

### 26.4 装载预检：换执行环境 = 换判据，必须逐条对账

六个 `check-*.cjs` 跑在 Node V8，产品跑在 rquickjs——预检绿而真机红的差本来就存在。
桶 D 把它们改成宿主模式（`src/tools/check.rs`，同一个 `VlineHost` 装载代码）之后，
判据条数变了：bridge 15→16、app 17→14、chrome 19→14、kernel 6→13、stores 20→22。
**条数变化本身不是问题，无人交代才是**，故逐条列「旧有新无」的去向（归档
`batch15-context/criteria-diff.txt`）：被哪条更强的新判据覆盖 / 因 Node-QuickJS 环境差本就不成立
（如 `chrome-bundle.cjs 存在` 这类宿主侧不需要的文件探测）/ 属有意的口径变化。
`check-ui.cjs` 整档**删除**而非搬迁：它的四条场景判据已被 `--shot-ui` 场景表逐条覆盖且更强
（带像素对账）——**等价性证明在删之前做，不是删之后补一句「已覆盖」**。

kernel 面从 6 条涨到 13 条是同一件事的反面：搬进真内核后可断言的东西变多了
（`model.getValue` 读回 Rust rope 全文、`kernelStats.live>=1`、退化路径 JS 内存表接管），
这些在 V8 替身里根本无从下嘴。

### 26.5 本轮收缴的三类假绿（每一类都单测锁死）

1. **探针读数判据放过「探针缺席」**：`!s.starts_with("ERR")` 的两种绿——`js()` 求值失败串以
   `EVAL_ERR` 开头、`probeStore` 对不存在的键返回 `'null'`。判据要的是「读数成立」，
   写成「读数不像错」就永远绿。改按形状收口（`probe_count` / `probe_string` / `theme_valid`），
   单测 `probe_readings_reject_the_missing_seam_line_shapes` 把这两条线形钉住；同批把两条
   **编造**的 FAIL detail（`typeof=…` / `len=…`，实际从未采样）换成探针原样读数——
   归因行不能写没测过的东西，这是 §13「FAIL 必须自带真值」的反向违规。
2. **fixture 与实现共谋于同一个错**：`archive-evidence` 首次真跑即红——我把 zip 当目录**内**
   文件找，真实落点是 `target/dist-app/crabpad-vline.zip`（与 `crabpad-vline/` **同级**）。
   更贵的是跟着暴露的那层：单测 fixture 把 zip 摆在**同样错的位置**，于是
   「缺 zip 必须拒」这条断言对着一个从不存在的路径空过、永远抓不住实现的错。修法不是只改路径，
   而是让断言自己证明位置对：三件套逐个缺一次，`remove_file` 的 `unwrap` 即
   「fixture 摆的位置 == 实现找的位置」的实证；再断「拒绝时批次目录还没被写出来」。
3. **写不进自己的产物目录被当成跳过**：沙箱里 `crabpad-tools styles` 写
   `crates/crabpad-runtime/src/vline/native-styles.tbl` 报 os error 5，`build-all.ps1` 的 ②b 步红了，
   但产物仍是上一代 `.tbl`——即「红的一步与错的产物可以并存」。正确处置不是 `-SkipStyles`，
   而是把表复算进 scratch 目录、`cmp` 证明在场版本确是当前 CSS 的编译产物，再刷新那一行
   provenance。管道接 `| tail` 还会把真实 exit=1 吞掉，判成败要看 `$?`/终态行，不看尾部文字。

### 26.6 证据归档的判据分层（为什么日志数要等于闸门行数）

`verify.cjs` 现在每档写 `target/verify/logs/<序号>-<闸门名>.txt`（raw stdout+stderr，不截断）
+ 结论汇总 `verdict.txt`；`archive-evidence` 的四条前置全部在**任何写入之前**拒绝：
① 缺 `verdict.txt`（证据只能来自真跑过的一轮，不能来自记忆）；② **闸门行数 ≠ 日志文件数**
（这条锁的是 tee 接线本身：只写结论不写日志、或反过来，都会在这里塌，而不是半年后
发现批次目录缺归因行）；③ 打包三件套不齐（exe / 清单 / zip 少一件就不是「已收口」）；
④ 批次目录已存在且非空（证据不可覆写，重跑换标签）。

开跑前先清空 `logs/` 是 ② 的必要配套：闸门改过名（本批 D 把六个 `check-*.cjs` 换成五个工具壳档）
之后，旧名字的日志会留在目录里与新一轮**凑成假配平**——数目对得上，内容却来自两代闸门。
这与 ⓪ 步「删不干净即抛」是同一条规矩的两个实例。

终态输出里三个数各管一件事（`90 个文件 = 本轮 verify 留底 88 份 + 闸门日志 14 份 + …`）：
只印「留底 N 个」会把「搬了多少文件」说成「有多少闸门日志」，而判据 ② 对账的正是后者。

### 26.7 两条环境事实（会决定下一轮的跑法）

- **agent 沙箱里新构建的 exe 对 `docs/` 与 `src/` 无写权限**（os error 5；同一 exe 写
  `target/` 正常，git-bash 的 `cp` 也正常）。`archive-evidence` 直跑会在拷贝阶段逐条打「拒绝访问」
  并以 exit=1 收口——**这是正确行为，别为了让它跑通改成静默**。跑法：临时根
  `.tmp/evroot/`（放 `Cargo.toml` 与 `docs/`，`target/` 用目录 junction 指回仓库 `target/`）
  + `--root .tmp/evroot`，再用 git-bash `cp -r` 搬进 `docs/test-evidence/`，并按
  `checksums.txt` 逐文件复核 sha256 与 size（清单记相对路径，搬动不改哈希）。
  收 junction 用 `cmd /c rmdir <link>`，**不要** `rm -rf`——工具可能跟随 junction 删到真实 `target/`。
- **杀软在场时 GUI exe 冷启动被拖慢一个量级**：同一台机器上 `Start-Process` 新构建的
  `gui-poc.exe` 返回耗时实测 21.7s（控制台 exe 1.3s）。活窗冒烟因此**慢而不是挂**；
  `smoke-window.ps1 -WaitSec` 取默认值会把「窗口还没建好」读成「建窗失败」。
  本批收口用 `-Suite all -WaitSec 12` 六例 PASS。另外 PowerShell 把 stdout 接管道时缓冲严重，
  证据文件会长时间 0 字节——直接把输出重定向到目标文件，不要 `| tee`/`| tail`。
- PowerShell 5.1 读**无 BOM 的 UTF-8 `.ps1`** 时按 ANSI 解，含中文/省略号即语法崩
  （「字符串缺少终止符」）；写探针脚本要么纯 ASCII，要么带 BOM。

### 26.8 本批收口（终态数字）

- `cargo test --offline --release --lib` **532 passed / 0 failed / 1 ignored**
  （468 → 532 全部来自 `src/tools/` 六模块 64 条新单测）；跑前必须
  `TEMP`/`TMP` 指到 `target/tmp`，否则新构建的测试二进制对 `%LOCALAPPDATA%` 无写权限、
  近百条以 PermissionDenied 红。
- `node tools/verify.cjs` **14 项 / 通过 14 / 失败 0**（app-full `帧=32 fails=0`、
  vline `verdict=2/2`、ui `ALL PASS`）；`tools/smoke-window.ps1 -Suite all` **6/6 PASS**。
- 组包 `target/dist-app/crabpad-vline` 38,402,933 B（36.6 MB）+ zip 19,589,039 B；
  清单 buildId `10f6a72+2026-10-23T02-37-47-945Z`、25 项资产；包内 `crabpad.exe` 与
  `target/release/gui-poc.exe` **逐字节相同**（exe MD5 `cf1f9c55ea325af16e361cd274320403` /
  SHA-256 `cfe3b7c7743ba06e7df3831981df258e39b57f41c8de6690c3a76c68ee903dea`；
  zip MD5 `9ca4282666b7b09710bc15f022f586cd` / SHA-256 `23bc87012b346c4822210e2172a4d7cc6ea7c6ef49984b18ccda92b1e9a13a66`）。
- 证据归档 `docs/test-evidence/2026-10-23-批次15/`：90 个文件 = `verdict.txt` + `logs/` 14 份
  + 三套截图 + `cargo-test-lib.txt` + `smoke-window.txt` + `batch15-context/`（人放进去的
  判据对账与两张红样）+ `package.txt` + `checksums.txt`（89 条，逐文件复核通过）。
- **未做（待用户决策）**：桶 B 编排 `.ps1` Rust 化、桶 C 活窗探针 Rust 化、
  `check-coverage-tools.py`（`tools/` 下唯一 `.py`，它要在 crate 之外真起 release 工具壳做行为
  探针，`cargo test --lib` 无法依赖尚未构建的兄弟 bin）、`ui/smoke-*.mjs` 十三条老架构脚本、
  PrintWindow 档（工具自陈「只能判在不在画」，倾向删除）。

---

## 附：本轮取证留档

- 帧耗时实测（探针已删）：80 帧 min 3.2 / p50 5.2 / p90 8.5 / max 732.6 ms，
  1080×720@dpi1，零输入 9s，隔离便携目录，--app-full。
- 关键代码坐标：`default_editor_settings` src/appshell.rs:110；主题兜底 Dark :1296；
  `menu_items` :847；`open_menu` :1755（占位 bundle :1784，锚点 :1773-1781）；
  `open_picker` :1800；dialog props :1875/1889/1899；blink 线程 :5067-5073；
  `refresh_hover` :4618；`CursorMoved` :5156；bundle 解析序 :793-829。
- JS 侧坐标消费：app-entry.js:382（menu padding 原始 x/y）、:362（px() 读顶层 scale）。
- 老产品缺省主题：ui/src/stores/settings.ts:151（`theme: 'light'`）。

**P0 落地留档（2026-10-21）**

- 三档 dpi shot 实测（`--shot-app-full`，出图恒 2160×1440 物理）：
  | FORCE_DPI | dialog 卡片(物理) | 文件菜单锚点 | 面板(物理) | 帧结果 |
  |---|---|---|---|---|
  | 1.25 | 500×155 | 103,49 | 275×398 | 24 帧 PASS / fails=0 |
  | 1.5 | 600×186 | 123,58 | 330×477 | 24 帧 PASS / fails=0 |
  | 2.0 | 800×248 | 163,77 | 440×636 | 24 帧 PASS / fails=0 |
- 层叠修复落点：`crates/crabpad-runtime/src/vline/paint.rs`（`walk` 摘正 z-index 子树 + `Painted::raised_from`）、
  `src/render/scene.rs`（`split_raised` / `compose_layers` 四层）、
  `src/appshell.rs`（`chrome_frame_tree`、`subtree_first_with_class`、
  `shot_menu_real_defect` 四判据、`tap_menu_title` 真实点击链）。
- 子树回收落点：`crates/crabpad-runtime/src/vline/tree.rs`（`subtree_ids` + `Tree::pending_sweep` +
  `sweep_detached`，`replay` 批末调用）。
- 帧调度落点：`src/appshell.rs`（`FrameScheduler` :1014、`BlinkTicker` :987 / `blink_loop` :1050、
  `blink_gate` :980、`request_redraw` 唯一上屏入口 :4854、`RedrawRequested` 空转闸 :5575、
  `WindowEvent::Focused` 停闪 :5479）。仪表门控：`CRABPAD_DIAG_FRAMES=1` 退出打印
  「composed/skipped/editor_focus/window_focused/blink」，`CRABPAD_DIAG_BLINK=1`
  强制「光标刚落进编辑区」以 headless 测 blink 帧率——两个都是环境变量门控探针，
  未设置时行为与主干完全一致；采样脚本 `target/idle-frames.ps1`、`target/blink-frames.ps1`
  （`target/` 已被 .gitignore 排除，不入主干）。
- 打包落点（§6.5 实施）：bundle 解析与资产对账 `src/appshell.rs`（`bundle_candidates` :799、
  `resolve_bundle` :818、`fatal_asset` :851、建窗**前**解析在 `resumed()` :5328）；
  清单语义 `crates/crabpad-runtime/src/asset_manifest.rs`（`find` :45、`verify_bytes` :55、`verify_bundle` :89）
  与纯 Rust `crates/crabpad-runtime/src/sha256.rs`（无新依赖）；一次性可读错误 `src/appio.rs:fatal_message_box` :149；
  零参 == `--app-full` `src/main.rs`（`bare_launch` :153 + 归一 :229，只认「所有实参都不带 `-`」）；
  独立数据根 `src/appstore.rs`（`APPDATA_FOLDER` :39，四处拼接 :57 / :352 / :495 / 单测 :796
  全走同一常量，不给第二份口径）；管线 `tools/build-all.ps1` → `tools/build-ui.cjs`（buildId）
  → `tools/vue-nativec/compile-styles.mjs` → `cargo build --release` → `tools/package-app.ps1`
  （manifest 生成）→ `tools/build-installer-vline.ps1` + `tools/crabpad-vline.iss`；
  验收脚本 `target/pkg-smoke.ps1`（A–G 七档，含篡改对账与数据根哈希前后比对）。
- 取证帧（PNG 目视核对，`target/shot-1021/dpi2.bmp/`）：`app-base`（亮色整壳）、
  `app-menu-real-1`（编辑菜单 11 行压顶）、`app-menu-real-3`（运行菜单单行）。

**第二/三批落地留档（2026-10-21，§12/§13）**

- 编辑器层几何权威：`src/appshell.rs:1084` `editor_rect_from`（兜底清单去 `header`）、
  `compose_layers` :5305（第 3 层「无视口整层不画」）、单测
  `editor_rect_never_falls_back_to_titlebar` / `compose_layers_skips_editor_without_viewport`。
- 窗口描边：`frame_rgb` :5363 + `window_frame_quads` :5381 + compose 尾部并入（`window`
  进一次性解构，`is_maximized()` 门控）+ 帧内像素断言 `edge_ok`（`base` 帧三边中点）。
- 事件模型：`crates/crabpad-runtime/src/vline/tree.rs`（`Node.on` 位掩码 / `on_bit` / `ON_PRESS` /
  `press_event` :736）、`crates/crabpad-runtime/src/vline/host.rs::tap(id,ev,x,y)`、`crates/crabpad-runtime/src/vline/mod.rs::tap_press` :90、
  四个 JS 入口的 `tap()` 单派发、`appshell.rs` 三条命中路由 + `tap_menu_title` +
  `main.rs` 六处 legacy 调用改 `tap_press`。
- 闸口数字：`cargo test --offline --release --lib` **417 passed / 0 failed**；
  `--shot-app-full target/shot-1021/reg18` → **26 帧 `done fails=0 ... PASS`**，
  关键留痕 `frame edge=[141,141,144]`、`press miss_editor=true title_mousedown=true`。
- 真机取证（`target/` 已 gitignore，不入主干）：`reg18/screen.png` = BitBlt 桌面 DC 上
  `GetWindowRect` 2160x1440 的**屏幕真值**（四边 2px 恒 `141,141,144`）、
  `reg18/screen-tl.png` 左上角目视、`reg18/{ws-sidebar,tabs-bar,base-status,tabs-status}.png`
  图标/分带目视。**PrintWindow 那份（`reg18/live-window.png`）不可用于像素断言**——
  它给无边框 winit 窗合成出假标题栏并整窗缩一半，正是 §11.5 血训的又一实例。
- 打包：`tools/package-app.ps1` 已重出 `target/dist-app/crabpad-vline/`（bundle 与
  `assets.manifest.json` 同步，exe 与 `target/release/gui-poc.exe` MD5 一致），
  真机启动即上面对账帧的来源。

**第四批落地留档（2026-10-21，§12.5–§12.6）**

- 应用图标：重写 `build.rs`（工作树里原本没有——裁剪工作树，148 个 HEAD 跟踪文件不在
  盘上；`rc.exe` 先查 PATH，再扫 `Windows Kits\10\bin\*\x64`
  取最高版本；找不到只 `cargo:warning` 不失败）+ 新增 `src/appicon.rs`
  （`MAIN_ICON_ID = 1` / `attach()` 挂 32 与 16 两档）；接线只一行——
  `src/appshell.rs` `resumed()` 里 `create_window` + `set_ime_allowed` 之后。
  零新 crate、零新 windows-sys feature（`IconExtWindows` / `WindowExtWindows` 都在 winit）。
- **回主干待裁决**：`build.rs` 在 git 里是 ` M`（我重写了主产品继承来的那份），
  丢掉的只有「ui/dist → `OUT_DIR/assets_table.rs` 内嵌资产表」那一段——V 线 src
  对它零引用（走外置 bundle），所以功能无差；但主产品**必须**保留那段。合并时
  不要把 V 线这份整体覆盖过去。
- 首屏落位（§12.6，⑨ 复核整屏真值时自查发现）：`src/appio.rs` 增
  `primary_work_area()`（`SPI_GETWORKAREA`）+ `place_in_work_area()`（纯函数：
  先钳尺寸再居中），`src/appshell.rs:5445` 建窗后按 `START_LOGICAL * scale_factor`
  请求值落位。同样零新依赖、零新 feature。
- 闸口数字（本批终态）：`cargo test --offline --release --lib` **419 passed / 0 failed**
  （+2：`main_icon_id_is_first_rc_icon`、`place_in_work_area_centers_and_clamps`）；
  `--shot-app-full target/shot-1021/reg20` → 26 帧 `fails=0 PASS`；
  包 `target/dist-app/crabpad-vline/` 32.6 MB（图标资源 +0.4 MB）。
- 取证（`target/` 已 gitignore）：`icon-probe.ps1` + `iconprobe.cs`（资源表枚举——
  新 exe `group_icon=#1..#9` / `icon_frames=#1..#54` / `version=#1`，旧包三项全空）、
  `icon-verify.ps1`（起包 → 活体 `WM_GETICON` 非 0 → `GetWindowRect` → 整屏 BitBlt）。
  两轮对照：`reg19/screen-full.png` = 图标已上任务栏但窗口 `@441,441`（底边压任务栏）；
  `reg20/screen-full.png` = 同一探针 `2160x1440@360,192` + `WM_GETICON` 双非 0，
  裁 `reg20/bottom-band.png` 见状态栏「就绪」完整在场、`reg20/taskbar-app.png` 见橙色 Ci。
  `reg19/taskbar-app2.png` 是图标那一半的首次目视。
  **取证脚本血训**：别在 .ps1 里用 here-string 内嵌 C#——一次报「using 指令必须位于
  最前」（here-string 没被认出，指向的行完全对不上），一次一个 `[IntPtr]Zero` 笔误
  被报成「try 缺少 catch/finally」。改成 C# 独立 `.cs` + `Add-Type -Path` 后，
  报错行号立刻回到真实位置。

**第五批落地留档（2026-10-22，§14）**

- 阴影表示法：`src/render/scene.rs::QuadInstance::shadow`（48B 契约不变，`uv` 复用为
  `shape`）+ `src/render/quad.wgsl` 的 `shape.x == -3.0` 分支 +
  `crates/crabpad-runtime/src/vline/paint.rs::push_shadow`（单层，`pad = max(blur,1)`）。零新 crate、
  零新 windows-sys feature。
- 声明同源：`crates/crabpad-runtime/src/vline/style.rs::parse_box_shadow` 提 `pub(crate)`；
  `crates/crabpad-runtime/src/vline/product_sheet.rs`（`Palette::shadow_menu` 三主题 + `.menu-popup` 消费）；
  漂移锁 = 单测直接 `include_str!("native-styles.tbl")` 取 `--shadow-menu` 逐主题比对。
- 像素闸门：`src/appshell.rs` 的 `card_shadow_row`（按 `--surface` 找卡片最宽行，
  取等长行的中位避开圆角）+ `shadow_ramp_stats`（缘外 4 列是 1px 边框抗锯齿，必须跳过，
  否则首样跳 133 级把好帧判死——单测
  `shadow_ramp_stats_skips_the_card_border_antialiasing` 钉住这点）。
  找不到卡片行或缘外不足 210px **一律判失败**，不静默放行。
- 闸口数字：`cargo test --offline --release --lib` **423 passed / 0 failed / 1 ignored**
  （+4：analytic quad、spread 语义、tbl 漂移锁、ramp 合成波形；-1：旧多层实心断言删除）；
  `--shot-app-full target/shot-1021/reg23` → 26 帧 `fails=0 PASS`，
  关键留痕 `dialog shadow ramp len=73 plateau=7 jump=1 drop=33`、
  `settings shadow ramp len=73 plateau=6 jump=1 drop=35`；包 32.6 MB 复跑逐字一致。
- 对照取证（`target/` gitignore）：`reg20/dialog-card.png`（四圈洋葱）vs
  `reg23/dialog-card.png`（一层柔投影）、`reg20|23/menu-card.png`、`reg20|23/settings-card.png`；
  扫描线读数脚本 `target/shot-1021/ramp.mjs`（BMP 直读 + 卡片最宽行定位）与
  `target/shot-1021/probe.mjs`（任意行区间逐列亮度）。
  **手法血训**：卡片行定位不能用「窗高中点」——msgbox 按 `--dialog-top` 顶部锚定，
  `h/2` 那行整行是遮罩（第一次跑出的 ramp 全是 157 平线，差点把「无阴影」读成「无台阶」）；
  必须按色找最长段，且等长行取中位。

**第六批落地留档（2026-10-22，§15–§17）**

- 闸口数字（本批终态）：`cargo test --offline --release --lib` **428 passed / 0 failed /
  1 ignored**（+5：属性选择器、透明底边框环、align-self 三态、hover 链差集、hover 路径序）；
  `--shot-app-full target/shot-1022-final3` → **24 帧 `fails=0 PASS`**；关键留痕
  `window_icons PASS（三钮墨迹居中 ±2px）`、`find_geometry panel=896,104 1240x243
  texts_inside=5 first_y=143`、`menu_hover PASS（悬停切换 + 移出关闭）`；
  `cargo build --offline --release` 零警告。
- 代码落点：`crates/crabpad-runtime/src/vline/tree.rs:649`（`type='…'` 匹配键）/ `:1063`（属性选择器回归）、
  `crates/crabpad-runtime/src/vline/paint.rs:248`（`QuadInstance::ring`）、`src/render/quad.wgsl:92`（`-4` 环）、
  `crates/crabpad-runtime/src/vline/style.rs:415`（align-self 三态）、`src/appshell.rs:1437`（hover 链差集）、
  `:4968`（`refresh_hover` 派发）、`:6968`（三钮像素闸门，按 button rect 量）、
  `:7022`（菜单链路检查）。
- UI 落点（**主工作树** `te/ui/src`）：`App.vue` 三枚内联 SVG、`styles.css` 的
  `.window-controls button svg` 尺寸、`components/MenuBar.vue` 的 nav `mouseleave`；
  `node tools/build-ui.cjs` 重建 bundle（app-full-bundle.cjs 431.7 KB），工作树镜像
  逐字节同步；`native-styles.tbl` 从主工作树 CSS 重编（674 条规则）。
- 出图（`target/` gitignore）：`target/shot-1022-fix/titlebar.png`（三钮矢量图标）、
  `find-crop3.png`（查找弹窗终态）、`app-find.bmp`（修复前）；本批末轮帧目录
  `target/shot-1022-final3/`。
- 打包：`tools/package-app.ps1` 重出 `target/dist-app/crabpad-vline/`（32.6 MB，lang=16，
  三 bundle 齐全）；包内 `crabpad.exe --shot-app-full` 复跑 24 帧 `fails=0`，上述三条
  关键留痕逐字一致。

**第七批落地留档（2026-10-22，§18；第六批追补）**

- 闸口数字（本批终态）：`cargo test --offline --release --lib` **428 passed / 0 failed /
  1 ignored**；`--shot-app-full target/shot-1022-menu-visual` → **25 帧 `fails=0`**
  （帧数 24→25），关键留痕 `menu_hover PASS（悬停切换 + 移出关闭）`、
  `menu_sub PASS=true`；`cargo build --offline --release` 零警告；
  `tools/package-app.ps1` → 32.6 MB，包内 exe 25 帧同 PASS。
- 代码落点：`src/appshell.rs`（`chrome_hit_tree` 字段 + compose 末尾缓存解析副本；
  `refresh_hover` 命中/`hover_path` 改读缓存；`shot_menu_hover_defect` 扩五段；
  `shot_point`/`shot_menu_submenu_rect`/`shot_hover_under` 等合成指针 helper；
  第 25 帧 `menu-sub` 驱动臂与断言）。
- UI 落点（**主工作树** `te/ui/src`）：`components/MenuBar.vue` 的 `hoverOpen`；
  `styles.css` `.submenu` 改 `left:100%; margin-left:-4px`；bundle 重建
  （442,058 B），工作树镜像逐字节同步；`native-styles.tbl` 重编（696 解析 / 674 入表）。
- 出图（`target/` gitignore）：`target/shot-1022-menu-visual/`（25 BMP）、
  `target/menu-sub-crop.png`（子菜单贴父下拉右侧目视）、
  `target/shot-1022-menu-repro/`（修复前 FAIL 留档）、`target/shot-1022-packaged/`
  （包内复跑）、`target/native-styles-report.json`。
- 教训：绘制/命中必须同源解析树；合成输入调用后要重建 layout（帧内滞后一步）；
  `calc(100% - 4px)` 的 inset 百分比会整条静默失效；原生内容盒 vs Chromium padding box
  的 9 逻辑 px 差异要写进容差；「移入子菜单」断言须先验几何再验 hover 归属。



**第八批落地留档（2026-10-22，§19）**

- 闸口数字（本批终态）：`cargo test --offline --lib` **432 passed / 0 failed / 1 ignored**；
  `cargo check` 零警告；前端 `npm test` **83/83**；
  `--shot-app-full target/shot-1022-sif32` → **28 帧 `fails=0`**（`menu_sub PASS=true`、
  `sif_open/sif_typed/sif_closed` 三段 PASS），sif28/29/30 三连跑无抖动。
- 代码落点：`src/appshell.rs:1149` `editor_rect_from`（上缘取 `.editor-stack`；
  回归断言在该文件单测第三段）、`shot_relayout_chrome` / `shot_point`（合成输入后重算布局）、
  `step 24` 臂首 `pump_bridge()`；`app-full-entry.js` `patchProp` 的 `__className` 同步；
  `ui/src/components/SearchInFilesPanel.vue`（三行分组、`patternEl` 模板 ref、
  `tagName` 判定、`searched` 空态）；`ui/src/styles.css` `.sif-*` 重做 +
  `.btn.primary:disabled`；`ui/src/i18n.ts` `sif.title/noResults/replaceHint`。
- UI 真源仍在主工作树 `te/ui/src`，工作树镜像逐字节同步；`node tools/build-ui.cjs`
  重打 bundle（434.8 KB），`native-styles.tbl` 从主工作树 CSS 重编（686 条规则）。
- 出图（`target/` gitignore）：`target/shot-1022-sif32/app-sif-open.png`、
  `app-sif-typed.png`、`app-menu-sub.png`；修复前对照 `target/shot-1022-sif13/`。
- 教训：面板「透明」不一定是背景色问题——先查**编辑器层的视口几何**是否压过面板；
  假 DOM 无 `querySelector` / `HTMLElement` 基类，组件里的浏览器惯用法要逐条降级；
  `margin:auto` 在原生子集里恒 0，右对齐只能用 `flex:1` 占位。
