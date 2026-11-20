# 原生运行时（V 线）— 设计

## 渲染管线

```
Vue 3 组件树（QuickJS rquickjs 承载） → 操作流（ui/native/components/renderer-ops.js）
  → 建树 tree.rs → CSS 规则解析 resolve → Taffy 布局 layout.rs → 图元绘制 paint.rs → wgpu
```

- **crate 拆分**：共享运行时 `crates/crabpad-runtime`（vline/render/input/asset_manifest/sha256/ime）
  + CSS 编译器 `crates/crabpad-stylec`；产品薄适配 `src/vline/`（host.rs 注入编辑内核/插件服务，
  mod.rs re-export 共享实现）。产品通过 re-export 复用，不保留第二套渲染算法。
- CSS 规则表：`ui/src/styles.css` → `crabpad-tools styles` → `native-styles.tbl`（编译期常量）；
  naive 提取 `native-naive.tbl`；手写兼容注册表 `product_sheet.rs`（feature 门控）。
  权威层 `cssrules.rs::apply_path`（逃生门 `CRABPAD_CSS_LAYER=0`）。

## 关键子系统

- **层叠**：stacking context 树（A.41，从单层近似升级）；诊断 `crabpad-tools stacking-report`；
  窗口内 HUD（F12 / `CRABPAD_DIAG_STACKING=1`）。
- **CSS 动画**：transition/keyframes 走 Rust 单调时钟时间线（target/presentation 分离、
  首挂播种、取消/反转、fill 各态、CSS 级联 animation-then-transition）；Vue Transition/
  TransitionGroup/v-show 共享原生适配；媒体查询有界覆盖（px 视口/方向/配色/reduced-motion）。
- **图像**：`render/image.rs` 解码/图集/后台装载；登记只在解析期；uv 稳定性 = generation +
  retains(keys) 双查；`Scene::set_images` 必须在 `set_lines` 之后；离屏 `load_sync_all`
  禁用于活窗 UI 线程。边界：外部 SVG 经 img 只到解码不上屏、无 GIF/WebP 动画/EXIF 方向。
- **输入**：键盘（keydown/keyup/code/meta/repeat/composition）、指针（clickable 只按按压族判、
  tap 单事件带坐标）、文本选择（UTF16/whole-grapheme、document.getSelection 只读契约）、
  IME；文字选择权威在 Rust 文本模型。
- **naive-ui 集成**：元素级 `--n-*` 变量级联 + setRects 浮层收敛环 + 三条定时通道；
  全仓禁原生 `<select>`（NSelect naive 链路）。

## 度量与观测

- `CRABPAD_MEASURE=1`：真实首个 presentation、帧数、事件/deadline 唤醒；
  开发态私有父管道只读快照（已登记截止、DPI/尺寸、原生节点、QuickJS 内存）。
- 终态总数与空闲区间差量必须分开；宿主定时等待消费有限小数毫秒并向上取整。

## 跨引擎保真（webref / layout 闸门）

- webref：V 线 vs 官方 Browser Use 采集的同源多帧，同一不变量集双侧断言 + 几何逐轴 parity
  （x/y/w≤12px、内容驱动 h≤24px）；工具链 `tools/build-webref.cjs` + `tools/check-webref.cjs`，
  孪生入口 `tools/webref/entries/`。
- layout：CSS 布局数学双引擎 34 案例 × DPI 1/1.5/2（`tools/check-layout.cjs`）。
- 两者缺官方采集结果**照记 FAIL**（设计上的 fail-closed，不从 shell 启动浏览器）。
