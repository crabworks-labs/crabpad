---
name: crabpad-ui-component
description: CrabPad 前台组件研发流程（V 线假 DOM 渲染器，非浏览器）：新增或抽取 Vue 组件、统一输入框/下拉选/选择器、接入表单校验、补组件单测与截图帧时使用。含 wrapper 与原生控件分工、AppInput/AppSelect 范式、ui/src/styles.css 单源、bundle 与 native-styles.tbl 重编、verify.cjs 闸门与 V 线血训。
---

# CrabPad 前台组件研发

## 这个技能解决什么

CrabPad 的 UI 不是浏览器：Vue 3 跑在 QuickJS 里，DOM 是 Rust 侧假树，CSS 经
`src/vline/cssrules.rs` 编译成 `src/vline/native-styles.tbl` 后自绘上屏。浏览器上成立的写法
（伪元素、outline、`flex:1 1 0` 上的输入框、`max-height: calc(100% - Npx)`）在这里会**静默失效**。
本技能给出「新增/统一一个前台组件」的固定流程，避免同一控件写出第 N 份实现。

## 第 0 步：先判三件事

1. **是不是已有组件的第二份实现？** 先 `rg` `ui/src/components/` 与 `ui/src/styles.css`。
   同类控件出现第 2 份就抽组件（先例：AppInput 从参会人对话框抽出后回填 21 处）。
2. **是不是 V 线支持子集？** 对照 [references/vline-css-limits.md](references/vline-css-limits.md)。
   拿不准时先写最小样式、重编规则表、跑一帧截图看真值，不要凭浏览器经验下结论。
3. **有没有业务逻辑混进来？** 组件只做展示 + 交互编排 + 纯 UI 状态；IO / 持久化 / 业务规则
   在 Rust 宿主（AGENTS.md 硬性约定 4）。纯计算（校验、映射、格式化）抽成
   `ui/src/<domain>/<x>.ts` 纯函数模块，组件只引用——这样 `node --test` 能真跑。

## 第 1 步：定形——布局壳 + 原生控件内核

组件 = **wrapper（布局与状态）+ 真 `input`/`select`/`textarea`（行为通道）**：

- wrapper 承担布局与状态类（`.ai-grow` / `.ai-block` / `.is-error` / `.is-disabled`），
  宽度由父级 flex 决定；
- 内层必须保留真控件：V 线的焦点、IME、caret、命中、原生 select 弹层都挂在这些标签上。
  自造一个假控件等于把这些通道全丢。
- 共享组件的样式写 `ui/src/styles.css`（BEM 两段式：`.app-x` / `.app-x__inner`），
  **不写 scoped SFC 样式**。`crabpad-tools styles` 会把 `styles.css` 与各 SFC `<style>`
  一起编进规则表，把共享原语放进单一全局块，优先级才可推理、任意父级才可覆写。
  页面私有版式 CSS 可以留在该页 SFC 的 `<style>` 里。

### 原生控件的既定事实（接组件前必须知道）

- `input` / `textarea` 的文本、caret、IME 组合段由 `paint_input` 绘制，值是 JS `__inputValue`；
  组件不要再画一份文字。
- `<select>` 的选中项文字与右侧 ▾ 由宿主绘制（`src/vline/paint.rs` 的 `node.tag == "select"`
  分支），布局 measure 已预留 `font_size*0.9` 的箭头宽度；**不要**用 CSS 画箭头或塞 SVG 后缀。
- 点击 `<select>` 打开宿主浮层 `Overlay::Picker { app, select_id }`（`src/appshell.rs`），
  选项来自 `ui/native/components/renderer-ops.js` 维护的 `el.options`。
  ⇒ 下拉组件必须**包住真 `<select>`**，只统一外观/宽度/字号/禁用态，不重写弹层。
- `disabled` 落到原生标签即可：V 线命中层对 `disabled=true` 返回 `Hit::Blocked`，
  同时 `:disabled` 标记会注入选择器匹配键（`tree.rs` / `cssrules.rs`）。

## 第 2 步：实现组件（以 AppInput 为模板）

完整拆解见 [references/app-input.md](references/app-input.md)。骨架固定为：

```vue
<div class="app-x" :class="{ 'is-focus': focused, 'is-disabled': disabled, 'is-error': error !== '' }">
  <div class="app-x__box">
    <slot name="prefix" />
    <input class="app-x__inner" … />
    <slot name="suffix" />
  </div>
  <div v-if="error !== ''" class="app-x__error">{{ error }}</div>
</div>
```

