# 编辑器与预览 — 设计

## 编辑内核（crates/crabpad-editor/src/）

- **文档模型**：`RopeDoc`、事务 `RopeTxn`、导航、行差分与大窗口调度。实现分别在本 crate 的 `doc.rs`、`txn.rs`、`nav.rs`、`diff.rs`、`window_sched.rs`。
- **内核桥**：`bridge.rs::KernelBridge` 对接 `ui/src/native/editor-shim.js` 的 `ITextModel` 代理。文本权威在 Rust；产品编辑表面（`EditorSurface`，以 SDK `CustomLayer` 挂载）与桥共享同一份事务文档，不复制第二个模型。
- **语法**：`monarch/` 中的编译器与 lexer；产品语言资源来自 `ui/public/plugins/<id>/lang/*.monarch.json`。独立内核测试使用自己的测试输入，真实插件资源另由产品集成测试核对。
- **查找**：`find.rs` 保留全文/正则/大小写规则。黄金差分数据类型与算法在 `golden.rs`，控制台编排在 `crates/crabpad-check/src/golden.rs`（`crabpad-check editor-golden` 子命令）。

编辑内核不依赖窗口、wgpu、winit、QuickJS 或产品 crate。产品侧的绘制/键盘接线在 `crates/crabpad-app/src/surface.rs` 与 `appshell/documents.rs`；窗口生命周期与通用输入/焦点/表单原语由 SDK 宿主 `crabpad-sdk` 提供。

## 编码与 BOM

权威实现为 `crates/crabpad-text/src/codec.rs`；文件格式元数据在同 crate 的 `file.rs`。

- UTF-8/GBK/UTF-16LE/UTF-16BE：BOM 优先，随后检测；写回按明确编码与 BOM 位处理。
- 磁盘 BOM → 回包 `bom` → 前端标签与状态栏 → 显式添加/移除 → dirty → 保存。BOM 不进文本 undo 栈。
- **打开什么形态，保存保持什么形态**，除非用户显式修改；GBK 没有 BOM。
- 会话载荷的 BOM 白名单由 `crates/crabpad-store/src/lib.rs::normalize_session_tab` 保留。

## 格式化

`crates/crabpad-text/src/format/`（`json.rs` / `sql.rs` / `markdown.rs` / `xml.rs`）实现 JSON/JSONC 格式化/minify/escape/unescape、SQL、Markdown 与 XML。`formatTextReq` 经 `crabpad-app` 后台线程执行，以 `reqId` 回 `formatTextResp`；前端不重复业务算法。

## 大文件服务

`crates/crabpad-workspace/src/large.rs`：

- `readLines` 行窗口，count 钳位 2000，剥除 BOM/CRLF。
- `writeSlice` 两遍流式写回，保留主导行尾与未改区字节，临时文件 + rename，校验 `totalLinesBefore`。
- 首命中急送、每 500 一批，进度 8192 行/350ms 双闸，命中上限 10000；取消保持既有 `SEARCH_SEQ` 语义。
- **产品边界**：`fileLarge` 已发出，原生大文件窗口入口尚未接线，不把服务存在写成 UI 已完成。

跨文件查找替换在同 crate 的 `workspace_find.rs`，保留通配过滤、全词、编码/BOM、备份与部分成功/取消语义。

## 行操作、对比与预览

列选择、注释、大小写、排序、去重、删空行、复制/删除/移动行的入口与默认键位见 `ui/src/keys.ts::DEFAULT_KEYS`，产品动作接线见 `appshell/documents.rs`。

两栏 diff、三栏 merge 的组件设计源延续旧 WebView2 方案；Rust diff 内核并不等于旧浏览器组件全部在原生产品可用。`EditorHost`/`PreviewPane` 的产品组件面仍有边界。

Markdown/SVG 预览、锚点同步与截图粘贴的设计源在 UI；`PreviewPane` 当前仍是桩，不能用独立运行时的图片合同替代产品预览验收。打包态组件目检走 `--app-full`（或 `--shot-app-full <目录>`）档。
