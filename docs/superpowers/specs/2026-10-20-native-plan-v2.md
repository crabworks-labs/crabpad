# 原生架构实施方案 v2 —— 按「丢弃 WebView / 丢弃 Monaco / 自研 Vue 原生 GPU 渲染」重排

> 状态：**执行中（2026-10-21 接手 dsh）**——M2 主题/字体/字号接线已完成并验收（A.29–A.31）；
> M1 布局引擎 ①–⑥ **全部完成**（A3.1–A3.3 + A.4 CSS 切主从）；**M3.1 hover/focus 状态注入
> 已完成**（§6.4）、**M3.2 select 展开与选中已完成**（§6.5），M3.3 input/textarea 键盘与 IME、
> M3.4 容器滚动待做；D1–D6 **仍待用户拍板**，
> 执行期按各决策项下文「建议值」推进，不等于用户已裁定。
> 工作树：`.worktrees/gui-renderer`，分支 `gui/renderer-poc`，HEAD `e19fb49`（另有 2026-10-19
> 根工程融合的未提交改动，未新增提交）
> 基线：`cargo test --offline --release --lib` **392 passed / 0 failed / 1 ignored**；
> `--shot-app-full` **十八帧 fails=0**（M3.2 收口后实测，含下拉展开/选中两帧，shot 目录 `target/shots-m32`）
> 前版：同目录 `2026-10-20-native-baseline-gap-and-plan.md`（v1 按「基础盘五类」排，已被本文取代）
> **代码状态**：报告正文的取证数字是 dsh 分析期快照；A.29–A.31、A3.1–A3.3 与 A.4 已按
> §6.1/§6.2/§6.3 落地，M1/M2 相关「零接线/加法层」陈述已在该节标注失效，其余缺口（控件/编译器）仍成立。

---

## 0. 先把目标拆成可验收的三个命题

用户 m10314 原话：「丢弃 WebView、丢弃 Monaco、自研基于 vue 原生的 gpu 渲染」。

拆成三条，逐条实测当前达成度：

| 命题 | 当前状态 | 实测证据 |
|---|---|---|
| ① 丢弃 WebView | ✅ **已真正达成** | `src/**` 对 `ICoreWebView2` / `CreateCoreWebView2` / `CoreWebView2Controller` **零命中**；`Cargo.toml` 无任何 WebView feature；产物无 Chromium |
| ② 丢弃 Monaco | ⚠️ **半达成，且有假象** | 运行时被 `monaco-shim.js` 短路（`G.monaco = monacoApi` @498，命中 `loadMonaco` 的 `if (window.monaco) return`）；**但** `ui/public/vendor/monaco/` 仍 **118 文件 / 7.5 MB 入库（git tracked）**，`ui/src` 内 monaco 引用 **333 处 / 26 文件**，其中**真实运行时调用 211 处** |
| ③ 自研 GPU 渲染 | ✅ **渲染层已自研** | wgpu 30 自绘，`src/render/`（scene/atlas/quad.wgsl）+ `crates/crabpad-runtime/src/vline/`（tree/layout/paint）全自研，零第三方 UI 框架 |
| ④ 「基于 Vue 原生」 | ❓ **歧义，必须您定** | 见 §1 |
**结论：三条里 ①③ 已达成，② 是假达成（API 面还在，只是被垫片顶替），④ 决定后面全部工作量。**

---

## 1. 唯一的根本歧义：「基于 Vue 原生」= 保留 Vue 运行时，还是编译掉它？

同一个词能指两条完全相反的路线，工作量差一个数量级：

### 路线甲：Vue 运行时长期保留，只把渲染换成自研 GPU（= 当前架构）

```
ui/src/**.vue ──esbuild──▶ app-full-bundle.cjs ──QuickJS(rquickjs 0.14)──▶ Vue 3 runtime-core
                                                                              │ RendererOptions
                                                                              ▼
                                                                    vline ops 流 (\x1e/\x1f)
                                                                              ▼
                                                          Rust tree.rs → taffy layout → wgpu 自绘
```

- **含义**：「基于 Vue 原生」= 组件仍用 Vue 写、Vue 响应式仍负责状态驱动；「自研 GPU 渲染」= 不用 DOM、不用 WebView，用 wgpu 画。
- **现状**：**这就是今天跑的东西，已证实（非推测）**。`crates/crabpad-runtime/src/vline/host.rs:9` `use rquickjs::{Context, Function, Object, Runtime}`、`:29` `Runtime::new()`、`:32` `Context::full(&rt)`；`app-full-bundle.cjs`（438,157 B / 75 行，esbuild `minify: true`）第 2 行是 **70,014 字符的 minified Vue 3.5.42 runtime-core 实体代码**，其中 `__v_isRef`、`__vccOpts`、`__isSuspense`、`__isTeleport`、`asyncDep`、`_v_skip` 均出现在真实代码上下文（非 license banner；banner 只在第 52–57 行）。
  > **判据教训**：用未压缩函数名（`createVNode`/`reactive(`/`effectScope`）扫描 minified bundle 会得到全 0 命中，**不能**据此断定「Vue 不在跑」——minify 会把它们改名为 `dt` 之类的短标识符。可靠判据是 **minify 不会改的字符串字面量/属性名**（`__v_isRef`、`__vccOpts` 等）。
- **代价**：保留 QuickJS + Vue runtime（约 440 KB bundle 解析，启动需 16 MB 栈线程）。
- **收益**：`ui/src/**` **零改动**红线可守；组件开发体验与老架构完全一致。
- **与规格冲突**：`docs/superpowers/specs/2026-10-13-vue-to-native-compiler-design.md:12` 决策②写的是「**去掉 QuickJS，全部编译到 Rust**」。走甲路 = **撤销该决策**。

### 路线乙：编译掉 Vue runtime，产物 = 原生 IR + 极薄运行期（= 规格原定路线）

```
ui/src/**.vue ──vue-nativec（构建期）──▶ native-ui.ir (JSON)
        │  ① SFC 解析（@vue/compiler-sfc）
        │  ② <template> → 原生 IR（静态树 + 绑定/条件/循环）
        │  ③ <style> + styles.css → 样式规则表（已落地 = 阶段 A）
        │  ④ <script setup> → 状态机/逻辑描述（最难，阶段 C）
        ▼
Rust 运行期：IR 实例化 + 极薄 signal/effect + 事件派发 + wgpu 自绘
        （无 QuickJS、无 Vue runtime、无 ops 流解析）
```

- **含义**：「基于 Vue 原生」= 以 Vue SFC 为**唯一源码形态**（作者仍写 .vue），但**运行期不再有 Vue**；「自研」= 编译器 + 极薄运行期都是自己的。
- **现状**：**阶段 A 已落地**（`crates/crabpad-runtime/src/vline/cssrules.rs:84` 解析 `native-styles.tbl` 673 条规则）；**阶段 B/C 完全未开始**（`tools/vue-nativec/` 只有 4 个文件，全是 CSS 相关）。
- **代价**：这是真正的大工程，见 §2。
- **收益**：真去掉 QuickJS（bundle 440 KB → IR JSON）；漏项从「运行期静默错」变「编译期报错」；启动更快。
- **风险**：阶段 C（把 7,645 行 TS + 8,245 行 SFC 逻辑编译成 Rust）是**数百小时级**工作，且插件 `main.js` 无处运行（台账 §3 唯一阻塞项）。

