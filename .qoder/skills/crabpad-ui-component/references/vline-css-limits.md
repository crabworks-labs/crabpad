# V 线 CSS / DOM 支持边界（组件研发必读）

渲染链：Vue 模板 → ops → 假 DOM（`src/vline/tree.rs`）→ 规则表（`native-styles.tbl` +
`sheet.rs`）→ Taffy 布局（`layout.rs`）→ 自绘（`paint.rs`）。
**不支持的写法不会报错**：要么整条声明被丢弃，要么退化成缺省值。浏览器经验在这里不作数。

## 选择器

- 支持：tag / class / `#id` / 简单属性选择器 / 后代 / 子选择器 /
  `:hover` `:focus` `:focus-within` `:disabled` `:not(简单选择器)`；
  主题块用 `:root[data-theme='light|dark|green']`。
- **伪元素 `::before` / `::after` / `::placeholder` 的整条规则被丢弃**（有意为之：
  否则 `.toggle::after` 会把开关旋钮的样式改坏）。装饰只能用真实节点画。
- `@media` 规则被跳过（原生框架无媒体查询语义）。
- 状态标记由 `tree.rs` 按包含链注入（`:hover` 祖先也算、`:focus-within` 取包含链），
  **不要**依赖 `document.activeElement` 或 JS 的 `@focus`：宿主焦点在 Rust `FormState`。
- `disabled="true"` 同时意味着命中层 `Hit::Blocked`（`layout.rs`）。

## 单位与长度表达式

- 支持 `px` / `vh` / `vw` / `%`；`vh`/`vw`（含裸用）在解析期折成逻辑 px。
- **`%` 出现在 `calc()/clamp()/min()/max()` 里 ⇒ 按「视口」对应轴求值，不是父容器**
  （`cssrules.rs` 的 `Viewport`：样式层拿不到包含块尺寸，`100%` 的包含块不会大于视口）。
  例：1080 宽窗口下 `width: calc(100% - 48px)` = 1032px 定值。
- 非尺寸属性（如 `left`）里的 `%` 表达式求值失败 ⇒ **整条声明静默消失**。
  位移写 `left:100%` + `margin-left:-4px`，不要写 `left:calc(100% - 4px)`。
- 裸 `%`（`height:100%`）原样交给 Taffy，按父内容盒求值——这是唯一「相对父级」的百分比。
- `var()` 支持 fallback 与嵌套；变量缺失且无 fallback 时整条声明失效。

## 布局

- display：`block` / `flex` / `grid`（Taffy 网格；grid 模板类属性支持有限，优先 flex）。
- **可打字控件禁止 `flex: 1 1 0`**：basis 0 会把文字测量打没（占位符消失、无法输入）。
  项目约定 `.ai-grow { flex:1 1 120px }`。
- 未声明 `position` 时按 relative 放行；`position: fixed` **等同 absolute**（就近包含块），
  `sticky` 等同 relative。
- 绝对定位的包含块 = 最近的定位祖先。判断「弹窗会不会被裁」要先找这个祖先的
  `overflow` 与几何，而不是看窗口。
- **弹窗限高不要用 `max-height: calc(100% - Npx)`**：`%` 按视口算 ⇒ 定值；
  若祖先在 chrome 之下且 `overflow:hidden`，底部照样被裁。正确姿势：

  ```css
  .mask  { position:absolute; inset:0; display:flex; flex-direction:column;
           align-items:center; padding-bottom:10px }
  .dialog{ min-height:0; flex-shrink:1; display:flex; flex-direction:column;
           overflow:hidden }          /* 内容高起步，被容器压扁 */
  .panel { flex:1; overflow:auto }    /* 弹窗内滚动区域 */
  ```

  （先例：会议设置弹窗 2026-10-24，红样 = footer 与末行被裁、面板不滚。）
