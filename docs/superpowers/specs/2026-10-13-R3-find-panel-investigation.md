# R3 查找面板：调查结论（未落地，需专项）

本轮目标「打通真实 FindPanel」**未达成**，但把根因定位到了单点，且**未污染已验证基线**
（R2 五帧仍全 PASS，196+304 单测、六个探针全绿）。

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