### 判定要点（供您选）

> 您说「**基于 vue 原生**」——如果意思是「Vue 还是我的开发形态、别让我改组件写法」，那**甲路**已经满足，剩下的只是把 Monaco 真正挖掉 + 把基础盘做完。
> 如果意思是「最终产物里不许有 JS 引擎」（规格原文），那是**乙路**，要接受阶段 B/C 的工期。

**这个选择决定后面所有排期，是 D1。**

---

## 2. 若选乙路：编译器阶段 B/C 的真实工作量（实测数据）

| 输入面 | 实测规模 | 阶段 |
|---|---|---|
| `.vue` 文件 | **26 个 / 8,245 行**（组件 284 KB、meeting 99 KB） | B |
| `.ts` 文件 | **38 个 / 7,645 行**（stores 80.9 KB、bridge 87.7 KB） | C |
| `styles.css` | 1,180 行 / 51.5 KB | A（已完成） |
| `v-if` / `v-else-if` / `v-else` | 142 / 14 / 38 | B |
| `v-for` | 44 | B |
| `v-model` | 58 | B |
| `v-html` | 8（需 DOM 语义，最麻烦） | B |
| `:class` / `:style` / `:key` | 53 / 13 / 45 | B |
| `@click` / `@change` / `@keydown` | 167 / 13 / 9 | B |
| `<template>` 片段 | 48 | B |
| `v-show` | 4（依赖 `display:none`，当前引擎不支持） | B + 引擎 |
| 最大 `script setup` | `FindPanel.vue` **889 行**、`EditorHost.vue` **847 行**、`SettingsDialog.vue` **543 行**、`App.vue` **548 行** | C |
| 最大 store | `documents.ts` **1,003 行** | C |

**结论：乙路不是「补齐基础盘」，而是「重写一套框架」。** 阶段 B 是 26 个组件 × 模板语义 + 表达式求值器 + 极薄响应式；阶段 C 是 1.6 万行逻辑的编译或受限解释。

---

## 3. 「丢弃 Monaco」的真实缺口（无论甲路乙路都要处理）

`monaco-shim.js`（32,956 B）把 Monaco API 面整个垫掉了，所以**看起来**没有 Monaco。但：

| 层 | 事实 |
|---|---|
| 资源 | `ui/public/vendor/monaco/` **118 文件 / 7.5 MB，git tracked**（`.gitignore` 未忽略）。打包脚本 `tools/package-app.ps1` **不拷贝** vendor（4 处 monaco 命中全是注释），故产物里没有——但仓库里还背着 7.5 MB |
| 源码耦合 | `ui/src` 内 monaco 引用 **333 处**：类型声明 82 处（`monaco-env.d.ts` 77）、其余 255 处；**排除类型别名后真实调用 211 处** |
| 集中度 | 5 个文件占约 130 处：`EditorHost.vue` 36、`documents.ts` 31、`monaco.ts` 29、`App.vue` 25、`MergePane.vue` 25；次之 `NotesPane.vue` 12、`MenuBar.vue` 11、`FindPanel.vue` 9 |
| 垫片实质 | `monaco-shim.js` 不是「删除 Monaco」，是「**用 33 KB 手写垫片冒充 Monaco**」。它提供 `editor`/`Uri`/`KeyMod`/`KeyCode`/`languages`/`Range`/`createDiffEditor`，并把 model 文本转发到 Rust rope（`__kb` 内核桥：`kernelCreate`/`kernelCreateAt`/`kernelGetValue`/`kernelSetValue`/`kernelReplaceRange`…） |
| 关键判断 | **Monaco 的「编辑能力」已经被 Rust 自研内核取代**（`src/surface.rs` rope+txn+window，`src/edit/monarch/*` 高亮）；**留下的只是 API 形状**——因为 `ui/src` 组件是按 Monaco API 写的 |

**所以「丢弃 Monaco」有三种含义，是 D2：**
- (a) **只清资源**：删 `ui/public/vendor/monaco/`（7.5 MB），垫片保留。1 小时，零风险，但 API 面还在。
- (b) **连垫片一起清**：把 `monaco-shim.js` 换成一个**自研的、名字不叫 Monaco 的编辑器 API 层**（`editor-kernel.js`），语义等价但命名正名。中等工作量，`ui/src` 若仍按 Monaco 名调用则需同步改名。
- (c) **彻底挖掉**：`ui/src` 里 5 个重度耦合组件（`EditorHost.vue` / `MergePane.vue` / `NotesPane.vue` / `documents.ts` / `App.vue`）改写成面向**原生编辑内核 API**（`DocSurface` 的公开面：`replace_selection` / `move_caret_nav` / `undo` / `redo` / `set_find` / `selection`…）。**这会破「ui/src 零改动」红线**，但这是「丢弃 Monaco」唯一彻底的做法。

---

## 4. 基础盘（弹窗/布局/字体/字号/颜色）在新目标下的位置

**这些不是独立议题，是路线的必经步骤，但顺序取决于 D1：**

| 若选甲路（Vue 运行时保留） | 若选乙路（编译到 IR） |
|---|---|
| 基础盘 = **直接做**，因为运行期架构不变。按 v1 的 A1–A5 排（主题接线 → 字体字号 → 布局引擎 → 控件交互 → 收口） | 基础盘 = **阶段 B 的前置**，因为模板编译出来的节点必须能被布局引擎正确摆放。布局引擎的 `display`/`position`/`overflow` 必须**先补**，否则编译产物一样塌陷 |

两条路**都必须先补**的三项（已取证，v1 §1 有完整数据）：

1. **布局引擎缺 `display`/`position`/`overflow`** —— `layout.rs:237` 恒 `Display::Flex` + 缺省 `Row`，而老 CSS 387 块里 **306 块无 display 声明**（CSS 默认 block）⇒ 弹窗/面板塌陷的机制性根因。tbl 672 条规则里 **416 条（61.9%）** 含被丢弃属性，**72 条整体失效**；补齐 43 组属性后可达 **641/672 = 95.4%**。taffy 0.14 本身支持 `Display::Block`/`Position`/`inset`（默认特征含 `block_layout`/`grid`/`float_layout`），是上层没送值。
2. **CSS 层曾是「加法层」** —— `cssrules.rs` 原 `apply_path_filtered` **只填 `sheet.rs` 未设的属性**（`style_field_set` 跳过已设项），手写注册表 `sheet.rs` 是主、CSS 规则表是从。**已于 2026-10-21 切主从（A.4，§6.3）**：`apply_path` 成为权威层，`sheet.rs` 退化为 CSS 未声明属性的兜底层；两道逃生门 `CRABPAD_CSS_LAYER=0` / `CRABPAD_CSS_AUTHORITY=0` 保留。
3. ~~**主题/字号/字体零接线**~~ —— **M2 已收口（2026-10-21，见 §6.1）**：`ThemeKind`/`Theme`
   由 `settings.editor.theme` 同源驱动（chrome + 编辑器行号栏 + token），`Scale` 由
   `fontSize`/`lineHeight`/`uiFontSize` 派生，`Style.font_family` + 测量/绘制双端接线。
   仍存残余：传统 `--vline` 演示的离屏路径（`main.rs::frame_vline` / `rebuild_scene`）
   硬编码 `ThemeKind::Dark`，它不承载 AppFull 验收，留待演示路径并入设置后清理。