- 滚动容器：`overflow:auto` 才有 `ScrollRange`（`client_h` = rect 高 − padding；
  `content_h` = 首个内容顶 → 最远子底）。**容器必须有确定高度**才滚得起来；
  列方向要允许子项被压扁，就给它 `min-height:0`。
- `overflow:hidden` 会裁剪子层上屏；需要越出父盒的浮层用正 `z-index` 摘层
  （paint 的 raised 机制），命中侧同口径（都读解析后的树）。
- `v-if` 关闭分支的注释锚点不建盒、**不占 flex gap**（`Kind::Comment` 被跳过）。

## 绘制

- `outline` 不画。焦点环统一 `border` + `box-shadow`
  （项目色：边框 `rgba(0,122,255,.55)`，环 `0 0 0 3px rgba(0,122,255,.18)`）。
- `box-shadow` 支持解析式模糊；`<img>` 的 `border-radius` 裁剪未接。
- 文本测量与绘制共用 `attrs_of`：字体族/字号/行高必须同源。组件统一
  `font-family: inherit; font-size: var(--ui-font-size)`，不要在一处设族、另一处不设。
- 颜色一律走主题变量：`--text` `--text2` `--surface` `--chrome` `--border` `--accent`
  `--accent-fg` `--hover` `--shadow-*`；错误红 `#e06c75` 是既有约定例外。
- 浮层挂载根的 `body` 背景会被摘掉（overlay 根只摘 background），不要在根上依赖背景色。

## 交互命中

- 可点击判定只认按压族（click / mousedown / mouseup / dblclick）；
  只挂 `@contextmenu` 的大容器不会吞左键。
- `tap` 必须单事件且带坐标。
- 原生 `select` 的点击由宿主开 `Overlay::Picker`；不要自造下拉弹层。
- `scale` 必须放 overlay props **顶层**（`px()` 读 `overlayProps.scale`），塞进子对象会
  静默退化成 1（症状：行高/字号减半）。

## 验证口径

- 尺寸全是**逻辑 px**：200% DPI 下 1080x720 逻辑 = 2160x1440 物理。
- 断言读**解析后**的树（`chrome_frame_tree()`）才有 padding：live 树只有内联样式，padding 恒 0。
- 截图以 `--shot*`（宿主内存采样）为准；PrintWindow 会给无边框窗合成不存在的标题栏。
- 帧表在 `src/appshell.rs`：帧 N 的断言在该帧出图前执行；`--shot-app-full` 失败也退 0，
  结论看 stdout 的 `shot-app: done fails=N`。

## 样式表重编（`crabpad-tools styles`）

正常（非沙箱）：仓库根跑 `target\release\crabpad-tools.exe styles`，产物写
`src/vline/native-styles.tbl` + `target/native-styles.json`。

agent 沙箱里新 exe 写不进 `src/`（`os error 5`），走临时根；**第二个参数显式指向真
`target/native-styles.json`**，否则 `coverage-sheet` 闸门会因读不到报告直接红：

```bash
mkdir -p target/tmp/styles-root/src/vline target/tmp/styles-root/target
cp Cargo.toml target/tmp/styles-root/          # Repo::discover 只要 Cargo.toml 存在
cp -r ui/src target/tmp/styles-root/ui/src     # 或 junction（见下）
target/release/crabpad-tools.exe styles target/tmp/styles-root target/native-styles.json
cp target/tmp/styles-root/src/vline/native-styles.tbl src/vline/native-styles.tbl
```

junction 替代拷贝：`cmd //c mklink /J target\tmp\styles-root\ui\src ui\src`。
**收 junction 必须 `cmd //c rmdir target\tmp\styles-root\ui\src`，不要 `rm -rf`**
（工具可能跟随它删到真实 `ui/src`）。

判据：重编后 `git diff --stat src/vline/native-styles.tbl` 应只包含本次 CSS 改动对应的规则行；
若整表大改，先查是不是临时根的 `ui/src` 不是当前工作树。
