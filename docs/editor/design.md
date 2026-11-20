# 编辑器与预览 — 设计

## 编辑内核（src/edit/）

- **文档模型**：`doc.rs` RopeDoc（行树 + 撤销/重做 `txn.rs`）、导航 `nav.rs`、大窗口调度 `window_sched.rs`。
- **内核桥**：`src/edit/bridge.rs` —— `ui/native/components/editor-shim.js` 的 `ITextModel` 代理
  ↔ Rust `RopeDoc` 注册表；编辑器文本权威在 Rust，JS 侧只发操作流。
- **语法**：Monarch 移植 `src/edit/monarch/`（编译器 `compile.rs` + lexer + 16 语言定义，
  从 `ui/public/plugins/<id>/lang/*.monarch.json` 装载）；双引擎：线性 regex 覆盖大部分场景，
  完整 Lexer 用于复杂规则。
- **查找**：`find.rs` 全文/正则/大小写；`diff.rs` 行差异；K0 黄金差分 harness（`src/k0.rs`）做渲染基线对照。

## 编码与 BOM

- 编码检测：UTF-8 / GBK / UTF-16LE/BE（BOM 优先 → chardetng 启发式），写回按检测编码。
- **BOM 全链路**：磁盘 → `Encoding::detect` → 回包 `bom` → 前端 DocTab.bom → 状态栏
  「UTF-8 BOM」显示 → 用户移除/添加 → 置 dirty → 保存按显式 bom 位写盘（`write_file` 第四参）。
- 语义契约：**打开什么形态，保存保持什么形态**；BOM 只因用户显式操作而变
  （修复过「无 BOM UTF-8 保存被塞 BOM」缺陷）；GBK 无 BOM 概念；BOM 不进 undo 栈。
- 会话恢复载荷含 `bom`（`session.rs` normalize 白名单）。

## 格式化（src/format.rs）

JSON/JSONC（格式化/minify/escape/unescape，serde 快路径 + 容错）、SQL（关键字大写、
CASE WHEN 缩进、子查询跟随式）、Markdown、XML（两空格缩进）。经桥 `formatTextReq` 调宿主，
后台线程 + `reqId` 多路复用回 `formatTextResp`；前端不重复实现。

## 大文件模式（src/large.rs）

- 超阈值（设置可配）进入只读窗口：`readLines` 行窗口（count clamp 2000、BOM/CRLF 剥除）、
  `writeSlice` 切片编辑（两遍流式、主导行尾重排、tmp+rename 原子写、totalLinesBefore 校验）。
- 流式全文查找：首命中急送 + 每 500 一批 + 进度双闸（8192 行 / 350ms）+ 命中上限 10000 +
  seq 失效取消（`searchCancel` 作用于 `searchFile` 的 SEARCH_SEQ）。
- **当前边界**：宿主已发 `fileLarge`，但前端大文件窗口 UI 未接线（用户明示本轮不做）。

## 列模式与行操作（IDEA 键位）

列选择 Alt+Shift+Insert、Alt+滚轮纵向列选择、自动换行开关；行注释/块注释、大小写
（U/L/T）、排序（数字感知）/去重/删空行/行转置、复制/删除/上下移动行。默认键位表在
`ui/src/keys.ts` 的 `DEFAULT_KEYS`，支持自定义录制。

## 文件对比与合并

- 两栏对比：标签级 `diffTarget`，左=目标只读、右=当前可编辑；Monaco DiffEditor 原生
  高亮/sash/滚动同步；同类型语言限制（langId 不一致拒绝）；大文件标签禁用。
- 三栏合并（MergePane）：左=当前、中=可编辑结果、右=目标；两侧箭头批量带入；
  结果经 pushEditOperations 全文替换回当前 model（保 undo）；300ms 防抖重算。
- 分隔带：1px 线 + 6px 热区 + hover 高亮；分屏比例会话内保持。
- 跨文件查找/替换：`workspace_find.rs` 工作区根 + 通配过滤 + 全词匹配 + 部分成功语义。

## 预览

- Markdown：分屏 + 滚动同步，本地图片 base64、远程图片懒加载，GFM 表格/任务列表/嵌套列表；
  锚点同步 `ui/src/preview/anchorSync.ts`。
- SVG：img + data URL 实时刷新，残缺 SVG 错误占位。
- 截图粘贴：Ctrl+V → 宿主存 `assets\截图-<stamp>.png` → 插入链接。
- **当前边界**：`PreviewPane` 为桩（用户明示组件面大工程暂不做）；打包态目检走 `--vline` 档。
