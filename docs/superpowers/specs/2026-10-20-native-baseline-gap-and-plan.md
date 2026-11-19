# 原生架构「基础盘」完成度分析与实施方案

> 状态：**A1/A2（= v2 M2）与 A3 布局含 A.4 CSS 切主从（= v2 M1 ①–⑥）已实施并验收（2026-10-21）**；
> 控件交互 M3.1（`:hover`/`:focus`/`:focus-within`/`:disabled` 注入）与 **M3.2 select 展开与选中**
> 均已完成；下一步是 M3.3 input/textarea 键盘与 IME、M3.4 容器滚动（v2 §6.5 起）。
> 下文 §0–§2 的代码取证是分析期快照，涉及「主题/字号/字体零接线」与「布局塌陷」的结论已由
> A1/A2/A3+A.4 落地，已在各节标注；input/滚动缺口仍成立（select 缺口已于 M3.2 收口）。
> 工作树：`.worktrees/gui-renderer`，分支 `gui/renderer-poc`，HEAD `e19fb49`（未新增提交）
> 基线：`cargo test --offline --release --lib` **392 passed / 0 failed / 1 ignored**；
> `--shot-app-full` **十八帧 fails=0**（M3.2 收口后实测，`target/shots-m32`）
> 取证方式：源码逐行核对 + 十一帧截图（2160×1440，分析期）+ 样式表机械统计；分析期零代码改动

---

## 0. 结论摘要

用户的判断（m09293「最新 exe 并未实现这些功能」）**属实，且性质比"未实现"更糟**：

- **编辑器内核是真的**：rope + 事务 + 撤销重做 + 选区 + IME 输入 + 剪贴板 + 大文件窗口 + Monarch 语法高亮 + wgpu 自绘，全部可用。
- **壳层组件也是真的**：`--app-full` 跑真实 `App.vue`（QuickJS 里的 Vue 3），菜单栏/标签栏/状态栏/侧栏/消息框都真实渲染并响应点击。
- ~~**但「设置 → 呈现」这条链整条不存在**~~：主题、字号、行距、字体族全部只有 `settings.json`
  持久化，**没有任何一行生产代码消费它们**。用户在设置面板里改字号/主题，写盘成功、回包成功、
  UI 高亮切换成功，**画面一个像素都不会变**。
  **→ 2026-10-21 已修复（A1/A2 = v2 M2，见 §3）**：主题三值可切、字号/行距/界面字号/字体族
  全部驱动渲染并即时生效；三主题帧 + 字号帧 + 369 单测为证。
- **布局引擎缺三项基础能力**（`display` / `position` / `overflow`），导致设置弹窗与查找面板**结构性塌陷**（已由截图实证：设置面板行错位、查找面板首行被裁）。
  **→ 2026-10-21 已修复（A3.1–A3.3 + A.4，见 §3）**：display/position/inset/overflow 全链路接通、
  CSS 规则表切为权威层（生效率 655/656 = 99.8%），设置弹窗与查找面板几何断言入帧回归。

一句话：**功能面（75 桥命令）已 100% 分派，但基础盘的"看得见"部分约等于 0。**

---

## 1. 逐项完成度（用户点名的五类）

### 1.1 颜色（主题：护眼 / 不护眼）

| 层 | 状态 | 证据 |
|---|---|---|
| 样式表三套色板 | ✅ **100% 就绪** | `crates/crabpad-runtime/src/vline/native-styles.tbl:6-8` 三个 `:root` 块：裸 `:root`（浅色 `--chrome #f5f5f7` / `--surface #ffffff` / `--text #1d1d1f`）、`data-theme='dark'`（`#1e1e20` / `#252528` / `#e8e8ea`）、`data-theme='green'`（护眼 `#cfedd4` / `#c7edcc`） |
| 变量解析链 | ✅ 就绪 | `crates/crabpad-runtime/src/vline/cssrules.rs:135 theme_vars(&self, theme)` 按 (specificity, 源序) 覆盖；`cssrules.rs:390 resolve_value` 支持 `var()` + `calc()`/`clamp()`；单测 `cssrules.rs:597-605 three_themes_resolve_distinctly` |
| 主题名映射 | ✅ 就绪 | `crates/crabpad-runtime/src/vline/tree.rs:321-328 theme_name()`：`Light→"light"` / `Dark→"dark"` / `Green→"green"` |
| **设置值 → ThemeKind** | ✅ **已接线（A.29）** | `appshell.rs::theme_kind()` / `editor_theme()` 从 `effective_settings().theme` 同源解析，未知值回退 Dark；`a29_theme_kind_and_editor_theme_agree` 锁两处一致 |
| **应用到渲染** | ✅ **已接线（A.29）** | AppShell 合成/命中/菜单浮层/`make_surface`/大文件窗口全部走 `theme_kind()`/`editor_theme()`；已开标签即时 `set_theme`。残余：传统 `--vline` 演示离屏路径（`main.rs`）仍硬编码 Dark，不承载 AppFull 验收 |
| 编辑器 token 配色 | ✅ **三套（A.29）** | `render/theme.rs::light()/green()/dark()/from_setting()`；行号栏/选区/token 色随主题切换，三主题帧断言行号栏底色 |

