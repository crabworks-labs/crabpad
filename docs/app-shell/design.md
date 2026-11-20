# 应用界面与外壳 — 设计

## 窗口外壳（src/main.rs + src/appshell.rs + src/appio.rs）

- Rust + winit：无边框圆角窗口、边缘缩放、DPI 感知、单消息循环。
- 边界色：向 `--text` 混 45% 取中灰、画在所有层之上、最大化时不画；失焦时向 `--surface` 退 45%
  （渲染与像素闸共用 `frame_rgb_state`）。
- 窗口落位：`appio::primary_work_area` + `place_in_work_area`（尺寸按请求值算）。
- 图标：`build.rs` 编 `assets/crabpad.rc`（gen-icon.py 生成 7 PNG + 6 ICO 层）。
- 内存修剪：`src/mem.rs`（Win32 EmptyWorkingSet，memRelease）。

## 桥命令派发（pump_bridge 顺序契约）

1. chrome 早退在派发前；2. `push_host(replies)`；3. `flush_auto_migrate`；4. `deliver_bg`。
任一条移动都会让迁移结果抢在设置确认之前。入站命令面 75 条，前端协议镜像在
`ui/src/bridge/protocol/`（新增/改名必须同批改两端并跑 `coverage-bridge`）。

## 帧调度与重绘

- `FrameScheduler` / `BlinkTicker` / `request_redraw`；UI 线程只渲染，耗时命令走后台线程 + 回投递。
- 血训：凡「状态变了但只有事件驱动才重绘」的视觉项，在事件分支里主动 `request_redraw()`。

## 主题（light / dark / green）

- 设置权威 `settings.editor.theme` 三值；CSS 变量单源 `ui/src/styles.css`；
  green 为浅色系第三主题（豆沙绿 `#C7EDCC` 系）。
- naive 接线点：App.vue `<AppConfigProvider abstract :theme="naiveTheme">`；
  视图菜单 setTheme → store → Provider 全链（帧 13→18 暗、37→38 明即端到端证据）。
- 主题 token 单源：chrome/surface/text/accent/border/阴影（`--shadow-menu` 统一
  dropdown 与 select 菜单族；light/green 三层令牌：1px 定义环 + 2px 贴合 + 24px 悬浮）。

## 设置持久化（src/appstore.rs）

- `settings.json` `editor` 子树透传；`MAX_RECENT_WORKSPACES=10`；
  Scale 由 fontSize/lineHeight/uiFontSize 派生（钳位在 appshell）。
- 快捷键录制（冲突检测）；界面语言中英文（i18n 双侧）。

## About 与内存监控

- memInfo：主进程 + （历史 WebView2 期为子进程 BFS；原生版 web* 恒 0）工作集/私有提交双口径；
  对话框打开期间 2s 轮询，关闭即停。
- memRelease：逐进程 EmptyWorkingSet，回 (成功数, 失败数)；释放后立即补发 memInfo 刷新。
- 清理缓存：clearBackups（即时）+ cacheClean（下次启动）组合，confirm 前置。

## 运行外部命令

`runCommand`（宏替换）→ `appio::run_command_detached`（CreateProcessW + DETACHED_PROCESS）。