---

## 5. 重新拆分后的拍板项（6 项）

### D1 【决定路线，最重要】「基于 Vue 原生」的准确含义

- **(甲)** Vue 运行时长期保留（QuickJS + Vue 3 runtime），只保证渲染是自研 GPU ⇒ **撤销规格决策②「去 JS 引擎」**，`ui/src` 零改动红线可守，工期最短
- **(乙)** 编译 Vue SFC → 原生 IR，运行期无 Vue runtime、无 QuickJS ⇒ 规格原定路线，需阶段 B（26 组件）+ 阶段 C（1.6 万行逻辑），**工期最长**
- **(丙)** 折中：先走甲路把基础盘与 Monaco 做完（可交付、可验收），**同时**在阶段 A 已完成的 CSS 编译器基础上推进阶段 B，B 达标后再切运行期
- **我的建议：(丙)**。理由：甲路今天就能出可验收产物；乙路的阶段 C 是最大不确定项（插件 `main.js` 至今无解，台账 §3 记为唯一阻塞项），不该挡住基础盘交付。

### D2 【决定 Monaco 挖到多深】三种「丢弃」

- **(a)** 只删 `ui/public/vendor/monaco/`（7.5 MB / 118 文件），垫片保留 —— 1 小时，零风险，**但 Monaco API 面还在**
- **(b)** 垫片改名正名为自研编辑器 API 层（`editor-kernel.js`），语义等价、名字不再叫 Monaco
- **(c)** 彻底挖：5 个重度耦合组件改写成原生内核 API，**破 `ui/src` 零改动红线**
- **我的建议：(a) 立刻做**（纯收益、零风险）+ **在 D1 选定后决定 (b) 或 (c)**。若您要的是「产物里没有 Monaco」，那么**今天就已经满足**（打包不带 vendor）；若您要的是「仓库里、源码里也没有 Monaco」，必须 (c)。

### D3 【决定基础盘与编译器的先后】

- **(甲)** 先做完基础盘（主题/字体字号/布局/控件），再开阶段 B
- **(乙)** 先补布局引擎三项能力（display/position/overflow）+ CSS 切主从，再回头做基础盘
- **我的建议：(乙)**。因为布局引擎是**两条路的共同前置**，且塌陷是用户当下最直接的观感问题；主题/字号接线在布局正确之后做才不会返工。

### D4 【决定 `ui/src` 红线】

- **(甲)** 严格零改动（前端是权威 UI 定义，改前端会让同一组件在 WebView 与原生下行为分叉）
- **(乙)** 允许改，但只允许「为原生内核而改」（如把 `EditorHost.vue` 从 Monaco API 改到 `DocSurface` API），不允许为迁就渲染缺陷而改
- **我的建议：(乙)**。因为 D2(c) 与 D1(乙) 都无法在零改动下完成；但必须限定改动理由，否则渲染缺陷会被「改前端绕过去」，掩盖真问题。

### D5 【决定验收方式】

- **(甲)** 截图帧断言 + 单测（现有 `--shot-app-full` 十五帧机制）
- **(乙)** 加真机交互冒烟（点击/输入/滚动/切主题真实驱动，CDP 或 Win32 注入）
- **(丙)** 甲 + 乙 + **新老路径对拍**（同一 store 状态 → 甲路产物 vs 乙路 IR 树一致，规格 §4-B 原定验收口径）
- **我的建议：(丙)**。基础盘可用甲；控件交互必须乙；若走 D1(乙) 则必须丙（否则编译产物「看起来对」无法证明等价）。

### D6 【决定第一个里程碑的边界】

- **(甲)** 「基础盘可验收」：三主题可切 + 字号/行距/字体可调 + 设置弹窗与查找面板布局正确 + 按钮/下拉/输入可用。**不碰编译器、不碰 Monaco 源码耦合**
- **(乙)** 「Monaco 归零」：删 vendor + 垫片正名 + 5 组件改写。**不碰基础盘**
- **(丙)** 「布局引擎达标」：display/position/overflow + CSS 切主从 + 95% 规则生效。**不碰主题/字体**
- **我的建议：(甲)**，因为它直接回应您「最新 exe 并未实现这些功能」的原始不满，且是唯一能立刻看见效果的里程碑。D2(a) 顺手一起做（1 小时）。

---

## 6. 若采纳建议（D1=丙 / D2=a→c / D3=乙 / D4=乙 / D5=丙 / D6=甲）的排期

| 里程碑 | 内容 | 验收 |
|---|---|---|
| **M1** 布局引擎达标（**✅ 已完成 2026-10-21**，见 §6.2/§6.3） | ① `Style` 扩 `display`/`position`/`inset`/`z-index`/`overflow`/`flex-wrap`/`border` 简写/`box-shadow`/`font-family`/`white-space`/`text-overflow` 等 43 组；② `layout.rs` 映射 taffy `Display::Block`/`Position`/`inset`；③ 缺省 display 从 `Flex` 改 `Block`（CSS 语义）；④ `display:none` 过滤；⑤ 渲染层 scissor 裁剪 + CSS box-shadow 绘制；⑥ CSS 层切主从（A.4） | 规则生效率 655/656 = **99.8%**（目标 ≥95%）；设置弹窗与查找面板几何断言已落地（`field-row` label 宽 64 逻辑 px、pill 与同排 label 中心 y 差 ≤2 逻辑 px、查找面板 rect 内 14 条文本落点且首行 y=134）；十五帧 `fails=0` 不退化（`target/shots-a4v4`）；**385** 测试全绿 |
| **M2** 主题/字体/字号接线（**✅ 已完成 2026-10-21**） | ① `theme_kind()` + `editor_theme()`（同源）+ `Theme::light()/green()/from_setting()` + AppShell 全部 chrome/命中/合成路径替换 + 已开标签即时换肤；② `Scale` 由设置派生（`dpi/fs/lh/pad_px/ui_fs`）；③ `Style.font_family: Option<Vec<String>>` + 继承 + `LineSpec.family` + 绘制/测量双端 `Attrs::family()`；④ `settings_put` → `apply_render_settings` 单点应用 | 三主题帧同时断言 titlebar/statusbar/行号栏（实际值见 §6.1）；字号 20 帧 `fs=40 lh=60 dpi=2` + 行号顶距 60；**369** 测试全绿、十五帧 `fails=0` |
| **M3** 控件交互 | select 展开、input 复用 IME、容器滚动、`:hover`/`:focus` 注入（✅ **M3.1 已完成**，§6.4；✅ **M3.2 select 已完成**，§6.5；M3.3 input/textarea 键盘与 IME / M3.4 容器滚动待做） | 真机冒烟（点击下拉→选中→落盘→渲染变化）✅ **M3.2 已达成**：`--shot-app-full` 十八帧含 `pick`/`pick-applied` 两帧，结构断言（接层 `.picker-popup` + ≥2 行 `.menu-item`）+ 真实点击链路（`act('picker.pick')` → `selectPick` → `change` → v-model）+ 回写后 `__selectedLabel` 与收层断言，`fails=0` |
| **M4** Monaco 归零 | 删 vendor 7.5 MB；垫片正名；5 组件改写（需 D4=乙） | `ui/src` monaco 引用 333 → 0（类型声明另计）；`grep -r monaco ui/src` 只剩注释 |
| **M5** 编译器阶段 B（若 D1 含乙） | SFC → IR：静态树 + `v-if/v-for/v-model/:class/@click` + 表达式求值器 + 极薄 signal/effect | 新老路径对拍：同状态 → 树/样式一致 |