**缺口 = 一处接线 + 两个新构造器**。样式表层不用动。

### 1.2 字号 / 行距 / 字体族

| 项 | 状态 | 证据 |
|---|---|---|
| 设置项存在 | ✅ | `appstore.rs` 持久化 `fontFamily` / `fontSize` / `lineHeight` / `uiFontFamily` / `uiFontSize` |
| **编辑器字号** | ✅ **设置驱动（A.30）** | `Scale::from_settings`：`fs = clamp(fontSize,8..40) * dpi`；`settings_put` → `apply_render_settings` 重建 Scale 并重绘 |
| **行距** | ✅ **设置驱动（A.30）** | `lh = fs * clamp(lineHeight,1.0..3.0)`；`fontsize-20` 帧以行号顶距 60 像素实证 |
| **界面字号** | ✅ **设置驱动（A.30）** | `Scale.ui_fs` 注入 `--ui-font-size`（`chrome_vars`），compose/命中/菜单浮层共用 |
| **字体族** | ✅ **已接线（A.31）** | `Style.font_family: Option<Vec<String>>` + 继承；`fontFamily`→`cjkFontFamily`→`monospace` 回退列表；绘制（scene/paint）与测量（view 四函数 + IME/命中）双端同族 |

**设置是"假开关"的直接机制（已修）**：`settings_put` 现在合并 → `store.set_editor` →
`persist()` → **`apply_render_settings()`**（重建度量、已开标签换肤换族、`push_state`、重绘）。
分析期此处确实到 `persist()` 即结束，用户改字号「JSON 变了、画面不变」。

前端侧反而齐全：`ui/src/App.vue:178` 写 `document.documentElement.dataset.theme`、`:208-210` 写 `--ui-font` / `--ui-font-size` —— 但这些在原生宿主下**全部落进 `monaco-shim.js:588-686` 的只记不用桩对象**（`setProperty` 只写进闭包里的 `cssVars`），宿主对 `__monacoShimCssDiag` 零调用。

### 1.3 布局（弹窗、面板）

**机制性根因：`display` / `position` / `overflow` 三项 CSS 核心属性不支持。**

- `crates/crabpad-runtime/src/vline/layout.rs:237` `display: Display::Flex` **恒定 Flex**，`flex_direction` 缺省 `Row`（`:238`）。
- 而 `ui/src/styles.css` 387 个规则块里 **306 块没有 display 声明**（CSS 默认 block = 纵向堆叠）⇒ 这些块在原生层**全部被横排**。这就是设置面板每行元素横向串位、pill 行与标签脱节的根因。
- 属性丢弃实测（`native-styles.tbl` 672 条含普通属性的规则）：**416 条（61.9%）至少含 1 条引擎不认识的属性**，其中 **72 条整体失效**（全部属性都不被支持）。Top 丢弃项：`display` 157、`border` 简写 99、`cursor` 58、`overflow` 51、`white-space` 49、`position` 43、`text-overflow` 29、`z-index` 19、`box-shadow` 18、`flex-wrap` 18、`font-family` 13。
- `crates/crabpad-runtime/src/vline/style.rs` 的 `"x" =>` 分支只有 43 组属性，**无 position/display/overflow/box-shadow/white-space/font-family/z-index**。`position_absolute` 在注释里被明确说成「控件层无绝对定位，浮层用 `align_self_end` 布尔右靠」（`style.rs:77-78`）。
- `layout.rs` 遍历子节点**不过滤**（`:133/:174/:192/:224`）⇒ `display:none`（tbl 里 7 条）无效。`v-show` 在前端 4 处使用。
- `src/**` 对 `scissor|clip_rect|set_clip` **零命中** ⇒ `overflow:hidden`（tbl 里 45 条）不可能生效，滚动容器内容溢出绘制。
- vline 层**无容器滚动状态**（`scroll` 仅 3 处 cosmic-text 内部 `shape_until_scroll`）。
- `VLayout` 的 taffy 映射（`layout.rs:231-301`）已覆盖 flex 全套 + padding/margin/gap/border/size/min/max —— **taffy 本身支持 `Display::Block` / `Position` / `inset`**（`taffy 0.14` 默认特征含 `block_layout`、`grid`、`float_layout`），是**上层没把 CSS 值送进去**。

