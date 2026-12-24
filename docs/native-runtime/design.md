# 原生运行时（V 线）— 设计

## 渲染管线

```text
Vue 3（QuickJS） → ../crabkit/vue-native/runtime/renderer-ops.js 操作流
  → Tree → CSS resolve → Taffy layout → paint → wgpu
```

共享实现为 `../crabkit/crates/crabpad-runtime/src/` 的 `vline/`、`render/`、`input/`、`ime.rs` 等；CSS 解析与表编码为 `../crabkit/crates/crabpad-stylec/src/`。清单与 SHA-256 只有 `../crabkit/crates/crabpad-assets/src/` 一份实现，runtime 通过依赖/re-export 复用它们。

产品薄适配在 `crates/crabpad-app/src/vline/host.rs`：注入编辑内核与插件服务。通用 runtime 不依赖产品、编辑器、插件或会议，`product-compat` 仅供现有产品规则注册与回归使用。

## 样式

`ui/src` 的 CSS 由 SDK `crabpad-stylec --compile-ui ui/src <表> <json>` 编译成作者样式表 `author.tbl`，随前端产物写入 `<target>/build/<build-id>/`。Rust 侧唯一作者表由 `crates/crabpad-app/build.rs` 在编译期调用同一实现 `crabpad_stylec::report::compile_ui_directory(&ui_src, "ui/src")` 生成到 `OUT_DIR/author.tbl`，再由 `include_str!(concat!(env!("OUT_DIR"), "/author.tbl"))` 编入 `crate::vline::AUTHOR_TABLE`——仓库不签入 `.tbl` 副本，也不再有 `rust.styleTables` 对账；改 CSS 后 `cargo build` 自动重编。SDK 内置组件样式表 `native-naive.tbl` 由 `../crabkit/tools/vue-nativec/extract-naive.mjs` 定向提取并随 SDK 成品烘焙，仍是编译期常量。

独立作者项目按 generation 从校验过的外置规则表装载，不要求每次作者 CSS 修改都重编 Rust。`cssrules.rs::apply_path` 是权威级联，`CRABPAD_CSS_LAYER=0` 仅为已有诊断逃生门。

## 关键子系统

- **层叠、裁剪与命中**：stacking context 树，同源 frame/clip/transform；`crabpad-check stacking-report` 与产品 F12 HUD 用于诊断。
- **动画**：Rust 单调时钟的 target/presentation、transition/keyframes、取消/反转/暂停与声明边界；Vue Transition/Group/v-show 共享原生反馈，不以猜测 CSS 时长代替生命周期。
- **图片**：`render/image.rs` 的后台读取/解码、图集与有界 SVG/动图/适配路径；解析期登记，代次和 retains 双查，`Scene::set_images` 在 `set_lines` 后。活窗不调用离屏同步装载。
- **输入**：键盘/IME、指针、表单与静态选区、焦点、文件快照的有界合同。原生输入状态与 DOM 只读反馈不是产品业务；独立运行器合同不自动扩展为产品活窗完成。
- **Naive**：元素级变量、ResizeObserver 收敛、定向构建锚点与组件样式；不认证任意 Naive/Web 组件替换。

完整支持范围、预算和未认证项以 `../crabkit/docs/scaffold/COMPATIBILITY.md` 当前矩阵为准；不复用已被后续实现取代的早期图片/CSS 缺口作为当前结论。

## 度量与测试边界

`CRABPAD_MEASURE=1` 记录真实首帧、帧数和事件/deadline 唤醒。私有父管道读取已登记截止、DPI/尺寸、节点与 QuickJS 内存；读取不推进作者任务、不请求重绘。终态总量与空闲区间差量分开，有限小数截止向上取整。

Rust examples、integration 和字体支持文件由本 crate 持有。脱仓测试只复制 assets/runtime/stylec 三个源码包与锁文件，显式从工作区外提供测试字体，不把仓库 UI/产品源码作为隐藏输入。

## 跨引擎保真

- webref：旧跨引擎对照工具链（Browser Use 六场景）已随旧架构退役并删除，不再随仓提供。
- layout：`../crabkit/reference/check-layout.cjs`，34 案例 × DPI 1/1.5/2 = 102 配对，独立数学期望与父链、双引擎逐侧和 parity。
- 两门只接受官方 Browser Use 的真实采集；缺结果、错 seal、漏 DPR 照记 FAIL，不从 shell 启动浏览器、不缩分母。

源码包编译、离屏 GPU 和来源哈希各有证明边界，不能代替真实桌面输入、遮挡、干净机器、其他平台、性能或再分发许可验收。