- `v-model` 用 `modelValue` + `update:modelValue`；需要「用户改值」语义再发 `change`。
- 文案一律走 `ui/src/i18n.ts` 的 `t()`（单文件 ZH/EN 字典），不写死中文、不拼英文。
- 校验规则放独立纯函数模块（`appInputRules.ts` 风格：`validate(value) => true | string`）。
  规则触点在离开输入后（blur / enter）；输入中只做「已报错的即时撤销」，不在打字时打扰。
  组件只管输错提示，**提交侧必须再校验一遍**（点提交不经过 blur 时不会自动报错）。
- 状态样式用 CSS 伪类（`:focus-within`、`:disabled`），不靠 JS 的 `@focus`：
  宿主焦点在 Rust `FormState`，不派发 DOM focus 事件。焦点环用 border + box-shadow，
  `outline` 不画。
- 字体/字号写 `font-family: inherit; font-size: var(--ui-font-size)`，跟随父级与设置面板。

## 第 3 步：接入与迁移（一次改完，不留双轨）

1. `rg` 出所有旧写法（如 `<select`、`class="ms-select"`、`class="modal-input"`），逐个换组件，
   **同批删旧样式**；不允许新旧两套并存。
2. 宽度/对齐由外层决定：弹性行内用 `class="ai-grow"`，占满整行用 `class="ai-block"`，
   固定宽度写在父级作用域（如 `.find-cond .app-select { width: 82px }`）。
3. 事件处理改成接收值而不是 `event.target`（`@change="(v) => c.rule = v"` 形态），
   由组件从原生事件取值并归一类型。
4. 改过任何 JS 源必须重打 bundle：`node tools/build-ui.cjs`。
   改过任何 CSS（`styles.css` 或 SFC `<style>`）必须重编规则表：
   `target\release\crabpad-tools.exe styles`（沙箱写不进 `src/` 时用
   [references/vline-css-limits.md](references/vline-css-limits.md) 末尾的 scratch 根配方）。
   两者都是构建产物，只改源码等于没改。

## 第 4 步：验证（三层，缺一层不算完）

1. **前端单测**：纯逻辑用 `ui/tests/*.test.mjs`，要求真跑逻辑而非源码锁——用 ui 自带 esbuild
   把 TS 连同依赖打成 `target/tmp/*.mjs` 再 `import`（模板：`ui/tests/app-input-rules.test.mjs`）。
   跑法 `cd ui && npm test`（即 `node --test`）。可加一条「接线断言」锁住组件被引用与 rule 挂载。
2. **截图帧**：首屏/弹窗可见的新控件，在 `--shot-app-full` 帧表加帧（`src/appshell.rs` 的
   `ShotState` + `shot_step` + `shot_assert`）。断言必须读**解析后**的树
   （`chrome_frame_tree()`）：live 树只有内联样式，padding 恒 0。新断言先留一条真实红样
   （改前跑一次，把 FAIL 行贴进批次上下文），再修到绿。
3. **闸门**：`cargo build --offline --release` → `node tools/verify.cjs`（14 项）→
   `tools\smoke-window.ps1 -Suite all -WaitSec 12`。`--shot-app-full` 失败也退 0，
   必须看 stdout 的 `shot-app: done fails=N` verdict 行，不能只看退出码。

## 反模式（出现任一条即返工）

- 在组件里重画原生控件（自造选择器弹层、自造输入光标）；
- 可打字控件上写 `flex: 1 1 0`（文字测量被打没 → 占位符消失、无法输入）；
- 用 `max-height: calc(100% - Npx)` 给弹窗限高（`calc()` 里的 `%` 按**视口**求值，
  不是父容器；用定高 flex 容器 + `min-height:0` + `flex-shrink:1` 收缩，见 references）；
- 用伪元素画装饰（`::before/::after` 被规则表整体丢弃）、用 `outline` 做焦点环；
- 文案写死中文或直接拼英文；组件内 `fetch` / 文件 IO / 设置持久化；
- 改完源码不重打 bundle、不重编样式表就宣称完成。

## 资源

- [references/app-input.md](references/app-input.md) —— AppInput 全量拆解：API、状态机、
  布局契约、校验生命周期、单测口径、迁移清单。
- [references/vline-css-limits.md](references/vline-css-limits.md) —— V 线 CSS/DOM 支持边界、
  弹窗限高与滚动容器、样式表重编 scratch 配方。