**当前实际观感（分析期十一帧实证；主题/字号帧已于 2026-10-21 补齐为十五帧）**：
- ✅ 菜单栏（六项齐全，文案正确）、标签栏、状态栏、侧栏目录树、空态页、消息框（`ask`/`alert` 真原生组件）
- ⚠️ 设置弹窗：卡片位置对、宽度对（680 逻辑），但**行内元素横向串位**、`field-row` 的 label 宽度不受控、stepper/pill 与标签不在一行、底部溢出
- ⚠️ 查找面板：浮层位置对（右上），但**首行被裁掉**，只剩「+ 添加条件 / 请填写条件文本 / 按行匹配·不支持跨行」

### 1.4 弹窗与控件交互

| 控件 | 状态 |
|---|---|
| 原生消息框（确认/警告/错误） | ✅ 真组件（`Overlay::Dialog` + `VlineApp::new_overlay("dialog")`） |
| 菜单栏下拉 | ✅ 开合正常（走 `menu.open` act + `open_menu(idx)` 建独立 overlay 层） |
| 按钮点击（含弹窗确定/取消） | ✅（`tree.clickable` + `VlineApp::tap(id)` → Vue 事件） |
| **`<select>` 下拉展开** | ❌ **未实现**。tbl 对 `modal select` 只给样式（`native-styles.tbl`），`sheet.rs:289-295` 只设 `flex_shrink` / `min_width`；无展开浮层、无选中回填 |
| **`<input>` 文本编辑** | ❌ 未实现。设置面板的字体名/数字输入不可编辑（stepper 的 +/− 可用，因为那是 button） |
| 滚动容器 | ❌ 未实现（弹窗内容超出即溢出，无内部滚动） |
| 焦点态 / hover 态 | ❌ hover 规则靠 `:hover` 链匹配但无鼠标状态注入；`:focus` 同理 |

### 1.5 菜单 / 快捷键 / i18n

- `appshell.rs:778 fn menu_items(idx)` **硬编码中文 3 组**（文件 7 项、编辑 6 项、帮助 1 项）。视图/运行/工具为空。
- `dispatch(action)`（`appshell.rs:4189`）只认 11 个 action，`_ => Ok(())` 静默丢弃。
- `locale` 设置零消费（无 i18n 层）。
- 无 `Ctrl+字母` 通用键位表（`KeyCode::Key[A-Z]` 零命中）。

> 注：**这条不影响基础盘验收** —— 因为 `--app-full` 档跑的是真实 `App.vue`，菜单是 `MenuBar.vue`（`ui/src/components/MenuBar.vue:111` 六组齐全、主题子菜单三值齐全）；`menu_items` 只服务 `--app`（App 骨架）与 `--app-full` 的**弹出层**（`open_menu` 建的是 `app-entry.js` 的 `AppMenu`）。所以用户在真实运行里看到的菜单来自前端，不缺项。**但下拉弹出层本身用的是 `app-entry.js` 的简化版**（`app-entry.js:357-427`），样式与 `MenuBar.vue` 的 `.dropdown` 不完全一致。

---

## 2. 差距量化