**M1–M3 完成即「基础盘可验收」，M4 完成即「Monaco 真正丢弃」。M5 才是框架级重写。**

### 6.1 执行记录：M2 已完成（A.29–A.31，2026-10-21）

> **顺序说明（偏离已如实记录）**：D3 的建议是「布局先行（乙）」，本轮先落的是 v1 §3 的
> A1+A2（= 本文 M2），理由是它风险最低、且直接回应用户「设置面板改了但画面一个像素不变」
> 的原始不满。M1（布局）仍是两条路线的共同前置，紧接着进行；M2 的主题值把「CSS 层加法语义」
> 的裂缝暴露得更清楚（见下方验收值修正），反而为 M1 的 CSS 切主从提供了现成回归点。

#### A.29 主题接线（`src/appshell.rs` + `src/render/theme.rs`）

- `theme_kind()`（`appshell.rs:1248`）与 `editor_theme()`（`:1267`）都从
  `effective_settings().theme` 读，**同源同判据**：`light`/`green`/其他→`Dark`（缺键/旧插件主题名
  回退 Dark，与缺省 `"theme":"dark"` 同口径）。
- `render/theme.rs` 增 `Theme::light()`（Monaco Light+ 配色，gutter_bg `#FFFFFF`）、
  `Theme::green()`（底色 `#C7EDCC`，gutter/选区按绿底调）、`Theme::from_setting(name)`。
- AppShell 的合成、命中测试、菜单浮层、新建标签、大文件窗口全部改走上述两个方法；
  `--vline` 传统演示离屏路径仍 `ThemeKind::Dark`（不在 AppFull 验收面，已在 §4 注明）。
- `settings_put` 落盘后调用 `apply_render_settings()`：对**全部已开标签** `surface.set_theme()`
  （无损，不动文本/光标/undo 栈）+ `push_state()` + `request_redraw()`。
- 验收：`theme-light` / `theme-green` / `theme-dark` 三帧，每帧同时断言
  **titlebar 带 / statusbar 带 / 编辑器行号栏底色**（防止「chrome 换了、编辑区还是暗色」）：

  | 帧 | titlebar（`--surface`） | statusbar（`--chrome`） | 行号栏（editor bg） |
  |---|---|---|---|
  | theme-light | (255,255,255) | (245,245,247) | (255,255,255) |
  | theme-green | (199,237,204) | (207,237,212) | (199,237,204) |
  | theme-dark | (37,37,40) | (30,30,32) | (30,30,30) |

  **验收口径修正**：原计划写「menubar 底色 `#f5f5f7`/`#cfedd4`/`#1e1e20`」，实测 titlebar 规则
  是 `background: var(--surface)`（`native-styles.tbl:13` 的 `titlebar`），所以取到的是 surface
  而不是 chrome；statusbar 在 A.4 之前因 `sheet.rs` 手写注册表优先（CSS 仍是加法层）取到 chrome。
  **这组「同一声明、两个来源」的色差已由 M1 §⑥ 切主从收口**（§6.3）：A.4 后 statusbar 同样
  取到 `var(--surface)`，本表 chrome 列作废，现行帧断言为双带 surface。
- 回归锁：`a29_settings_put_rethemes_open_tabs` / `a29_retheme_covers_all_open_tabs` /
  `a29_theme_kind_and_editor_theme_agree` / `a29_new_tab_inherits_current_theme`。

#### A.30 字号/行距/界面字号（`src/appshell.rs`）

- `Scale(f32)` → `Scale { dpi, fs, lh, pad_px, ui_fs }`（保留类型名以缩小调用点改动面），
  `Scale::from_settings(dpi, editor)`：`fs=clamp(fontSize,8..40)*dpi`、
  `lh=fs*clamp(lineHeight,1.0..3.0)`、`pad_px=8*dpi`、`ui_fs=clamp(uiFontSize,9..24)`（逻辑 px）；
  非法/缺键回退 `14 / 1.5 / 13`，`dpi` 非法回退 1。
- `settings_put` → `apply_render_settings()` **重建 Scale**（它是 Copy 快照，构造于窗口创建与
  DPI 变化——不重建则改字号永远不生效）。
- chrome 侧：`chrome_vars()` 覆盖 `--ui-font-size`/`--ui-font`，compose/命中/菜单浮层三处
  resolve 共用；`Style::scale_all(dpi)` 把逻辑 px 放大到物理像素。
- 验收：`fontsize-20` 帧先把活动标签插入 `"L1\nL2"`（空白标签只有一行，量不出行距），
  再 `settings_put({"fontSize":20})`，**下一拍**出图（compose 先于 shot_step）。断言：
  结构 `fs=40 / lh=60 / dpi=2`，像素侧行号「2」与「1」字形顶端间距 60（容差 2*dpi）。
  实测 `gutter_dy=60 rows=Some(182)/Some(122)`（行 2 为高亮色，相减取绝对值）。
- 回归锁：`a30_settings_put_updates_editor_metrics` / `a30_ui_font_size_reaches_chrome_css_var` /
  `a30_ui_font_family_override` / `a30_metric_clamps_dirty_settings` /
  `a30_css_var_override_changes_resolved_font_size`。

#### A.31 字体族接线（含一个 P0 根因修复）

- 设置 → 渲染：`editor_font_family()` 合成回退列表 `fontFamily → cjkFontFamily → monospace`
  （大小写不敏感去重；两者皆空返回空列表 = 保持改前画面）。`make_surface` 建新标签、
  `apply_render_settings` 给已开标签全部 `surface.set_font_family()`。
- 样式层：`Style.font_family: Option<Vec<String>>`（不是单 String——`Attrs` 只能表达一个族，
  但 CSS 回退链要保留）、`style.rs` 解析 `font-family`/`font` 简写、树解析时**继承**。
- **根因修复（P0）**：原生根节点的 CSS key 此前 tag 写 `"ROOT"`，`body { background/color/
  font-family/font-size }` 规则永不命中，字体族/正文字号继承整条断链。`tree.rs::css_key`
  把根节点 tag 映射为 `"body"`（同时保留 `:root` 与 `data-theme` 属性），单测
  `a31_css_font_family_reaches_style` 锁「子节点必须继承 body 的族」。
