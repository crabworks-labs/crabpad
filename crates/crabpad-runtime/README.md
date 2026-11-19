# crabpad-runtime

共享 Rust/winit/wgpu + QuickJS 组件运行时；默认构建不启用产品编辑器、会议、插件服务或 Chrome/WebView。Vue 组件经 native 适配层生成操作流，CSS 经 `crabpad-stylec` 编成运行时规则表。

## 源码边界

- `src/vline/`、`src/render/`、`src/input/` 等为权威实现。CrabPad 产品通过 re-export 和 `src/vline/host.rs` 服务注入复用它们，不保留第二套渲染算法。
- `product-compat` 仅供产品兼容层使用；`product_sheet.rs` 和两张内嵌样式表保留现有产品回归，默认独立程序不启用该 feature。独立作者包从经过校验的外置资产加载样式。
- Cargo targets、显式 Rust 模块和内嵌资源均位于本 crate 内；没有 `#[path]` 指向产品源码。两个 examples 的 JS bundle 路径由运行者显式传入，不从产品目录推断。
- 依赖真实 MessageBox UI bundle 的 `native_dialog_and_buttons_have_stable_geometry` 保留在产品 `src/vline/tests.rs`；缺产品 bundle 仍失败，不以跳过来制造脱仓通过。

## 验证

从仓库根运行：

```text
cargo test --offline --release --workspace --lib --bins
node --test tools/tests/runtime-source-package.test.cjs
```

后者在 `target/tmp/` 的新目录里仅复制 `crabpad-runtime`、`crabpad-stylec` 和锁文件，创建独立 workspace，再真实执行 `cargo test --offline --release --workspace --all-targets`；不复制产品 `src/`、`ui/` 或 `tools/`。静态文字的测试字体（两份 Noto Sans SC + OFL）逐字节校验后复制到 workspace **之外**的同轮 `test-fonts/`，用 `CRABPAD_TEST_FONT_DIR` 明示传入；workspace 内没有原仓 `assets/` 回退。Windows 复合 Unicode 测试仍用已安装系统字体，不等于干净机器认证。开发增量测试可按已批准约定使用 `CARGO_TARGET_DIR=target/dev/...`，不能作为 clean release 证据。

## 运行观测

正常程序不启用性能日志或观测截止。显式 `CRABPAD_MEASURE=1` 时记录真实首个 presentation、帧数、事件唤醒与 deadline 唤醒；开发态私有父管道可以请求只读快照，读取已登记截止、实际窗口 DPI/尺寸、原生节点与 QuickJS 原生内存计数，不排空作者微任务、不请求重绘。终态总数与空闲区间差量必须分开。`CRABPAD_DIAG_IDLE=1` 只在测量已开启时打印截止归因，不作为性能预算认证模式。

宿主定时等待消费有限小数毫秒并向上取整；无任务才回 `Wait`，不能把小数剩余误判为无任务。真实活窗输入、干净机器和同画面性能对照仍需独立实测，单测或哈希不替代它们。

## 交付边界

当前 `publish = false`。源码可独立编译不等于完整 SDK 已验收：完整输入/焦点、CSS 合成与动画、控件矩阵、DPI、许可、干净机器和性能仍按项目计划逐项推进。Windows 是已验证平台，不据平台分支代码宣称 macOS/Linux 已可分发。主仓许可证和公开发布仍需权利人决定。
