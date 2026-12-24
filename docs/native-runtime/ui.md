# 原生运行时（V 线）— 人工视觉与交互验收

正式自动验收不运行截图、窗口图像对照或桌面自动化。`npm run release` 覆盖 QuickJS 装载、协议/覆盖率、ASR、Vue/TypeScript 与 Node/Rust 测试，但不把像素与真实桌面输入算作自动 PASS。

需要人工验收时，启动 `target/release/crabpad.exe`，按产品实际使用流程检查主界面、编辑区、主题/字号、菜单和弹层、文件与会议入口；组件专项可运行 `target/release/crabpad.exe --vline-ui scaffold` 检查控件状态、遮罩和交互回流。人工检查不需要保存截图，也不阻塞正式构建流程。

旧 Browser Use、webref 与 layout 外部采集对照工具链已随旧架构退役并删除，不再随仓提供；上面的检查属于人工验收，不属于统一构建/测试入口的必跑步骤，也不代表自动验收通过。