- 绘制：`vline/paint.rs` 与 `render/scene.rs` 的 `Attrs` 按族列表首项 `.family()`；
  **测量**（A.31 补收口）：`view::caret_x_family` / `byte_at_x_family` /
  `gutter_width_family` / `selection_rects_family` 新增族参数，编辑视口（选区、查找命中、
  光标、行号栏）与 IME 锚点/命中测试全部传当前标签的族；旧无族入口保留为 `&[]` 包装，
  老路径与既有测试逐位等价（`family_measurement_wrapper_keeps_legacy_semantics`）。
  若不补这一步，换字体后文字按新族画、光标/命中按旧族算，长行越往后偏移越大。
- 回归锁：`a31_settings_put_updates_editor_font_family` / `a31_cjk_family_joins_fallback_list` /
  `a31_new_tab_inherits_font_family` / `a31_duplicate_family_deduped` /
  `a31_css_font_family_reaches_style` / `a31_ui_font_family_reaches_resolved_chrome_style` /
  `family_aware_measurement_changes_advance` / `family_measurement_wrapper_keeps_legacy_semantics`。

#### 收口验证（实测输出）

```
cargo test --offline --release --lib
  → test result: ok. 369 passed; 0 failed; 1 ignored

gui-poc --shot-app-full <dir>
  → theme_frame theme-light  menubar=[255,255,255] status=[245,245,247] gutter=[255,255,255]
  → theme_frame theme-green  menubar=[199,237,204] status=[207,237,212] gutter=[199,237,204]
  → theme_frame theme-dark   menubar=[37,37,40]    status=[30,30,32]   gutter=[30,30,30]
  → fontsize_frame fs=40 lh=60 dpi=2 gutter_dy=60 rows=Some(182)/Some(122)
  → done fails=0 ... PASS(App 骨架十五帧含主题/字号)
```

**未在 M2 验收内**：`fontFamily` 尚无截图帧——族切换的像素差异依赖系统字体存在与否，
帧断言的确定性不足；已由单测锁住「设置→Style→测量→绘制」四段接线，真机观感留 M3 交互冒烟。

### 6.2 执行记录：M1 布局引擎（A3.1–A3.3 已完成，2026-10-21）

#### A3.1 `Style` 属性扩展 + taffy 映射（不改缺省语义）

- `crates/crabpad-runtime/src/vline/style.rs` 新增枚举/结构：`DisplayKind`（Block/Flex/Grid/None）、
  `PositionKind`（Relative/Absolute）、`OverflowKind`（Visible/Hidden/Clip/Scroll/Auto）、
  `FlexWrapKind`、`WhiteSpaceKind`、`TextOverflowKind`、`BoxShadow`；`Style` 增
  `display/position/inset[4]/z_index/overflow_x/overflow_y/flex_wrap/box_shadow/
  white_space/text_overflow` 字段，`scale_all` 同步缩放 inset 与阴影长度。
- `apply()` 新识别：`display`（none/block/flow-root/flex/inline-flex/inline/inline-block/grid）、
  `position`（relative/sticky→Relative，absolute/fixed→Absolute）、`top/right/bottom/left/inset`
  1–4 值、`z-index`、`overflow`/`overflow-x`/`overflow-y`、`white-space`、`text-overflow`、
  `box-shadow`（多层 + inset）、`flex` 完整简写（`1`/`0 0 6px`/`none`/`auto`/三值）、
  `border` 与 `border-*` 简写（拆 width/color，style 忽略）、`border-color` 四边变体、
  rgba/rgb/% alpha 色值。**未知属性仍静默忽略**（CSS 超集容忍）。
- `crates/crabpad-runtime/src/vline/layout.rs`：`to_taffy_style` 映射 display/position/inset/overflow/flex_wrap；
  `display:none` 在**建节点阶段**整棵子树过滤（`shown()`），不占位、不绘制、不可命中。
- 单测 +5：display/position/inset/overflow 解析、flex 简写语义、border 简写与 rgba、
  多层 box-shadow、scale_all 覆盖 inset/阴影；布局侧 +3：`display:none` 子树不占位不可点、
  `inset:0` 铺满包含块 + right/top 锚定、flex-wrap 换行。

#### A3.2 缺省 display 切 CSS 语义（Block）

- `layout.rs::default_display(tag)`：**块级标签 → Block，其余 → Flex**。块级集合按浏览器
  UA 样式表分界（html/body/div/p/h1–h6/ul/ol/li/dl/dt/dd/blockquote/pre/hr/form/fieldset/
  legend/table/thead/tbody/tfoot/caption/section/article/header/footer/nav/main/aside/
  figure/figcaption/address/details/summary/dialog）；`span`/`button`/`label`/`tr`/`td`/`th`/
  自定义控件（ROOT/OVL/panel…）保持 Flex——taffy 无 inline/table 布局，Flex 是横排内容的
  近似（与旧行为逐位一致）。
- 逃生门：`CRABPAD_CSS_DISPLAY_DEFAULT=flex` 回退全树 Flex（供 A.4 切主从时逐帧二分）。
- **帧修复结果：零位移**。十五帧 `fails=0`；与 legacy-flex 基线逐像素对比，唯一差异是
  编辑器光标竖条（3×42px）的闪烁相位（`blink_on` 时间相关），布局/颜色零差异。
  原因：可见容器的 `display` 均已由 CSS 规则表显式给出，缺省值只影响规则未覆盖的标签。

#### A3.3 渲染层 scissor 裁剪 + CSS box-shadow 绘制

- **裁剪链**：`paint.rs::PaintOp` 增 `Clip(Option<[f32; 4]>)`（None = 撤销到外层），
  `walk` 在节点自身背景/文本画完后按 `overflow-x/y` 计算**子内容**裁剪盒（CSS 语义 =
  padding box），与继承裁剪求交；空交集整棵子树跳过；画完子节点后回填外层裁剪。
  `overflow: hidden/clip/scroll/auto` 四值统一按裁剪处理（滚动偏移与滚动条留 A4——
  当前输入链路尚未产生滚动量）。**自身背景/边框不受自身 overflow 裁剪**（与 CSS 一致）。
- **GPU scissor**：`render::SceneDraw` 增 `Clip(Option<[f32; 4]>)`；`draw()` 内维护
  scissor 状态（帧坐标 → 像素整数，左/上 `floor`、右/下 `ceil`，钳到目标尺寸），
  空矩形时跳过后续绘制直到撤销。单 render pass 内用 `set_scissor_rect` 动态切换，
  与既有「背景层/文本层交错绘制」的 `draw_order` 完全兼容。
- **box-shadow**：`paint.rs::push_shadow` 把每个非 inset 阴影层画成同心圆角矩形
  （blur>0.5 时 4 层，alpha = 声明 alpha × 0.16，外扩 = spread + blur×t）——无模糊
  着色器的 CPU 近似；**有 CSS 声明时取代** 原 `modal`/`msgbox`/`menu-popup` 手写光晕，
  无声明时保留旧光晕（菜单浮层由宿主合成、tbl 无 `.menu-popup` 规则）。
- 单测 +6：`scissor_rect` 钳位/取整/空矩形；GPU 离屏实画（左上裁剪绿、区外底色、
  撤销后第二段裁剪独立生效）；padding-box 裁剪与子树后恢复；嵌套裁剪交集与逐层回卷；
  空 padding box 跳过子树；box-shadow 层数/alpha/几何/绘制次序。
