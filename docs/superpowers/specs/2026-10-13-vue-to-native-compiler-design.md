# Vue → 自研框架 编译器设计（gui-poc V 线）

状态：**已定方向，分阶段实施**（2026-10-13）
决策人：用户（四问四答，见 §1）
适用：`.worktrees/gui-renderer/gui`（新架构 gui-poc）

## 1. 已确认的决策

| 议题 | 结论 |
|---|---|
| 编译产物形态 | **原生 IR + 极薄运行期**：构建期把 SFC 编译成自研框架的原生节点树/绑定/样式表；运行期**不再加载 Vue runtime-core**，也不再靠 RendererOptions 打补丁 |
| 运行期 JS 引擎 | **去掉 QuickJS，全部编译到 Rust** |
| `ui/src/**` | **继续零改动**（编译器直接吃现有 SFC/CSS） |
| 推进顺序 | 先收尾显示修复 + 重打包，再开编译器 |

## 2. 现状（要被替换的路径）

```
ui/src/**.vue ──esbuild/vite──▶ app-full-bundle.cjs ──QuickJS──▶ Vue runtime-core
                                                                   │ RendererOptions
                                                                   ▼
                                                          VLINE ops (\x1e/\x1f 流)
                                                                   ▼
                                                     Rust tree.rs 树 + sheet.rs 手写样式表
```

两处结构性痛点（本项目已反复踩中）：

1. **样式靠手写注册表**：`sheet.rs` 是按 class 名查表的**类型化注册表，不是 CSS 解析器**。
   任何未注册的 class **静默无样式**——R1-F、R3-B、R4 三轮布局缺口全部同一个根因。
2. **运行期补丁式适配**：Vue 的 `RendererOptions` nodeOp 缺一个就在运行期炸一次（
   `insertStaticContent` 的 HTML 片段语义曾是查找面板首挂即崩的根因）。适配成本随组件数线性增长。

## 3. 目标架构

```
ui/src/**.vue            （零改动）
      │
      │  vue-nativec  （新增编译器，Node/TS，构建期）
      │   ① SFC 解析（@vue/compiler-sfc）
      │   ② <template> → 原生 IR（静态树 + 动态绑定/条件/循环/插槽）
      │   ③ <style> + styles.css → 样式规则表 IR（真正的 CSS 解析）
      │   ④ <script setup> → 状态机/逻辑描述（分阶段，见 §4-C）
      ▼
  native-ui.ir（JSON，构建产物，不进版本库）
      │
      ▼  Rust 运行期（gui-poc）
  极薄运行期 = IR 实例化 + 极薄响应式(signal/effect) + 事件派发 + 渲染
  （无 QuickJS、无 Vue runtime、无 ops 流解析）
```

要害：**适配工作从"运行期逐个 nodeOp/逐个 class 补"变成"构建期一次性编译"**，
漏项从"运行期静默错"变成"编译期报错"。

## 4. 分阶段（按"价值/风险"排序，每阶段独立可用）

### A. 样式编译器（先做，收益最大、风险最低）
- 输入：`ui/src/styles.css` + 每个 SFC 的 `<style>` / `<style scoped>`
- 输出：样式规则表 IR（选择器[tag/class/属性/祖先/后代] → 声明集），Rust 侧加载
- 替换：`sheet.rs` 手写注册表（保留为内建兜底）
- 覆盖：CSS 子集——flex 布局 / 尺寸 / padding-margin / 颜色 / 边框 / 圆角 / 字号 /
  行高 / 伪类（:hover 只做静态近似）/ 伪元素（跳过并报告）/ CSS 变量（主题三底座）
- **即时收益**：消灭"漏类名=静默无样式"根因；布局缺口类回归不再复发
- 验收：编译器对既有 class 清单的覆盖率报告（未覆盖选择器必须显式列出，不静默）

### B. 模板编译器（IR + 解释器）
- `@vue/compiler-sfc` 编译 `<template>` → IR：静态节点树 + 动态部分（表达式、绑定、事件、
  `v-if/v-else/v-for`、插槽、动态组件）
- Rust 侧 IR 解释器：实例化树、求值表达式、派发事件；**不再跑 Vue 的 patch/diff**
- 需要一个极薄响应式（signal/effect）+ 模板表达式求值器（模板里是 JS 表达式子集，
  如 `tab.dirty`、`items.length > 0`、`:class="{active: i===cur}"`）
- 组件组合：props / slots / emit；生命周期钩子按语义映射
- 验收：用现有组件逐个对拍——同一组 store 状态 → 老路径与新路径产出的树/样式表一致

### C. 逻辑编译（最难，需再拍板）
`ui/src` 的 JS/TS 逻辑面：9 个 Pinia store + `bridge/client.ts` + 查找引擎 +
会议系统 + 插件宿主（`ui/src/plugins/`）≈ 数千行 TS。
「去 JS 引擎」要落地必须分档：

- **C1 静态可编译子集**：`<script setup>` 仅允许 data/computed/methods/watch + 明确的
  TS 类型；编译器生成 Rust 结构体与函数。覆盖面有限，但语义可控、无解释器。
- **C2 受限解释器**：编译成自研字节码/表达式树由 Rust 解释（比"编译成 Rust 源码"实际）。
- **C3 混合**：视图与状态编译，**不可预知代码**（插件 `main.js`）另想办法。

**必须用户拍板的冲突点**：`ui/public/plugins/**` 的 9 个系统插件与第三方插件都以
`main.js`（UMD JS）+ `CrabPadPlugin.activate(ctx)` 形式提供。**没有 JS 引擎，插件体系
（P5/P6 全部能力）无法运行**。可选：
  (a) 每个插件额外提供"编译后产物"（插件作者用同款编译器编译）；
  (b) 保留一个受限 JS 引擎**仅供插件**（与"去 JS 引擎"部分相悖，但保住插件生态）；
  (c) 插件能力改用声明式清单（静态贡献）+ 内建 Rust 实现，去掉任意 JS 插件。
→ 未决，等用户选。

## 5. 风险与诚实边界

- **把未改动的 TS/Vue 全量编译成 Rust 是研究级问题**（动态类型、闭包、原型、
  第三方库语义）。因此 §4 按 A→B→C 递进，**每一步都能独立交付并验证**，
  而不是"一次到位重写"。C 阶段若要走 C1，必然要接受"部分组件无法编译"，
  编译器必须给出**显式不支持清单**而不是静默降级。
- 与"ui/src 零改动"的张力：零改动 + 全量编译在 C 阶段很可能不可兼得。
  建议：A/B 阶段严格零改动；C 阶段若遇不可编译构造，**先列清单再谈**，
  由用户决定是改 ui/src 还是给编译器加特例。
- 桥协议不受影响：前端 `bridge/client.ts` 的语义在 IR/运行期侧继续满足
  （`window.chrome.webview` 等价通道由 Rust 直接提供），76 命令对齐工作不回退。

## 6. 与当前目标（功能对齐 + 可测发行版）的关系

编译器是"怎么做"的替换，**不改变最终验收口径**：老架构 76 命令 / 23 组件 /
会议/插件/查找/设置等能力面逐项「已对齐 / 未对齐 / 按设计不支持」+ 证据。
迁移期两条路径并存：IR 路径逐组件替换，老 Vue 路径逐组件下线，每步对拍。