| 维度 | 当前 | 目标 |
|---|---|---|
| 桥命令面 | 75/75 已分派 | 75/75 功能对齐 |
| 样式规则有效率 | 256/672 完全生效（38.1%）——**M1 未动** | ≥95% |
| 三主题可用 | ✅ **3/3 可切换**（A.29；chrome + 编辑器同源） | 3/3 可切换 |
| 编辑器字号可调 | ✅ **是**（设置 8–40 钳位，面板 10–24） | 是（10–24） |
| 界面字号可调 | ✅ **是**（9–24 钳位） | 是（12–16） |
| 行距可调 | ✅ **是**（1.0–3.0 钳位，面板四档） | 是（1/1.2/1.5/2） |
| 字体族可调 | ✅ **是**（`fontFamily` + `cjkFontFamily` 回退列表，绘制与测量同源） | 是 |
| 弹窗布局 | 塌陷——**M1 未动** | 与老壳一致 |
| 控件交互 | 按钮/菜单 + **M3.1 悬停/焦点态（已完成）** + **M3.2 select 展开与选中（已完成）** | + input/滚动 |

**补齐 43 组 CSS 属性后，规则完全生效率可达 641/672 = 95.4%**（剩余 16 种低频项：animation/content/color-scheme/appearance 等，可如实降级）。

---

## 3. 实施方案（五个阶段，可分次验收）

原则：**每阶段独立可验收、可回退；先接线后扩引擎；所有验收必须像素/几何实证，不接受"代码看起来对"。**

### A1 —— 主题接线（最小闭环，风险最低）

1. 新增纯函数 `theme_kind_from_settings(&serde_json::Value) -> ThemeKind`（`"light"`/`"green"`/`"dark"`，非法回退 `Dark`）。
2. `AppShell` 增字段 `theme: ThemeKind`，`AppShell::new` 时从 `store.editor()` 算；`settings_put` 末尾重算（**同一次调用内**，无需额外事件）。
3. 7 处硬编码改 `self.theme` / 参数透传。
4. `src/render/theme.rs` 增 `Theme::light()` 与 `Theme::green()`：
   - Light：Monaco Light+ 配色（bg `#FFFFFF`、text `#000000`、keyword `#0000FF`、string `#A31515`、comment `#008000`、selection `#ADD6FF`）
   - Green：护眼底 `#C7EDCC` + 在 Light token 表上按色觉对比度微调背景/选区
5. `make_surface` / 大文件窗口按 `self.theme` 选构造器。
6. 生效时机：`settings_put` 之后要求**已打开标签即时换肤**（`surface.set_theme()` 新 API），不只是新标签。

**验收**：`--shot-app-full` 增 3 帧（`theme-light` / `theme-green` / `theme-dark`），每帧断言 menubar 底色分别为 `#f5f5f7` / `#cfedd4` / `#1e1e20` 附近；单测断言三构造器 12 个色域两两不等 + `theme_kind_from_settings` 三值映射 + 非法回退。

**实施状态：✅ 已完成（2026-10-21，A.29）**。与本文原方案的差异（均为实测修正）：

- 未新增独立自由函数 `theme_kind_from_settings()`，而是 `AppShell` 上的
  `theme_kind()` / `editor_theme()` 两个方法——两处必须读同一个 `effective_settings()`
  并保持同一判据（`a29_theme_kind_and_editor_theme_agree` 锁死），拆成自由函数反而多一份
  来源。非法/缺键回退 Dark（与 `default_editor_settings()` 的缺省一致）。
- `Theme::light()/green()/from_setting()` 已落地；已开标签经 `surface.set_theme()` 即时换肤。
- **验收值按实际样式源修正**：titlebar 层引用 `--surface`，实测 `(255,255,255)` /
  `(199,237,204)` / `(37,37,40)`；statusbar 实测 `(245,245,247)` / `(207,237,212)` /
  `(30,30,32)`；同时断言编辑器行号栏底色与编辑器主题一致（防止 chrome/编辑器割裂）。
  「同一属性在 CSS 与 `sheet.rs` 各取一个值」正是 A3/A4 切主从要收口的裂缝
  ——**已由 A.4 收口（2026-10-21，plan-v2 §6.3）**：statusbar 亦取 `--surface`，
  上述 statusbar 实测列作废，现行断言为双带 surface。
- 残余：传统 `--vline` 演示离屏路径仍硬编码 Dark（不承载 AppFull 验收）。

### A2 —— 字号 / 行距 / 字体族接线