- **十五帧回归**：`fails=0`；与 A3.2 基线逐像素对比——无弹窗帧仅光标闪烁差异，
  弹窗/查找帧的差异全部落在 CSS 阴影覆盖区（modal/msgbox 由手写光晕换成真实
  `--shadow-modal`，find-panel 首次有 `--shadow-menu` 阴影），布局 rect 零位移。
  同一输入两次截图逐像素完全一致（阴影渲染确定性）。

#### 收口验证（A3.1–A3.3 实测）

```
cargo test --offline --release --lib
  → test result: ok. 384 passed; 0 failed; 1 ignored

gui-poc --shot-app-full target/shots-a33
  → 十五帧 assert=PASS / done fails=0
  → layout_dump titlebar=0,0 2160x88 | app-body=0,88 2160x1300 | statusbar=0,1388 2160x52
  → 主题/字号验收值与 M2 完全一致（未受 Block 缺省/裁剪/阴影影响）
```

**尚未完成（M1 之外）**：M3 控件交互剩余三项（select 展开 / input IME / 容器滚动；`:hover`/`:focus`
已由 M3.1 收口，见 §6.4）、M4 Monaco 归零、M5 编译器阶段 B；D1–D6 仍待用户拍板。A.4 遗留：`border-style: dashed`
（`.keycap.none` 装饰）未消费，原生只画实线边框——这是规则生效率 655/656 的唯一缺口。

### 6.3 执行记录：A.4 CSS 层切主从（M1 ⑥，2026-10-21）

#### 主从切换与可回退通道

- `StyleSheet::apply_path` 成为**权威层**：同名属性 CSS 规则覆盖 `sheet.rs` 手写值；`sheet.rs`
  退化为「CSS 未声明属性」及「CSS 层关闭」时的兜底层。`tree.rs::resolve_node_family` 默认走
  `apply_path_vp`，`CRABPAD_CSS_AUTHORITY=0` 回退旧加法语义 `apply_path_filtered`；
  `CRABPAD_CSS_LAYER=0` 整层关闭（两道门均保留，供逐帧二分）。
- **属性识别度量**：`Style::apply` 返回 `bool`（认识/不认识）；`StyleSheet::rule_effectiveness()`
  以「非 `--` 声明的属性名全部被认识」为规则全生效。新单测
  `real_sheet_rule_effectiveness_meets_target` 断言 ≥95%，实测
  **655/656 = 99.8%**（`border-style:dashed` 是唯一未认识属性，见上）。
  新增识别包含 `align-self`/`place-items`/`font` 简写（字重/字号/族）及一批**显式登记为
  原生不消费**的装饰属性（cursor/transition/transform/outline/…），语义是「已知但不影响原生几何」。

#### 视口定值解析（min/max/calc/clamp/vw/vh/%）

- `cssrules.rs` 增 `Viewport { w, h }` 与 `Axis { W, H }`：`resolve_value_vp` 递归求值
  `calc()`/`clamp()`/`min()`/`max()`，支持裸 `vw`/`vh`/`%`；`strip_fn` 要求函数名后紧跟 `(`
  （防 `minmax(` 被误认成 `min(`）。
- **视口单位 = 逻辑 px**：调用方（`resolve_native_styles_scaled_vars` / `resolve_node_family`）
  已把物理尺寸除以 DPI，`Style::scale_all(scale)` 在求值**之后**放大到物理像素。
- **`%` 近似策略**：仅在尺寸类属性按轴取视口上界（`width/min-width/max-width/flex-basis` → W，
  `height/min-height/max-height` → H）；`inset/offset` 不做 `%` 近似（会算出屏幕外），保持
  「不可解则不应用」的旧行为。
- **P0 根因（视口被二次除 DPI）**：首版在 `tree.rs` 又除了一次 scale，导致 modal
  max-width 492（应 680）、max-height 289（应 599）、overlay padding-top 50.4（应 100.8），
  设置弹窗只剩 4 行。修为直接使用传入的逻辑视口，并改掉过期的「物理尺寸」注释。

#### 层叠顺序（CSS 权威后暴露的绘制问题）

- CSS 权威让 `.main-area`/`.editor-split` 拿到不透明背景；原始 DFS 绘制顺序把**绝对定位的
  查找面板**（DOM 中先声明）画在后面兄弟之下，面板整体被盖住（像素断言只看底色时不暴露）。
- `paint.rs::walk` 增 CSS 层叠近似：负 `z-index` < 普通流 < 绝对定位或正 `z-index`，
  同层稳定树序。查找面板/菜单/弹窗恢复可见。

#### 几何真值（2160×1440 @2x）

```
modal-overlay=0,0 2160x1440 | modal=400,202 1360x1198 | modal-body=402,290 1356x1002
modal-footer=402,1292 1356x106 | field-row=442,348 1276x80
find-panel=896,104 1240x243          # 620 逻辑宽，右上锚定
```

- 设置弹窗：`clamp(40px,14vh,200px)` 顶部偏移 = 201.6 物理（100.8 逻辑）；卡片
  680×599 逻辑、body 17 行可滚动前完整容纳，底栏按钮可见。
- 查找面板：`width: min(620px, calc(100% - 24px))` 取 620 逻辑；条件行/“+ 添加条件”/提示文本
  全部在面板 rect 内。

#### 几何断言（新，接入十五帧回归）

- `appshell.rs::shot_settings_geometry_defect`：每个 `.field-row > label` 宽度 = 64 逻辑 px
  （±1 物理 px），每个 `.pill` 与同排 label 的**中心 y 差 ≤ 2 逻辑 px**；
- `shot_find_geometry_defect`：`.find-panel` 必须有布局 rect，且 rect 内文本落点 ≥1
  （实测 14 条，首行 y=134，不贴边）；
- 两者分别挂在 `--shot-app-full` 的 step4/step7，失败写入 `failures` 并把该帧判 FAIL。

#### 验收口径修正

- `.titlebar` 与 `.statusbar` 规则都声明 `background: var(--surface)`——切主从后两带同色，
  旧 statusbar=`--chrome` 期望失效；帧断言改为按主题双带 surface（M2 §6.1 表格 chrome 列作废）。
- settings 帧：弹窗 scrim 压暗**整窗**（含两条带）且卡片阴影压到状态栏，故该帧只断言
  卡片本体 + 亮文本 + 几何，不断言分带底色（与 dialog 帧既有口径一致）。

#### 收口验证

```
cargo test --offline --release --lib
  → test result: ok. 385 passed; 0 failed; 1 ignored

gui-poc --shot-app-full target/shots-a4v4
  → 十五帧 assert=PASS
  → settings_geometry PASS
  → find_geometry panel=896,104 1240x243 texts_inside=14 first_y=134
  → done fails=0
```

**已知边界**：容器滚动仍属 M3——`max-height` 溢出内容按 CSS 语义被裁剪，但暂不能滚动；
`border-style:dashed` 按实线绘制（`.keycap.none` 装饰）。

### 6.4 执行记录：M3.1 hover/focus CSS 状态注入（2026-10-21）

