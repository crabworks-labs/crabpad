# 原生运行时（V 线）— 实施状态

## 里程碑（台账 A.x 全文见 [parity-ledger.md](parity-ledger.md)）

| 段 | 内容 |
|---|---|
| A.29–A.31 | 主题/字号/字体接线三批（M2 收口） |
| A.32–A.33 | M1 布局引擎收口 + M3.2 select 展开 |
| A.34–A.35 | 闸门一条命令 + 截图档独占指针 + 目录归位/工具同源 |
| A.36 | 原生插件体系 |
| A.37 | webref 跨引擎保真对照落地（第 17 档） |
| A.38–A.40 | AppSelect 迁 naive NSelect + 菜单 naive 化收口 + 样式面审计 |
| A.40–A.43 | 菜单遮挡层语义 + stacking context 树 + 诊断 devtool + HUD |
| A.44+ | 组件脚手架切片（见 [../scaffold/plan.md](../scaffold/plan.md)） |

## 已验证基线（最近）

`cargo test --offline --release --workspace --lib` 全绿；`node tools/verify.cjs` 18 项
（webref/layout 两门为设计上的 fail-closed）；smoke 七例 PASS。

## 待办 / fail-closed 边界

- **官方浏览器采集**：webref/layout 两门待官方 Browser Use 采集结果导入（`--browser-results`）。
- **干净机器启动**、独立依赖分发、再分发许可终审、活窗桌面保真（需 Computer Use）。
- `<img>` 通道边界：外部 SVG 不上屏、无 GIF/WebP 动画、无 EXIF 方向、object-fit 仅 fill。

## 血训速查（改引擎前必读，全文见台账）

绘制与命中同一份解析副本；测量与绘制同一套 Attrs；line-height 沿祖先取值（测量/paint 同口径）；
假 DOM 锚点必须带 nextElementSibling；naive 浮层收起是 v-show 不是卸载；
VVirtualList 行要等 ResizeObserver 收敛环；`scale` 必须在 props 顶层；
CSS 百分比 inset 进 calc() 整条失效；图像登记只在解析期；全局 image store 测试要串行化。
