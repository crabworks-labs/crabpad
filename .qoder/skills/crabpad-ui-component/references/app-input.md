# AppInput 全量拆解（组件范本）

## 文件地图

| 东西 | 位置 |
|---|---|
| 组件 | `ui/src/components/AppInput.vue` |
| 样式 | `ui/src/styles.css` 的 `.app-input` 块（搜注释「AppInput（ui/src/components/AppInput.vue）」） |
| 校验规则 | `ui/src/components/appInputRules.ts` |
| 单测 | `ui/tests/app-input-rules.test.mjs` |
| 使用点 | 21 处：会议设置 9、参会人添加 5、参会人管理 7 |
| 文案 | `ui/src/i18n.ts` 的 `ai.ruleRequired` / `ai.rulePhone` / `ai.ruleIdcard` |

## 为什么要 wrapper

最初参会人表单用裸 `<input>`，两个问题同时出现：

1. 弹性行里对 input 写 `flex: 1 1 0` → basis 为 0，文字测量被打没：**占位符不显示、也无法输入**；
2. 全局 `.modal input` 的边框/内距规则直接命中控件，换一处样式要改全局选择器。

拆成 wrapper + 内层 input 后：边框、状态、插槽画在 `.app-input__box`；内层 input
无边框无内距，只负责文字、caret、IME（V 线原生通道）。

## API

props：

| prop | 类型 | 说明 |
|---|---|---|
| `modelValue` | `string` | 必填，`v-model` |
| `placeholder` | `string?` | 占位符 |
| `disabled` | `boolean?` | 落原生 `disabled`；命中层 Blocked，样式 `.is-disabled` |
| `clearable` | `boolean?` | 有值且非禁用时右侧出现 ×；用 `mousedown.prevent` 清空（避免抢焦点） |
| `type` | `'text' \| 'password'?` | 缺省 `text` |
| `rule` | `InputRule?` | 失焦/回车校验 |

emits：`update:modelValue(value)`、`enter`、`focus`、`blur`、`clear`。

slots：`prefix`、`suffix`（`clearable` 且当前可清空时，× 占 suffix 位）。

## 校验状态机

- `error`：空串 = 无错。`runRule()` 只在 `enter` / `blur` 执行——打字过程中不打扰；
- `onInput`：先 `emit('update:modelValue')`，**仅当已有错误**时复检，改对立即撤红；
- `onClear`：清错误 → emit 空串 → emit `clear`；
- `rule.validate` 契约：返回 `true` 或错误文案（文案来自 i18n）；空值放行走「可选字段」语义，
  必填由 `InputRules.required` 单独表达。

**提交侧必须再拦一次**：点「添加/保存」按钮不会触发 blur，rule 不会自动执行。
先例写法：

```ts
if (InputRules.phone.validate(form.contact) !== true) return
```

（`ParticipantAddDialog.addNew` / `ParticipantManagerDialog.addProfile` / `saveRow`）

## 布局契约

- `.app-input { display:block; min-width:0 }`：组件本身不吃宽度；
- `.app-input.ai-grow { flex:1 1 120px; width:auto }`：弹性行内**唯一**允许的写法，
  固定 basis 保证文字测量；
- `.app-input.ai-block { width:100% }`：纵向堆叠/整行；
- 间距用父级 `gap`，固定宽度写在父级作用域，不要给组件加 inline width/height。

## 样式要点

- box：`min-height:28px; padding:0 9px; border:1px solid var(--border); border-radius:6px;
  background:var(--surface)`；
- 焦点：`.app-input:focus-within .app-input__box` → 边框 `rgba(0,122,255,.55)` +
  `box-shadow:0 0 0 3px rgba(0,122,255,.18)`。**不用 `outline`**（V 线不画）；
- 错误：`#e06c75` 边框 + 同色 3px 环；错误文案 `.app-input__error`（`--fs-s`，可选中复制）；
- 禁用：背景 `var(--chrome)`；
- 字体：内层 `font-family: inherit; font-size: var(--ui-font-size)`，跟随主题与设置面板；
- 文本可选中：`user-select: text`（全局 chrome 默认禁选）。

## 规则模块

`appInputRules.ts` 只有纯函数，不 import Vue：

```ts
export interface InputRule { validate: (value: string) => true | string }
export const InputRules = { required, phone, idcard }
```

- `required`：trim 后非空；
- `phone`：`/^1[3-9]\d{9}$/`，空值放行；
- `idcard`：18 位形态 + GB 11643 加权校验码（尾码 `x` 归一为大写）。

新增规则就加一个成员 + i18n 两条文案（ZH/EN），并在单测里补「合法样例 / 形态破 / 空值」三组。

## 单测口径

`ui/tests/app-input-rules.test.mjs` 的做法：

1. 用 ui 自带 esbuild（vite 传递依赖）把 `appInputRules.ts` 连同 `i18n` 打成单文件
   `target/tmp/app-input-rules.test.bundle.mjs`，再 `import` —— 与生产同一打包器；
2. 断言**真跑逻辑**（不是源码字面锁）：合法/非法/空白/边界；
3. 额外一条接线断言：读 `.vue` 源码锁「已 import 规则集 + 挂了 required/phone + 提交侧拦截」。
   这条是源码锁，只用于防回退接线，不能替代第 2 条。

跑法：`cd ui && npm test`（`node --test`）。

## 从裸 input 迁移到 AppInput（清单）

1. `rg -n "<input" ui/src --glob '*.vue'` 找目标；
2. `import AppInput from './AppInput.vue'`（跨目录用相对路径），原 `v-model` 原样保留；
3. 弹性行加 `class="ai-grow"`，整行加 `class="ai-block"`；
4. 原来 `@keydown.enter="fn"` 改成 `@enter="fn"`；
5. 需要校验的挂 `:rule="InputRules.x"`，并在提交函数补 validate 守卫；
6. 删除只服务旧 input 的 CSS（尤其 `.modal input` 这类通配规则 —— 它会连内层 input 一起
   上边框与内距，视觉立刻变成双层框）；
7. `node tools/build-ui.cjs`；改过 CSS 再重编规则表（见
   [vline-css-limits.md](vline-css-limits.md) 末尾）；
8. `cd ui && npm test` + `node tools/verify.cjs`（至少跑 `--shot-app-full` 与目标弹窗帧）。

## 已知边界（不要假装支持）

- 没有 textarea 变体；需要多行时按同样结构另立 `AppTextarea`；
- 没有 `<input type="number">`：设置面板的数字仍是原生 input + stepper，
  统一时另立 `AppNumber`（要一并设计步进按钮）；
- 没有 form 级聚合校验、异步校验、错误定位滚动；
- × 是 `span[role=button]`，不是原生 `<button>`（避免全局按钮样式与命中语义串味）；
- `focused` 只用于 `.is-focus` 视觉钩子；真正的焦点态靠 `:focus-within`。