> M3 拆四段推进：**M3.1 状态伪类注入（本节，已完成）**、M3.2 select 展开与选中、
> M3.3 input/textarea 键盘与 IME、M3.4 容器滚动。M3.1 是后三段的共同前置：
> select/input 的可点击性、悬停反馈都依赖「运行时状态能改变 CSS 匹配结果」。

#### 伪类解析修复（编译器侧）

- `tools/vue-nativec/css.mjs::parseCompound` 原先把 `:not(...)` 的函数参数整段丢弃，
  规则表只剩 `:not` 空壳——「排除禁用项」这条最常见的交互规则因此不可判定。
  修复为**保留参数并压缩空白**（如 `:not(.disabled)`、`:not(:disabled)`），
  `native-styles.tbl` 重新生成：673 条规则（695 减去 22 条 media），
  其中 13 处 `:not(` 令牌，典型形态 `.menu-item:hover:not(.disabled):not(:disabled)`。

#### 状态标记与匹配（`crates/crabpad-runtime/src/vline/tree.rs` + `crates/crabpad-runtime/src/vline/cssrules.rs`）

- 公开结构 `PointerState { hover: Option<u32>, focus: Option<u32> }`；
  内部 `StyleState` 由它派生三组标记：**hover 链**（悬停节点 + 全部祖先，含自身）、
  **focus 链**（焦点节点 + 祖先，供 `:focus-within`）、**focus 自身**（供 `:focus`）。
- `resolve_node_family` 在构建完 `cur_path` 后把标记追加进当前 `Key.attrs`：
  `:hover` / `:focus` / `:focus-within`，另按 `prop("disabled")=="true"` 注入 `:disabled`。
  旧入口 `resolve_native_styles_scaled_vars` 委托新入口并传 `PointerState::default()`，
  既有调用方零改动。
- `cssrules.rs::compound_matches` 对每个伪类调 `pseudo_matches`：` :root` 认注入标记，
  四个状态伪类认同名标记，`:not(arg)` 走 `negation_target_matches`（`.class`/`#id`/
  `:state`/`[attr]`/tag 五类目标），其余未知伪类仍旧不匹配（保持 A.4 的保守语义）。

#### 命中与事件（`crates/crabpad-runtime/src/vline/layout.rs` + `src/appshell.rs`）

- `VLayout::hit_test_deep` 新增：返回**最深的矩形命中节点而不要求 clickable**，
  但尊重 `display:none`（`shown()`）；用于表单控件命中与 hover 判定。
  既有的 `hit_test` 语义不动（仍只认 clickable，点击派发继续走它）。
- `AppShell` 新状态：`mouse_inside`、`hover`、`hover_overlay`、`focus`、`overlay_layout`。
  `refresh_hover()` 按鼠标当前所在层（overlay 优先）做深命中并回报是否变化；
  `pointer_state(overlay)` 给出该层的 `PointerState`（overlay 不参与 chrome 焦点）。
- 事件接线：`CursorEntered`/`CursorLeft` 维护 `mouse_inside` 并刷新；`CursorMoved`
  先刷新 hover 再走原路由；`Pressed` 先清空 `focus`（点击空白即失焦），若深命中
  `input`/`select`/`textarea` 且未禁用则置 `focus` + `hover`（本段只建立状态，
  键盘输入与原生控件展开分别留 M3.3/M3.2）。
- `compose` 在解构前分别算出 chrome/overlay 的 `PointerState`，两棵树各自按状态解析；
  overlay 关闭/菜单打开/`Esc`/弹窗收发路径统一清 `hover_overlay` + `overlay_layout`，
  避免旧布局残留造成悬停误命中。

#### 验证

- 单测 +5（385 → **390**）：`cssrules` 两条（状态伪类只在注入标记时匹配；
  `:not` 排除 `.disabled`/`:disabled`）、`tree` 两条（悬停子文本使父按钮与链上节点
  同时命中 `:hover` 规则，实测底色 `#ffffff → #e8e8ed`；禁用节点注入 `:disabled`
  后悬停规则被 `:not(:disabled)` 抑制）、`layout` 一条（非 clickable 的 input 深命中，
  浅命中仍为 None）。
- `cargo build --offline --release` 通过；`gui-poc --shot-app-full target/shots-m31`
  十五帧全 PASS、`settings_geometry PASS`、`find_geometry panel=896,104 1240x243
  texts_inside=14 first_y=134`、`done fails=0`。

**已知边界**：`:active`/`:focus-visible` 未支持；`focus` 目前只由鼠标点在表单控件上
建立，键盘 Tab 序与焦点环留 M3.3；hover 状态不触发 `z-index` 重排（CSS 层叠近似只
在解析时生效，悬停不会改变层的绘制顺序）。

### 6.5 执行记录：M3.2 select 展开与选中（2026-10-21）

> M3.2 的验收口径来自 §6 里程碑表：「点击下拉 → 选中 → 落盘 → 渲染变化」这条链
> **必须用真实事件驱动**（不是手搭的假状态），否则等于没做。本轮把 `<select>` 从
> 「所有选项文字拼成一行」的可悲形态，改成真正的单行控件 + 原生下拉接层 + 回写。

#### 职责划分：选项真相在 JS，展开几何在宿主

`<select>` 的选项表与选中态由 Vue 维护在假 DOM 里（`el.options` / `selectedIndex` /
`v-model`），宿主看不见这些——所以**分工是**：JS 侧负责状态同步与 `change` 合成，
宿主侧负责渲染、锚点几何与命中。

- **JS 侧**（`app-full-entry.js`，M3.2 段）
  - `syncSelects()` 每次 `take` 前把三个私有 prop 推给宿主：`__selectedLabel`（绘制文本）、
    `__selectedIndex`、`__selectMaxLabel`（**仅用于量宽**，= 最宽选项标签）。文本经 `sanField`
    把 `\x1e\x1f` 换成空格——协议分隔符绝不能出现在载荷里。
  - `selectedIndexOf()` 三级兜底：`selectedIndex` → `option.selected` → 按 `value` 匹配。
    根因：Vue 单选的 `setSelected` **只改 `selectedIndex`，不回写 `option.selected`**
    （浏览器里由原生 DOM 联动，假 DOM 必须自己补），只读 `option.selected` 会永远选中第一项。
  - 两个宿主入口：`selectInfo{id}` 返回 `{id,selected,label,value,multiple,options[]}`
    全量选项表（宿主开层前取）；`selectPick{id,index}` 落位并 `dispatchEvent('input'/'change')`
    叫醒 `vModelSelect` 的监听器，下标越界与禁用项直接拒绝。
- **宿主控件层**
  - `tree.rs`：select 当**单行文本控件**画，option 子树不进布局/绘制（`crates/crabpad-runtime/src/vline/tree.rs:462`）。
  - `layout.rs`：测量取 `__selectMaxLabel` 而非当前标签——否则选中项一变，控件宽度就抖；
    ▾ 画在 padding 之内，故把 `font_size × 0.9` 预留进量宽，避免最长选项顶到箭头底下
    （`crates/crabpad-runtime/src/vline/layout.rs:93`/`:227`/`:570`）。
  - `paint.rs`：绘制 ▾ 字形（`crates/crabpad-runtime/src/vline/paint.rs:178`，与布局预留同源）。