1. `Scale(f32)` → `Metrics { dpi, font_size, line_h, pad, ui_font_size }`：
   - `font_size = settings.fontSize * dpi`
   - `line_h = font_size * settings.lineHeight`
   - `pad = 8.0 * dpi`（不变）
   - `ui_font_size = settings.uiFontSize * dpi`
2. `Scale` 全部 19 处消费点改名（`scale.font_size()` 语义不变，只是值来源变），**调用点零改动**，降低回归面。
3. 样式层：`Style` 增 `font_family: Option<String>` + `style.rs` 增 `"font-family"` 分支（取首个非 `inherit` 候选）+ `"font"` 简写（只取 family 部分）。`tree.rs resolve_native_styles_scaled` 增参 `ui_font_family`，注入 `--ui-font` 变量（覆盖 tbl 里未被定义的 `--ui-font`）+ 覆盖 `--ui-font-size`。
4. 渲染层：`LineSpec` 增 `family: Option<&'a str>`；`render/scene.rs:487` 与 `vline/paint.rs:134/:174`、`vline/layout.rs:99` 的 `Attrs::new()` 链上 `.family(Family::Name(name))`（`None` 时用 `Family::SansSerif` 保持现状）。
5. `measure()`（`appshell.rs:876-885`）同步带 family，否则光标/命中与绘制会错位。

**验收**：
- 单测：`Metrics::from_settings` 四组输入（默认/字号 20/行距 2.0/DPI 1.5）断言 4 个度量值；`style.apply("font-family", ...)` 解析；`Attrs` 带 family 时 `measure` 结果与 `SansSerif` 不同。
- 帧：`--shot-app-full` 增 `fontsize-20` 帧，断言文本行高几何（`layout_dump` 的 statusbar 带高度）随字号变化。
- 现有测试必须保持全绿（收口实测 **369** passed / 0 failed / 1 ignored）。

**实施状态：✅ 已完成（2026-10-21，A.30 + A.31）**。与原方案的差异与实测值：

- 结构体保留名 `Scale`（未改名 `Metrics`），字段为 `dpi / fs / lh / pad_px / ui_fs`；
  调用点语义不变，改动面最小。派生规则与钳位：`fontSize 8..40`、`lineHeight 1.0..3.0`、
  `uiFontSize 9..24`，非法/缺键回退 `14 / 1.5 / 13`（脏配置不会渲染成空白）。
- `settings_put` 末尾新增 **`apply_render_settings()` 单点应用**：重建 `Scale` → 已开标签
  换主题+换族 → `push_state()` → `request_redraw()`。这是「假开关」问题的直接修复。
- `Style.font_family` 采用 **`Option<Vec<String>>`**（回退列表）而非单 String：cosmic-text
  `Attrs` 只能设一个 `Family`，绘制/测量取首项，但列表保留完整 CSS 回退链。
- **P0 根因修复**：原生根节点 CSS key 的 tag 原为 `"ROOT"`，`body { font-family: ... }`
  永不命中 → 字体族/正文字号继承断链。`tree.rs::css_key` 把根映射为 `"body"`（保留
  `:root`/`data-theme` 属性）。
- **测量同步（原方案第 5 步）已补收口**：`view::caret_x_family` / `byte_at_x_family` /
  `gutter_width_family` / `selection_rects_family` 带族参数，编辑视口（选区/查找命中/光标/
  行号栏）+ IME 锚点 + 鼠标命中全部传当前标签族；无族旧入口保留为 `&[]` 包装（逐位等价）。
- 帧验收：`fontsize-20` 实测 `fs=40 lh=60 dpi=2`，行号字形顶端间距 `gutter_dy=60`
  （容差 `2*dpi`），实现的是**像素几何**而不只是 `layout_dump` 数字。
- 单测基线：349 → **369 passed / 0 failed / 1 ignored**；十五帧 `fails=0`。

### A3 —— 布局引擎补齐（**风险最高，拆两步**）

