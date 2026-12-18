# 编辑器与预览 — 实施状态

## 已完成

| 面 | 状态 | 要点 |
|---|---|---|
| 编辑内核 K0–K5 | ✅ | RopeDoc/txn/nav/window_sched + Monarch 编译器 + 双引擎；M5 内核×渲染对接（着色/选区/查找装饰 + K5 窗 + 检查点缓存），bench-m5 冷跳 991ms / 二跳 7.15ms |
| 桥命令面 | ✅ 75/75 | fileOpen/fileSave/fileReinterpret/readLines/writeSlice/searchFile/formatTextReq/diffPick 等全部分派 |
| 编码与 BOM | ✅ | 检测/写回/BOM 可见可控/「无 BOM UTF-8 保存被塞 BOM」缺陷修复（有回归单测） |
| 格式化 | ✅ | JSON/SQL/MD/XML + reqId 多路复用 |
| 大文件切片域 | ✅（宿主面） | readLines/writeSlice/流式查找 + 进度双闸 |
| 列模式/行操作 | ✅ | IDEA 键位全量 + 自定义录制 |
| 跨文件查找替换 | ✅ | searchInFiles/replaceInFiles 部分成功语义 |
| diff/merge | ✅ | 两栏 + 三栏合并 + 同类型限制（WebView2 期实现，内核面延续） |

## 待办 / 边界（用户明示暂不做）

- **PreviewPane 桩**：预览管线与截图粘贴未接线——组件面大工程，需用户决策排期。
- **宿主原生大文件窗口入口**：`fileLarge` 已发出，前端窗口 UI 未接线。
- 0.5–1.5s 句级流式转写粒度精化（属会议域，需 live VAD + 部分片转写，另批）。

## 回归口径

- 单测：`cargo test --offline --locked --release --workspace --lib`（所有职责 crates）；bins/integration/examples 另按全部 targets 验证，不拿裸产品 `--lib` 充当全仓。
- 截图：`node packages/crabpad-sdk/crabpad/check/verify.cjs` 三套 `--shot*`（帧表与行为在 `backend/crates/crabpad-host/src/appshell/shotreg.rs` 及其子模块）。
- 黄金差分：`target/release/crabpad-tools.exe editor-golden`。
