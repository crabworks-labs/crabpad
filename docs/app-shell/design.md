# 应用界面与外壳 — 设计

## 产品入口与窗口

`src/main.rs` 保留 Windows GUI subsystem 声明，只调用本仓 `crabpad_app::entry::run`（`crates/crabpad-app/src/entry/cli.rs`）。旗标、裸路径关联、模式优先级及启动线程位于 `crates/crabpad-app/src/entry/`，不混入业务 crates。

产品窗口在 `crates/crabpad-app/src/appshell/`：`mod.rs` 持有唯一 `AppShell` 状态；`events.rs` 管事件循环，`scheduler.rs` 管帧/光标调度，`input.rs` 管产品输入接线，`compose.rs` 管编辑器与 chrome 层合成。

- Rust + winit：无边框圆角、边缘缩放、DPI 与单消息循环。`AppShell` 实现 SDK `crabpad_runtime::runtime_host::AppHost`，由 `run_app_host(&mut app)` 启动；SDK 独占 `winit` 事件循环与窗口生命周期，本仓没有自建事件循环，也不再保留旧 `runtime_host::run_host` 产品壳或五档 bundle 入口（单一 `app.cjs` + `author.tbl` 由 SDK CLI 构建）。
- 边界色由 SDK `crabpad_runtime::window::frame_rgb_state` 统一（本仓 `appshell/compose.rs` 只转发），最大化不画，失焦向 surface 退色。
- 平台服务实现在 SDK `crabpad-runtime` 的 `platform`/`window`；本仓 `crabpad-app` 的 `appio.rs`、`mem.rs` 只留产品适配与报告口径：对话框、剪贴板、工作区落位、短路径、资源管理器定位、fatal 弹窗与工作集修剪。
- Windows 图标资源：`build.rs` 声明根 `assets/crabpad.rc` 与 exe 身份，由 SDK `crabpad_assets::exe_resources` 编译并追加按 Cargo 版本生成的 VERSIONINFO；图标装载在本仓 `appicon.rs`。
- 跨平台仍是路线约束，未将本次重组冒充非 Windows 验证。

## 桥与后台回投递

权威入站表和 `pump_bridge` 在 `appshell/bridge.rs`。前端镜像仍在 `ui/src/bridge/protocol/`；重组不新增或改名协议。旧架构 75 条命令的对账分母保持不变，现有原生扩展单独报告。

不可交换的顺序：

1. chrome 早退在派发前；
2. 全部 `push_host(replies)`；
3. `flush_auto_migrate`；
4. `deliver_bg`。

后台 proxy/outbox 与 `spawn_bg` 只有 `appshell/background.rs` 一份。慢 IO/业务在后台执行，UI 线程只接线、投递和渲染，不复制业务实现。

会议接线聚拢在 `appshell/meeting_host/`；会议业务在 `crabpad-meeting`。迁移 busy/RAII、活动会议 pending 放回、设置确认先于迁移回复、结果并集语义都不因文件拆分改变。

## 帧调度与绘制

`FrameScheduler`、`BlinkTicker` 与 `request_redraw` 保持事件驱动。任何视觉状态在事件分支改变后主动请求重绘；异步图片/JS/CSS 截止按现有来源调度。

绘制与命中消费同一棵已解析副本；测量与绘制使用同一套字体/Attrs/行高。截图档独占指针，避免外部鼠标活动干扰 harness。

截图收口在 `appshell/shotreg.rs` 与其 `driver/forms/meeting/menus/panels/pixels` 子模块。出图与采样复用 `../crabkit/crates/crabpad-runtime/src/render/shot.rs`，不在产品保留第二套 PNG 算法。

## 主题与设置

`ui/src/App.vue` 的内联 `<style>`（含主题变量）是全局作者样式单源。light/dark/green 主题通过 store 与 AppConfigProvider 接线；Naive 派生 API 仍是有界适配，不承诺完整组件库兼容。

设置投影和 Scale 在 `appshell/settings.rs`，持久化在 `crates/crabpad-store/src/lib.rs`。`settings.editor`、字体字号、行高、快捷键、近期工作区与数据根保持既有语义。

## 关于、内存与外部命令

- memInfo 使用宿主 `mem.rs` 的工作集/私有提交；原生产品 web* 恒 0，不将其当全机无浏览器证明。
- memRelease 修剪工作集，回实际成功/失败并更新内存信息。
- 清理备份与下次清缓存仍有确认和持久化。
- `runCommand` 通过 `appio::run_command_detached` 执行既有外部命令功能，未引入新封装库。