**A3.1 属性映射扩展（不改缺省语义）——✅ 已完成 2026-10-21**
- `Style` 增：`display: Option<Display>`（`Block`/`FlowRoot`/`Flex`/`Grid`/`None`）、`flex_wrap`、`position: Option<Position>`（`Relative`/`Absolute`）、`inset: [Option<Dim>;4]`、`z_index`、`overflow: [Option<Overflow>;2]`、`box_shadow: Option<Shadow>`、`border` 简写（拆成 width + color + style 忽略）、`border-top/-bottom/-left/-right` 简写。
- `layout.rs to_taffy_style`：映射 `display`（`None` → taffy `Display::None`）、`flex_wrap`、`position` + `inset`。
- 布局遍历过滤 `Display::None` 子树（同时过滤命中测试与绘制）。
- 验收：单测断言 `display:none` 子树不占位不可点；`position:absolute` + `inset:0` 子节点几何 = 父节点盒。
- **实施记录（2026-10-21）**：完成。`display:none` 在建节点阶段整树过滤；`inset:0` 铺满包含块、
  `top/right` 锚定均有单测。单测 +8（解析 5 + 布局 3）。

**A3.2 缺省 display 语义切换（CSS 正确性）——✅ 已完成 2026-10-21**
- 无 `display` 声明时按 CSS 语义给 **`Block`**（而非当前恒 `Flex`）。
- 这一步会让现有十五帧**大面积位移**，必须逐帧用 `layout_dump` rect 对账修正 `sheet.rs` 手写覆盖与 tbl 规则。
- **可回退**：加环境变量 `CRABPAD_CSS_DISPLAY_DEFAULT=flex` 保留旧语义，便于差分定位。
- **实施记录（2026-10-21）**：按**标签级 UA 缺省**落地——块级标签（div/p/h1–h6/table/li…）→ Block，
  inline/表格行/自定义控件 → Flex（taffy 无 inline 布局的近似）。实测十五帧**零位移**：与
  legacy-flex 基线逐像素对比只有光标闪烁相位差异（可见容器的 display 均已由 CSS 规则显式给出）。

**A3.3 裁剪与阴影——✅ 已完成 2026-10-21（几何断言随 A.4 验收）**
- `paint.rs::PaintOp::Clip(Option<[f32;4]>)`：节点画完自身背景/文本后，按 `overflow-x/y`
  计算**子内容**裁剪盒（padding box）+ 与继承裁剪求交，空交集跳过整棵子树，子树结束回填外层；
  自身背景/边框不被自身 overflow 裁剪。滚动偏移与滚动条留 A4（输入链路尚无滚动量）。
- `render::SceneDraw::Clip(Option<[f32;4]>)` + `draw()` 动态 `set_scissor_rect`：
  帧坐标 → 像素整数（左/上 floor、右/下 ceil、钳到目标），空矩形跳过绘制直到撤销；
  单 pass 内与背景/文本交错绘制兼容。
- `paint.rs::push_shadow`：CSS `box-shadow` 逐层画同心圆角矩形（blur>0.5 时 4 层，
  alpha = 声明 α × 0.16）；有 CSS 声明时取代旧 `modal/msgbox/menu-popup` 手写光晕，
  无声明时保留旧光晕。单测 +6（scissor 取整/GPU 实画/嵌套裁剪/padding-box/空盒/阴影层）。
- 实测：`384 passed / 0 failed / 1 ignored`；十五帧 `fails=0`；与 A3.2 基线逐像素对比
  布局零位移，差异仅光标闪烁与 CSS 阴影覆盖区（modal/msgbox 换真实 `--shadow-modal`、
  find-panel 首次有 `--shadow-menu` 阴影）。

**验收**：设置弹窗与查找面板两帧的几何断言（`field-row` 内 label 宽度 64、pill 与 label
同一行 y 坐标差 < 2px、查找面板首行文本 y 在面板 rect 内）+ 全 **15 帧** `fails=0` 不退化。
——15 帧已过；几何断言已随 A.4 CSS 切主从落地（2026-10-21，plan-v2 §6.3）：
`shot_settings_geometry_defect` / `shot_find_geometry_defect` 接入 step4/step7，
实测 label 定宽 64 逻辑 px、pill 中心 y 差 ≤2 逻辑 px、查找面板内 14 条文本落点（首行 y=134）。

### A4 —— 控件交互补齐

1. `<select>`：点击展开原生浮层（复用 `Overlay::Menu` 机制，或新建 `Overlay::Picker`），选中回写 Vue（经 `VLINE.tap` 同族通道 + `setProps`）。
   **✅ 已完成（M3.2，2026-10-21）**——新建 `Overlay::Picker`（独立 QuickJS runtime 的 picker 组件）；
   实测偏离原方案两处：① 选项真相在 JS 假 DOM，宿主经 `selectInfo` 取表、`selectPick` 落位并合成
   `input`/`change`（`v-model` 因此自然叫醒，不是 `setProps` 直改）；② select 渲染为单行控件
   （`__selectedLabel` 绘制 / `__selectMaxLabel` 量宽，option 子树不进布局）。执行记录 v2 §6.5。