#### 下拉接层（`Overlay::Picker`）

`open_picker()`（`src/appshell.rs:1800`）用 chrome runtime 回包的选项表建独立 QuickJS
覆盖层（`VlineApp::new_overlay(bundle, "picker", props)`）：行高 `26 × dpi`、面板高
`n × 行高 + 8 × dpi`、宽度 `max(rect.w, 160 × dpi)`、x 按视口右缘夹取；**优先向下展开，
底部空间不足时翻到上方**（同原生下拉）。选中经 act 通道
`menu-item.onClick → act('picker.pick') → drain_acts → apply_select_pick → selectPick`
回写 JS，回包后 `keep = None` 即收层，同时清 `hover_overlay`/`overlay_layout`（旧层 id
空间不可复用）。点击路由在 `src/appshell.rs:5435`：深命中 `input/select/textarea` →
置 `focus` + `hover`，其中 select **且有布局 rect** 才请求开层；input/textarea 本段只建立
焦点（键盘与 IME 留 M3.3）。

#### 收缴的两个「全覆盖层」级 bug（不只影响 picker）

1. **挂载根底色盖死整片 chrome**：overlay 根（tag `OVL`）为继承 CSS 被映射成 `body`，
   于是 `body{background:var(--chrome)}` 命中——下拉/对话框变成一块不透明全屏板。
   修复 = 仅对 `OVL` 摘掉 `background`，color/font 继承照旧（`tree.rs`）。
2. **`scale` 位置错**：`AppPicker`/`AppMenu` 的 `px()` 读 **顶层** `overlayProps.scale`，
   把它塞进 `picker` 子对象会静默退化成 1。症状极迷惑：行高与字号只有一半、长选项折行被裁。
   现在 props 形状固定为 `{scale, picker:{…}}`，注释钉住该契约（`src/appshell.rs:1840`）。

#### 根因修复：测量与绘制必须同一套 `Attrs`（M3.2 最大的一条）

`layout.rs` 的 measure 闭包原先只给 `weight`，**不带 `font-family`**，而 `paint.rs` 用族
列表。两者量出的宽度不同（实测 `'Cascadia Mono'` @25px：量宽 171 / 绘制 185）→ rect 按窄
的给，paint 按宽的**折行**，而单行高的容器把第二行裁掉 → 表现是「下拉/菜单选项标签尾部
消失」。修复 = `paint::attrs_of` 提为 `pub(crate)` 供测量同源调用（`crates/crabpad-runtime/src/vline/paint.rs:323`）。
这不是 select 专属问题：**设置面板的 hint 文案与标题栏此前已被注意到的截断同源**，一并修好。
（曾走过的弯路：先怀疑 paint 的换行容差太小并放宽到 `font_size/8`，实测无据，已回退为文档化
的 1px 容差 `content_w + 1.0`。）

回归锁：`layout_measure_and_paint_use_same_font_family`（`crates/crabpad-runtime/src/vline/paint.rs:584`）断言整段
一行画完、文本不被截尾、`rect.w ≥ 同族文本宽`；**RED 已验证**——把修复回退即得到
`left: "Cascadia"` / `right: "Cascadia Mono"` 的失败，证明该测试真能抓住这类 bug。
另一条新测 `select_renders_only_selected_label`（`crates/crabpad-runtime/src/vline/layout.rs:573`）锁 option 子树不进布局。

#### 截图取证的两条手法教训

- **`--shot-app-full` 的落盘格式历经两次收口**：起初写 BMP，PNG 靠另一步转换；本轮曾因对照
  12:xx 的**陈旧 PNG** 而误判「修复没生效」（新 BMP 其实已是 13:55）。当时补了转换脚本
  `bmp2png.ps1`（PowerShell `System.Drawing`——Git Bash 里的 `convert` 是 System32 的文件系统
  工具，不是 ImageMagick），判像素前必须先转**本轮**产物。
  **（2026-10-22 更正一：该脚本当时住在 `target/`，随 worktree 清理一起没了；已在
  `tools/bmp2png.ps1` 重建并实测 4×4 BMP→PNG 红像素保真——取证工具从此一律放 `tools/`，
  不放会被清空的构建目录。）**
  **（2026-10-22 更正二：这一环整条取消。** `--shot*` 现由 `src/shot.rs` 用已入库的 `png` crate
  直接写 PNG（RGB8，alpha 打平成不透明 = 旧 BMP 同口径），`tools/bmp2png.ps1` 随之删除。
  「BMP 免编码器」当初只省几十行代码，代价却是每条目检链路都要多跑一步、多出一个会陈旧
  会伪装的文件——正是上面那次误判的成因。）**
- **诊断必须在与 compose 相同的链路上取**：首版探针直接对**未 resolve** 的 overlay 树调
  `paint`，字号退回缺省 13px，得出「文本完整」的错误结论，与截图矛盾。改为在 shot 步内
  复刻 clone → `resolve_native_styles_scaled_vars_state` → `VLayout::build` → `vpaint` 后，
  证据才自洽。临时插桩按 AGENTS.md 收尾全部清除（保留的只有 PASS/FAIL 与少量真值行）。

#### 验证

- 单测 +2（390 → **392 passed / 0 failed / 1 ignored**）。
- `cargo build --offline --release --bin gui-poc` 通过；`gui-poc --shot-app-full target/shots-m32`
  **十八帧** `done fails=0` + `PASS(App 骨架十八帧含主题/字号/下拉)`，其中新增三帧：
  `pick-frame`（重开设置面板后的过渡帧）、`pick`（下拉展开）、`pick-applied`（选中回写后）。
  真值行：`picker_open select=543 cur=1 target=0 label='Cascadia Mono'`、`picker_open PASS rows=4`
  （结构断言：`Overlay::Picker` 上 `.picker-popup` 在场 + `.menu-item` ≥ 2）、`pick_applied
  now='Cascadia Mono' overlay_closed=true`。
- 截图目测：`app-pick.png` 四选项（Cascadia Mono / Consolas ✓ / Cascadia Code / Courier New）
  首尾完整、选中项带勾；`app-pick-applied.png` select 显示「Cascadia Mono ▾」且接层已关。

**已知边界**：多选/`<optgroup>` 未支持（`selectInfo` 已带 `multiple` 字段，宿主不消费）；
键盘（Enter/Space/方向键）展开与导航留 M3.3；select 无焦点环；长列表不分页也不滚动
（选项超出视口时只翻方向，容器滚动留 M3.4）。

---

## 7. 明确不做 / 待定

- **插件 `main.js` 执行**：台账 §3 唯一阻塞项。若 D1 选乙（去 JS 引擎），插件体系无运行处，必须三选一：(a) 插件一并编译 (b) 仅为插件保留受限 JS 引擎 (c) 插件改声明式清单 + 内建 Rust 实现。**本轮不定，但 D1 选乙时必须先定它。**
- **会议域剩余命令**：ASR/LLM 4 条 + 跨根迁移（A.24/A.25 已落地）。
- **系统字体枚举**（D3 若选固定候选则不做）。
- **Git 提交**：不做。
