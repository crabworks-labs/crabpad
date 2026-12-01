# CrabPad 文档导航

CrabPad = **Rust 原生宿主（winit + wgpu + cosmic-text + Taffy）+ QuickJS 中的 Vue 3 运行时**
轻量文本编辑器。跨平台是路线约束，当前只在 Windows 验证。旧 WebView2 宿主已退出主干，
源码留底在分支 `release/webview2`（不要往主干拷回）。

> 2026-11-19 文档整理：文档按模块归并为下表八组（每组 `design.md` 设计 / `ui.md` 布局与交互 /
> `plan.md` 实施状态与待办）；旧分类目录与历史证据已删除，git 历史可查。批次证据改落
> `.tmp/test-evidence/`（不入库）。

## 模块索引

| 模块 | 设计 | 布局与交互 | 实施状态 |
|---|---|---|---|
| [编辑器与预览](editor/design.md) | [editor/design.md](editor/design.md) | [editor/ui.md](editor/ui.md) | [editor/plan.md](editor/plan.md) |
| [文件与工作区](workspace/design.md) | [workspace/design.md](workspace/design.md) | [workspace/ui.md](workspace/ui.md) | [workspace/plan.md](workspace/plan.md) |
| [应用界面与外壳](app-shell/design.md) | [app-shell/design.md](app-shell/design.md) | [app-shell/ui.md](app-shell/ui.md) | [app-shell/plan.md](app-shell/plan.md) |
| [插件体系](plugins/design.md) | [plugins/design.md](plugins/design.md) | [plugins/ui.md](plugins/ui.md) | [plugins/plan.md](plugins/plan.md) |
| [会议与语音](meeting/design.md) | [meeting/design.md](meeting/design.md) | [meeting/ui.md](meeting/ui.md) | [meeting/plan.md](meeting/plan.md) |
| [原生运行时（V 线）](native-runtime/design.md) | [native-runtime/design.md](native-runtime/design.md) | [native-runtime/ui.md](native-runtime/ui.md) | [native-runtime/plan.md](native-runtime/plan.md) |
| [组件脚手架](scaffold/design.md) | [scaffold/design.md](scaffold/design.md) | [scaffold/ui.md](scaffold/ui.md) | [scaffold/plan.md](scaffold/plan.md) |
| [构建与发布](build-release/design.md) | [build-release/design.md](build-release/design.md) | [build-release/ui.md](build-release/ui.md) | [build-release/plan.md](build-release/plan.md) |

## 跨模块权威文档

- **功能对齐台账**（当前分派 80 / 旧架构分母 75 + A.x 历史判据，`crabpad-tools ledger-complete` 消费）：
  [native-runtime/parity-ledger.md](native-runtime/parity-ledger.md)
- **脚手架作者指南**（活文档）：`ui/src/scaffold/{README,COMPATIBILITY,CSS-SUPPORT}.md`
- **后端职责索引**：[../backend/README.md](../backend/README.md)
- **共享运行时说明**：[runtime](../backend/crates/crabpad-runtime/README.md)、[stylec](../backend/crates/crabpad-stylec/README.md)
- **代理工作约定**：仓库根 `AGENTS.md`

## 快速命令

```sh
npm run release                       # 唯一正式入口：从零构建、全量测试、14 项自动验证、目录包与 ZIP、安装器（成品落 target/release/）
npm run release -- --installer-probe  # 可选：静默安装逐文件比对探针（安装器默认已生成；写 HKCU，勿在沙箱跑）
npm --prefix ui test                  # 统一运行 UI 业务和 SDK Node 回归
node packages/crabpad-sdk/crabpad/check/verify.cjs                  # 仅对已构建 release 执行自动验证；截图由人工检查
node packages/crabpad-sdk/crabpad/build/clean-target.cjs --check-only  # 清理安全预检，不删除文件
node packages/crabpad-sdk/crabpad/build/clean-target.cjs           # 清理可再生目标产物；先归档需保留的证据
```