2. `<input>` / `<textarea>`：复用宿主已有 IME + 键盘链路，焦点节点路由 `KeyboardInput` 到 JS（`VLINE.keyDown`）。
   （M3.1 已建立 `focus` 状态，M3.3 待做）
3. 滚动容器：`overflow:auto` 容器记 `scroll_y`，滚轮事件按命中容器路由。（M3.4 待做）
4. `:hover` / `:focus` 态：`CursorMoved` 记 `hover_id`，resolve 时把 `:hover` 链注入；`focus_id` 同理。
   **✅ 已完成（M3.1，2026-10-21，v2 §6.4）**

**验收**：真机交互冒烟（点击设置面板字体下拉 → 选一项 → 保存 → `settings.json` 落盘 + 渲染字号变化），脚本化到 `tools/smoke-*` 家族。
→ **M3.2 已按此口径达成**（真实点击 → `act('picker.pick')` → `selectPick` → change → v-model → 标签变化 + 收层），
落在 `--shot-app-full` 的 `pick`/`pick-applied` 两帧（十八帧 `fails=0`，`target/shots-m32`）；
「保存 → settings.json 落盘」这一段属宿主持久化，随 M3.3 输入链路一起补。

### A5 —— 收口

1. 帧序列 11 → 18（三主题 × 设置/基础 + 字号 + 查找）。**✅ 已达成**：M3.2 后
   `--shot-app-full` 恰为十八帧（新增 `pick-frame`/`pick`/`pick-applied`），`fails=0`。
2. 全量回归：`cargo test --lib` + 6 JS 检查 + 2 工具自测 + 5 Python 工具 + 前端 `node --test` + `vue-tsc`。
3. 文档同步：`README.md` / `AGENTS.md` / `CHANGELOG.md` / 台账。

---

## 4. 需要用户决定的事项

| # | 决策点 | 选项 | 我的建议 |
|---|---|---|---|
| D1 | 布局缺省语义 | (a) 按 CSS 语义缺省 `Block`（正确，但十五帧需逐帧重调）(b) 保留恒 `Flex` 只修显式 `display`（快，塌陷仍在） | **(a)**，因为塌陷根因就是 block 语义缺失，回避等于不修 |
| D2 | 主题配色来源 | (a) 严格对齐 Monaco Light+/Dark+（与老壳一致）(b) 自定更现代的配色 | **(a)**，老架构已验收过，减少争议 |
| D3 | 字体族范围 | (a) 固定候选（Consolas / 微软雅黑 / 宋体 / 黑体 / 楷体 / 仿宋，与设置面板现有下拉一致）(b) 读系统全部字体列表 | **(a)** 本轮，读系统字体列表留后续（要 EnumFontFamiliesW + 字体缓存失效处理） |
| D4 | 是否允许改前端组件 | (a) 只改宿主，前端 `ui/src` 保持原样（渲染层适配前端结构）(b) 允许前端配合调整 | **(a)**，前端是权威 UI 定义，改前端会让"同一份组件在 WebView 与原生下行为分叉" |
| D5 | 基础盘验收标准 | (a) 截图帧断言 + 单测 (b) 加真机交互冒烟（点击/输入/滚动真实驱动） | **(b)**，因为 A4 的控件交互无法用静态帧证明 |
| D6 | 本轮交付边界 | 是否 A1–A5 一次做完，还是 A1+A2 先交付验收 | 建议 **A1+A2 先交付**（主题与字体字号立刻可见），A3 布局单独一轮（改动最大） |

---

## 5. 明确本轮不做（延续既有边界）

- 会议域剩余 6 条（ASR/LLM 4 + 跨根迁移 1 + 其余 1）——已在台账登记。
- 插件执行形态（`main.js` 运行）——唯一阻塞项，待用户拍板。
- 宿主原生大文件窗口入口、`EditorHost` / `PreviewPane` 两桩的替换实现。
- 系统字体枚举（D3b）。
- Git 提交。
