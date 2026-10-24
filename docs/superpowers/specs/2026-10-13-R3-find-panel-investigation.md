# R3 查找面板：调查结论 → **已解决**（见文末 R3-B 章节）

> 状态更新：本文原记录「未落地」。R3-B 专项（RendererOptions 全量对齐 + 查找面板
> 样式）已完成，查找面板真机渲染通过。原始调查记录保留在下方作为过程证据。

## R3-B 最终结论（已解决）

两处根因，**都已修**：

### ① Vue RendererOptions 未全量对齐（系统性缺口）
自定义 renderer 只实现了 11 个必需 nodeOp 中的一部分，缺 3 个可选的：
`setScopeId` / `cloneNode` / `insertStaticContent`。
后者是 FindPanel（大模板含静态提升节点）首挂即炸的直接原因。

修法：新建 `gui/renderer-ops.js`——**按 `@vue/runtime-core` 的 RendererOptions
全量接口（11 必需 + 3 可选）一次性实现**，而不是按报错逐个补。
参考实现来源：`@vue/runtime-dom/dist/runtime-dom.esm-bundler.js:26-89`。
配套 `gui/dom-ops.js` = 受控 HTML 片段解析器（现居 `renderer-ops.js`，第十五批 B 起折入）（insertStaticContent 的 content 是
HTML 字符串，需解析成节点树 + anchor 语义，**不能文本化**）。

### ② sheet.rs 无 `find-*` 规则（与 R1-F 同类缺口）
class 经 renderer-ops 正确到达控件层，但受控样式表没有对应规则 → taffy 拿不到
尺寸 → 面板塌成 18px（实证：`find_probe #401=0,44 2160x18`，画面看起来空白）。

修法：按 `styles.css` 623-710 逐条补 `.find-panel/.find-cond/.find-conn/.find-rule/
.find-field/.find-glass/.find-count/.find-inbtn/.find-icon-btn/.find-progress*`；
并给 `Style` 增 `align_self_end`（CSS `position:absolute` 右锚在无绝对定位的
控件层用 `align-self:flex-end` 等价表达）。

### 验证
- `--shot-app-full` 八帧全 PASS（新增 settings/find 两组面板帧 + 过渡帧）
- 面板实测 rect：`#401=1540,44 620x117`（尺寸/右锚均正确）
- 出图可读真实内容：「请填写条件文本按行匹配·不支持跨行」+ 条件行输入框 + 边框圆角
- `probe-find.cjs` 13/13 PASS（含真实 find 引擎匹配 + searchFile 桥出站）
- gui-poc 196 + 宿主 304 单测全绿；七个探针全绿

### 方法论（本轮最重要的一条，已固化为规则）
遇到「自定义 renderer 报某 nodeOp 不是函数」时，**不要按报错逐个补**——
应直接对照框架的完整接口清单（Vue 是 `RendererOptions`）一次对齐。
R3 前 6 次尝试都是「补一个、炸下一个」，根源是没先看接口全貌。

---

## 以下为原始调查记录（过程证据，保留）

## 已确认的事实（都有实证）

1. **FindPanel 确实随 App.vue 进 bundle**，且 `ui.openFindPanel()` 可调用返回 ok。
2. **首挂必炸**：打开面板时抛
   `TypeError: N is not a function or its return value is not iterable`
   （未 minify 定位 = `hostInsertStaticContent is not a function`）。
   根因：FindPanel 大模板含 **Vue 编译期静态提升节点**，而自定义 renderer 缺
   `insertStaticContent` nodeOp。
3. **补上该 nodeOp 后不再抛错**，`find-panel` class 与面板结构都进了 ops
   （JS 侧 `err: (none)`，ops 196 条含 `find-panel`）。
4. **但控件层渲染不对**，两次尝试都失败：
   - 直接把 `content` 当文本节点 → 面板里显示**原始 HTML/SVG 源码**
     （出图实证：满屏 `<linejoin="round"><path d="M14 2H6a2…`）
   - 剥标签取纯文本 → 面板**变空白**（静态块就是面板的可见结构，剥掉即没了）
5. 面板像素位置实测：起点 y≈50（titlebar 44 之下）、底色 #262628(38)。

## 结论：`insertStaticContent` 需要真正的 HTML/SVG 解析

Vue 的静态提升把**整块子树的 HTML 字符串**交给我们。契约要求：
- 返回 `[首节点, 尾节点]` 且必须真挂进 `parent.__children`（做 anchor）
- 内容需要**被解析成节点树**（含 `<svg>` 图标交给 vline/svg.rs）

即必须为控件层补一个**受限 HTML 片段解析器**（白名单标签 + 属性映射到
`createElement`/`setText`/`insert` 的 ops 序列），而不是文本化。这是独立的一块工作，
建议单独立项（R3-B），预估中等规模。

旁证：`vline/svg.rs` 已有 SVG 子集渲染能力，图标侧可直接复用；缺的是
「HTML 片段 → ops」这一层。

## 沿途收缴的真 bug（已修，与 R3 主题无关但有价值）

- `kbGetValue`/`kbLineCount`/`kbLineContent`/`kbPositionAt` 对**未就绪句柄**
  会拿到 `undefined` 并把 `undefined.length` 读炸（新标签建模型与 store 落位
  之间有一拍空窗）。已加类型防御（非字符串按空文本/本地回退）。
- 引擎约定澄清：`find/engine.ts::matchLines` 返回 **0-based 行下标**
  （engine.ts:119 `push(i)`），不是 1-based——写断言时易错。
- `newTab()/appendTab()/closeTab()` 都是 **async**（await loadMonaco），
  建标签与写文本必须分两拍（R1-B 已记，本轮再次踩到）。

## 方法论教训（本轮最重要）

**我连续 6 次靠改代码猜，都没收敛。** 真正定位只用了两条实证：
1. 用**未 minify bundle** 拿到函数名（`hostInsertStaticContent`）
2. **JS 侧 ops vs Rust 树双端对账**（JS 有 find-panel、Rust 帧空白）

而「反复改 `insertStaticContent` 的实现去试」是**典型的无效迭代**——
契约没搞清就改实现，每次只换来一个新的症状。正确做法是**先把契约（HTML 片段
→ 节点树 + anchor 语义）想清楚再动手**。

后续如遇同类「自定义 renderer 缺 nodeOp」，应先查 Vue 的
`nodeOps` 完整接口清单（runtime-core 的 `RendererOptions`），一次性对齐，
而不是按报错逐个补。
